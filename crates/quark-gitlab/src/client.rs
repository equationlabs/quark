//! Hexagonal outbound port (`GlabCommandRunner`) and `glab` CLI client orchestration.

use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use quark_forge::{
    CliAvailability, DiffRefs, FALLBACK_CLI_DIRS, GitlabProjectSlug, PrCheck, PrReviewEvent,
    PullRequestDetail, PullRequestSummary, augmented_path_env, resolve_executable_in,
};

use crate::codec::{
    check_graphql_errors, parse_mr_checks_response, parse_mr_detail_response,
    parse_open_mrs_response, parse_project_slug,
};
use crate::error::GitlabError;

/// Raw stdout/stderr/exit result returned by a [`GlabCommandRunner`] invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlabCommandOutput {
    pub success: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Outbound port abstracting execution of the local `glab` CLI binary.
pub trait GlabCommandRunner {
    /// Executes `glab` with `args` inside `working_dir`.
    fn run(&self, working_dir: &Path, args: &[&str]) -> Result<GlabCommandOutput, GitlabError>;
}

/// Default OS subprocess adapter invoking the local `glab` binary via [`std::process::Command`].
#[derive(Debug, Default, Clone, Copy)]
pub struct ProcessGlabRunner;

impl GlabCommandRunner for ProcessGlabRunner {
    fn run(&self, working_dir: &Path, args: &[&str]) -> Result<GlabCommandOutput, GitlabError> {
        const GLAB_TIMEOUT: Duration = Duration::from_secs(30);
        const MAX_GLAB_STDOUT_BYTES: u64 = 32 * 1024 * 1024;
        const MAX_GLAB_STDERR_BYTES: u64 = 4 * 1024 * 1024;

        let path_env = std::env::var_os("PATH");
        let home_dir = std::env::var_os("HOME").map(PathBuf::from);
        let glab_bin = resolve_executable_in(
            "glab",
            path_env.as_deref(),
            home_dir.as_deref(),
            FALLBACK_CLI_DIRS,
        );

        let mut command = Command::new(&glab_bin);
        command
            .args(args)
            .current_dir(working_dir)
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(augmented) = augmented_path_env(path_env.as_deref(), FALLBACK_CLI_DIRS) {
            command.env("PATH", augmented);
        }

        let mut child = command.spawn().map_err(|err| {
            if err.kind() == ErrorKind::NotFound {
                GitlabError::GlabNotFound
            } else {
                GitlabError::CommandFailed(err.to_string())
            }
        })?;

        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();

        let stdout_handle = std::thread::spawn(move || -> std::io::Result<Vec<u8>> {
            let mut buf = Vec::new();
            if let Some(pipe) = stdout_pipe {
                pipe.take(MAX_GLAB_STDOUT_BYTES + 1).read_to_end(&mut buf)?;
            }
            Ok(buf)
        });
        let stderr_handle = std::thread::spawn(move || -> std::io::Result<Vec<u8>> {
            let mut buf = Vec::new();
            if let Some(pipe) = stderr_pipe {
                pipe.take(MAX_GLAB_STDERR_BYTES + 1).read_to_end(&mut buf)?;
            }
            Ok(buf)
        });

        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    if start.elapsed() >= GLAB_TIMEOUT {
                        let _ = child.kill();
                        let _ = child.wait();
                        let _ = stdout_handle.join();
                        let _ = stderr_handle.join();
                        return Err(GitlabError::CommandFailed(format!(
                            "glab command timed out after {}s",
                            GLAB_TIMEOUT.as_secs()
                        )));
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
                Err(err) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(GitlabError::CommandFailed(err.to_string()));
                }
            }
        };

        let stdout_bytes = stdout_handle
            .join()
            .map_err(|_| GitlabError::CommandFailed("glab stdout reader panicked".to_owned()))?
            .map_err(|err| GitlabError::CommandFailed(err.to_string()))?;
        let stderr_bytes = stderr_handle
            .join()
            .map_err(|_| GitlabError::CommandFailed("glab stderr reader panicked".to_owned()))?
            .map_err(|err| GitlabError::CommandFailed(err.to_string()))?;

        if stdout_bytes.len() as u64 > MAX_GLAB_STDOUT_BYTES {
            return Err(GitlabError::CommandFailed(
                "glab stdout exceeded maximum size limit".to_owned(),
            ));
        }

        Ok(GlabCommandOutput {
            success: status.success(),
            exit_code: status.code(),
            stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
            stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
        })
    }
}

/// Checks whether the `glab` CLI is installed and authenticated.
pub fn probe_glab_availability<R: GlabCommandRunner>(runner: &R) -> CliAvailability {
    let temp = std::env::temp_dir();
    match runner.run(&temp, &["auth", "status"]) {
        Ok(out) if out.success => CliAvailability::Ready,
        Ok(_) => CliAvailability::NotAuthenticated,
        Err(GitlabError::GlabNotFound) => CliAvailability::NotInstalled,
        Err(GitlabError::NotAuthenticated(_)) => CliAvailability::NotAuthenticated,
        Err(_) => CliAvailability::NotAuthenticated,
    }
}

/// Validates inputs for [`GlabClient::submit_mr_review`] before invoking `glab`.
pub fn validate_mr_review_input(
    mr_global_id: &str,
    event: PrReviewEvent,
    body: Option<&str>,
) -> Result<Option<String>, GitlabError> {
    if mr_global_id.trim().is_empty() {
        return Err(GitlabError::InvalidInput(
            "Merge Request ID cannot be empty".to_owned(),
        ));
    }

    let trimmed = body.map(str::trim).filter(|s| !s.is_empty());
    if trimmed.is_none()
        && matches!(
            event,
            PrReviewEvent::RequestChanges | PrReviewEvent::Comment
        )
    {
        return Err(GitlabError::InvalidInput(
            "a review comment is required for Request Changes and Comment".to_owned(),
        ));
    }

    Ok(trimmed.map(str::to_owned))
}

/// Client wrapping the local `glab` CLI for GitLab Merge Request operations.
#[derive(Debug, Clone)]
pub struct GlabClient<R = ProcessGlabRunner> {
    repo_root: PathBuf,
    remote_slug: Option<GitlabProjectSlug>,
    runner: R,
}

impl GlabClient<ProcessGlabRunner> {
    /// Creates a new [`GlabClient`] rooted at a local `repo_root`.
    #[must_use]
    pub fn new(repo_root: PathBuf) -> Self {
        Self::with_runner(repo_root, None, ProcessGlabRunner)
    }

    /// Creates a new [`GlabClient`] targeting a remote GitLab project without a local clone.
    #[must_use]
    pub fn for_remote(slug: GitlabProjectSlug) -> Self {
        Self::with_runner(std::env::temp_dir(), Some(slug), ProcessGlabRunner)
    }
}

impl<R: GlabCommandRunner> GlabClient<R> {
    /// Creates a [`GlabClient`] backed by a custom [`GlabCommandRunner`] adapter.
    #[must_use]
    pub fn with_runner(
        repo_root: PathBuf,
        remote_slug: Option<GitlabProjectSlug>,
        runner: R,
    ) -> Self {
        Self {
            repo_root,
            remote_slug,
            runner,
        }
    }

    fn run_glab(&self, args: &[&str]) -> Result<String, GitlabError> {
        let output = self.runner.run(&self.repo_root, args)?;
        if !output.success {
            return Err(classify_glab_failure(&output.stderr, output.exit_code));
        }
        Ok(output.stdout)
    }

    /// Detects the GitLab host and `group/[subgroup/]project` slug for the current repository.
    pub fn detect_project(&self) -> Result<GitlabProjectSlug, GitlabError> {
        if let Some(slug) = &self.remote_slug {
            return Ok(slug.clone());
        }
        let json = self.run_glab(&["repo", "view", "--output", "json"])?;
        parse_project_slug(&json, "gitlab.com")
    }

    /// Lists open Merge Requests for the current project.
    pub fn list_open_mrs(&self) -> Result<Vec<PullRequestSummary>, GitlabError> {
        let slug = self.detect_project()?;
        let json = self.run_glab(&[
            "api",
            "graphql",
            "--hostname",
            &slug.host,
            "-f",
            &format!("query={OPEN_MRS_QUERY}"),
            "-f",
            &format!("fullPath={}", slug.project_path),
        ])?;
        parse_open_mrs_response(&json)
    }

    /// Fetches full details, inline diff discussions, pipeline jobs, and unified diff for MR `iid`.
    pub fn fetch_mr_detail(&self, iid: u64) -> Result<PullRequestDetail, GitlabError> {
        let slug = self.detect_project()?;
        let iid_str = iid.to_string();
        let json = self.run_glab(&[
            "api",
            "graphql",
            "--hostname",
            &slug.host,
            "-f",
            &format!("query={MR_DETAIL_QUERY}"),
            "-f",
            &format!("fullPath={}", slug.project_path),
            "-f",
            &format!("iid={iid_str}"),
        ])?;
        let repo_flag = slug.repo_flag();
        let diff_text = self.run_glab(&["mr", "diff", &iid_str, "-R", &repo_flag])?;
        parse_mr_detail_response(&json, &diff_text)
    }

    /// Fetches head pipeline jobs for Merge Request `iid`.
    pub fn fetch_mr_checks(&self, iid: u64) -> Result<Vec<PrCheck>, GitlabError> {
        let slug = self.detect_project()?;
        let iid_str = iid.to_string();
        let json = self.run_glab(&[
            "api",
            "graphql",
            "--hostname",
            &slug.host,
            "-f",
            &format!("query={MR_CHECKS_QUERY}"),
            "-f",
            &format!("fullPath={}", slug.project_path),
            "-f",
            &format!("iid={iid_str}"),
        ])?;
        let origin = format!("https://{}", slug.host);
        parse_mr_checks_response(&json, Some(&origin))
    }

    /// Posts a reply to an existing GitLab Merge Request discussion.
    pub fn reply_to_discussion(
        &self,
        mr_global_id: &str,
        discussion_id: &str,
        body: &str,
    ) -> Result<(), GitlabError> {
        let slug = self.detect_project()?;
        let out = self.run_glab(&[
            "api",
            "graphql",
            "--hostname",
            &slug.host,
            "-f",
            &format!("query={REPLY_DISCUSSION_MUTATION}"),
            "-f",
            &format!("noteableId={mr_global_id}"),
            "-f",
            &format!("discussionId={discussion_id}"),
            "-f",
            &format!("body={body}"),
        ])?;
        check_graphql_errors(&out)
    }

    /// Resolves or unresolves a GitLab Merge Request discussion.
    pub fn set_discussion_resolved(
        &self,
        discussion_id: &str,
        resolved: bool,
    ) -> Result<(), GitlabError> {
        let slug = self.detect_project()?;
        let resolve_flag = if resolved { "true" } else { "false" };
        let out = self.run_glab(&[
            "api",
            "graphql",
            "--hostname",
            &slug.host,
            "-f",
            &format!("query={TOGGLE_RESOLVE_MUTATION}"),
            "-f",
            &format!("id={discussion_id}"),
            "-F",
            &format!("resolve={resolve_flag}"),
        ])?;
        check_graphql_errors(&out)
    }

    /// Creates a new inline diff discussion on a Merge Request file and new line.
    pub fn create_diff_discussion(
        &self,
        mr_global_id: &str,
        diff_refs: &DiffRefs,
        path: &str,
        line: u32,
        body: &str,
    ) -> Result<(), GitlabError> {
        let slug = self.detect_project()?;
        let out = self.run_glab(&[
            "api",
            "graphql",
            "--hostname",
            &slug.host,
            "-f",
            &format!("query={CREATE_DIFF_NOTE_MUTATION}"),
            "-f",
            &format!("noteableId={mr_global_id}"),
            "-f",
            &format!("body={body}"),
            "-f",
            &format!("baseSha={}", diff_refs.base_sha),
            "-f",
            &format!("headSha={}", diff_refs.head_sha),
            "-f",
            &format!("startSha={}", diff_refs.start_sha),
            "-f",
            &format!("newPath={path}"),
            "-f",
            &format!("oldPath={path}"),
            "-F",
            &format!("newLine={line}"),
        ])?;
        check_graphql_errors(&out)
    }

    /// Submits a Merge Request review (`Approve`, `RequestChanges`, or `Comment`).
    pub fn submit_mr_review(
        &self,
        iid: u64,
        mr_global_id: &str,
        event: PrReviewEvent,
        body: Option<&str>,
    ) -> Result<(), GitlabError> {
        let trimmed_body = validate_mr_review_input(mr_global_id, event, body)?;
        let slug = self.detect_project()?;
        let iid_str = iid.to_string();
        let repo_flag = slug.repo_flag();

        match event {
            PrReviewEvent::Approve => {
                let _ = self.run_glab(&["mr", "approve", &iid_str, "-R", &repo_flag])?;
                if let Some(comment_body) = trimmed_body {
                    self.post_mr_note(&slug.host, mr_global_id, &comment_body)?;
                }
            }
            PrReviewEvent::RequestChanges => {
                let comment_body = trimmed_body.unwrap_or_default();
                let formatted = format!("**Changes Requested:**\n\n{comment_body}");
                self.post_mr_note(&slug.host, mr_global_id, &formatted)?;
            }
            PrReviewEvent::Comment => {
                let comment_body = trimmed_body.unwrap_or_default();
                self.post_mr_note(&slug.host, mr_global_id, &comment_body)?;
            }
        }

        Ok(())
    }

    fn post_mr_note(&self, host: &str, mr_global_id: &str, body: &str) -> Result<(), GitlabError> {
        let out = self.run_glab(&[
            "api",
            "graphql",
            "--hostname",
            host,
            "-f",
            &format!("query={CREATE_NOTE_MUTATION}"),
            "-f",
            &format!("noteableId={mr_global_id}"),
            "-f",
            &format!("body={body}"),
        ])?;
        check_graphql_errors(&out)
    }
}

fn classify_glab_failure(raw_stderr: &str, exit_code: Option<i32>) -> GitlabError {
    let stderr = raw_stderr.trim().to_owned();
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("glab auth login")
        || lower.contains("not logged in")
        || lower.contains("no token")
        || lower.contains("401 unauthorized")
        || lower.contains("authentication")
    {
        return GitlabError::NotAuthenticated(stderr);
    }
    GitlabError::CommandFailed(if stderr.is_empty() {
        match exit_code {
            Some(code) => format!("exit status: {code}"),
            None => "terminated by signal".to_owned(),
        }
    } else {
        stderr
    })
}

const OPEN_MRS_QUERY: &str = r"
query($fullPath: ID!) {
  project(fullPath: $fullPath) {
    mergeRequests(state: opened, first: 25, sort: UPDATED_DESC) {
      nodes {
        id
        iid
        title
        webUrl
        draft
        sourceBranch
        targetBranch
        approved
        diffStatsSummary { additions deletions fileCount }
        author { username }
        discussions(first: 50) {
          nodes { resolvable resolved }
        }
      }
    }
  }
}";

const MR_DETAIL_QUERY: &str = r"
query($fullPath: ID!, $iid: String!) {
  project(fullPath: $fullPath) {
    mergeRequest(iid: $iid) {
      id
      iid
      title
      description
      webUrl
      draft
      sourceBranch
      targetBranch
      approved
      diffStatsSummary { additions deletions fileCount }
      author { username }
      diffRefs { baseSha headSha startSha }
      headPipeline {
        jobs(first: 100) {
          nodes {
            name
            stage { name }
            status
            detailedStatus { detailsPath }
          }
        }
      }
      discussions(first: 100) {
        nodes {
          id
          resolvable
          resolved
          notes(first: 50) {
            nodes {
              id
              body
              url
              system
              createdAt
              author { username bot avatarUrl }
              position { newPath oldPath newLine oldLine }
            }
          }
        }
      }
    }
  }
}";

const MR_CHECKS_QUERY: &str = r"
query($fullPath: ID!, $iid: String!) {
  project(fullPath: $fullPath) {
    mergeRequest(iid: $iid) {
      headPipeline {
        jobs(first: 100) {
          nodes {
            name
            stage { name }
            status
            detailedStatus { detailsPath }
          }
        }
      }
    }
  }
}";

const REPLY_DISCUSSION_MUTATION: &str = r"
mutation($noteableId: NoteableID!, $discussionId: DiscussionID!, $body: String!) {
  createNote(input: {noteableId: $noteableId, discussionId: $discussionId, body: $body}) {
    note { id }
    errors
  }
}";

const CREATE_NOTE_MUTATION: &str = r"
mutation($noteableId: NoteableID!, $body: String!) {
  createNote(input: {noteableId: $noteableId, body: $body}) {
    note { id }
    errors
  }
}";

const TOGGLE_RESOLVE_MUTATION: &str = r"
mutation($id: DiscussionID!, $resolve: Boolean!) {
  discussionToggleResolve(input: {id: $id, resolve: $resolve}) {
    discussion { id resolved }
    errors
  }
}";

const CREATE_DIFF_NOTE_MUTATION: &str = r#"
mutation(
  $noteableId: NoteableID!,
  $body: String!,
  $baseSha: String!,
  $headSha: String!,
  $startSha: String!,
  $newPath: String!,
  $oldPath: String!,
  $newLine: Int!
) {
  createDiffNote(input: {
    noteableId: $noteableId,
    body: $body,
    position: {
      baseSha: $baseSha,
      headSha: $headSha,
      startSha: $startSha,
      newPath: $newPath,
      oldPath: $oldPath,
      newLine: $newLine,
      positionType: text
    }
  }) {
    note { id }
    errors
  }
}"#;

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use super::*;

    struct FakeGlabRunner {
        responses: RefCell<VecDeque<Result<GlabCommandOutput, GitlabError>>>,
        recorded: RefCell<Vec<Vec<String>>>,
    }

    impl FakeGlabRunner {
        fn with_responses(responses: Vec<Result<GlabCommandOutput, GitlabError>>) -> Self {
            Self {
                responses: RefCell::new(responses.into()),
                recorded: RefCell::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<Vec<String>> {
            self.recorded.borrow().clone()
        }
    }

    impl GlabCommandRunner for FakeGlabRunner {
        fn run(
            &self,
            _working_dir: &Path,
            args: &[&str],
        ) -> Result<GlabCommandOutput, GitlabError> {
            self.recorded
                .borrow_mut()
                .push(args.iter().map(|s| (*s).to_owned()).collect());
            self.responses
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| Err(GitlabError::CommandFailed("unexpected call".to_owned())))
        }
    }

    fn ok_out(stdout: &str) -> Result<GlabCommandOutput, GitlabError> {
        Ok(GlabCommandOutput {
            success: true,
            exit_code: Some(0),
            stdout: stdout.to_owned(),
            stderr: String::new(),
        })
    }

    #[test]
    fn probe_glab_availability_distinguishes_ready_unauthenticated_and_missing() {
        let ready = FakeGlabRunner::with_responses(vec![ok_out("Logged in to gitlab.com")]);
        assert_eq!(probe_glab_availability(&ready), CliAvailability::Ready);

        let unauth = FakeGlabRunner::with_responses(vec![Ok(GlabCommandOutput {
            success: false,
            exit_code: Some(1),
            stdout: String::new(),
            stderr: "not logged in. Run `glab auth login`".to_owned(),
        })]);
        assert_eq!(
            probe_glab_availability(&unauth),
            CliAvailability::NotAuthenticated
        );

        let missing = FakeGlabRunner::with_responses(vec![Err(GitlabError::GlabNotFound)]);
        assert_eq!(
            probe_glab_availability(&missing),
            CliAvailability::NotInstalled
        );
    }

    #[test]
    fn detects_project_and_lists_open_mrs_with_self_hosted_hostname() {
        let runner = FakeGlabRunner::with_responses(vec![
            ok_out(
                r#"{"path_with_namespace":"acme/sub/api","web_url":"https://gitlab.corp.io/acme/sub/api"}"#,
            ),
            ok_out(
                r#"{"data":{"project":{"mergeRequests":{"nodes":[{"id":"gid://gitlab/MergeRequest/1","iid":"17","title":"MR 17","webUrl":"https://gitlab.corp.io/acme/sub/api/-/merge_requests/17","draft":false,"sourceBranch":"feat/x","targetBranch":"main","approved":false,"diffStatsSummary":{"additions":2,"deletions":1,"fileCount":1},"author":{"username":"alice"},"discussions":{"nodes":[]}}]}}}}"#,
            ),
        ]);
        let client = GlabClient::with_runner(PathBuf::from("/repo"), None, runner);
        let mrs = client.list_open_mrs().unwrap();
        assert_eq!(mrs.len(), 1);
        assert_eq!(mrs[0].number, 17);

        let calls = client.runner.calls();
        assert_eq!(calls[0], vec!["repo", "view", "--output", "json"]);
        assert!(calls[1].contains(&"--hostname".to_owned()));
        assert!(calls[1].contains(&"gitlab.corp.io".to_owned()));
        assert!(calls[1].contains(&"fullPath=acme/sub/api".to_owned()));
    }

    #[test]
    fn orchestrates_detail_discussions_diff_note_and_reviews() {
        let slug = GitlabProjectSlug {
            host: "gitlab.com".to_owned(),
            project_path: "acme/api".to_owned(),
        };
        let runner = FakeGlabRunner::with_responses(vec![
            ok_out("{}"),
            ok_out("{}"),
            ok_out("{}"),
            ok_out("{}"),
            ok_out("{}"),
            ok_out("{}"),
        ]);
        let client = GlabClient::with_runner(PathBuf::from("/tmp"), Some(slug), runner);

        assert!(matches!(
            client.submit_mr_review(
                17,
                "gid://gitlab/MergeRequest/1",
                PrReviewEvent::RequestChanges,
                None
            ),
            Err(GitlabError::InvalidInput(_))
        ));
        assert!(client.runner.calls().is_empty());

        client
            .reply_to_discussion(
                "gid://gitlab/MergeRequest/1",
                "gid://gitlab/Discussion/2",
                "Fixed",
            )
            .unwrap();
        client
            .set_discussion_resolved("gid://gitlab/Discussion/2", true)
            .unwrap();
        client
            .create_diff_discussion(
                "gid://gitlab/MergeRequest/1",
                &DiffRefs {
                    base_sha: "b1".to_owned(),
                    head_sha: "h2".to_owned(),
                    start_sha: "s3".to_owned(),
                },
                "src/lib.rs",
                42,
                "Check edge case",
            )
            .unwrap();
        client
            .submit_mr_review(
                17,
                "gid://gitlab/MergeRequest/1",
                PrReviewEvent::Approve,
                Some("LGTM"),
            )
            .unwrap();
        client
            .submit_mr_review(
                17,
                "gid://gitlab/MergeRequest/1",
                PrReviewEvent::RequestChanges,
                Some("Please add tests"),
            )
            .unwrap();

        let calls = client.runner.calls();
        assert_eq!(calls.len(), 6);
        assert!(
            calls[0]
                .iter()
                .any(|a| a == "discussionId=gid://gitlab/Discussion/2")
        );
        assert!(calls[1].iter().any(|a| a == "resolve=true"));
        assert!(calls[2].iter().any(|a| a == "baseSha=b1"));
        assert!(calls[2].iter().any(|a| a == "newLine=42"));
        assert_eq!(
            calls[3],
            vec!["mr", "approve", "17", "-R", "gitlab.com/acme/api"]
        );
        assert!(calls[4].iter().any(|a| a == "body=LGTM"));
        assert!(
            calls[5]
                .iter()
                .any(|a| a.contains("**Changes Requested:**"))
        );
    }
}
