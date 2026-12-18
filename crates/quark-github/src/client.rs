//! Hexagonal outbound port (`GhCommandRunner`) and `gh` CLI client orchestration.

use std::ffi::OsString;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::codec::{
    parse_open_prs_response, parse_pr_checks_json, parse_pr_detail_response, parse_repo_slug,
};
use crate::error::GithubError;
use crate::model::{
    PrCheck, PrReviewEvent, PullRequestDetail, PullRequestSummary, RepoSlug,
    validate_pr_review_input,
};

/// Raw stdout/stderr/exit result returned by a [`GhCommandRunner`] invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GhCommandOutput {
    pub success: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Outbound port abstracting execution of the local `gh` CLI binary.
pub trait GhCommandRunner {
    /// Executes `gh` with `args` inside `working_dir`.
    fn run(&self, working_dir: &Path, args: &[&str]) -> Result<GhCommandOutput, GithubError>;
}

/// Default OS subprocess adapter invoking the local `gh` binary via [`std::process::Command`].
#[derive(Debug, Default, Clone, Copy)]
pub struct ProcessGhRunner;

/// Standard fallback directories searched when `gh` is not on the inherited `PATH`
/// (for example when `Quark.app` is launched from macOS Finder or Dock).
const FALLBACK_GH_DIRS: &[&str] = &["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"];

fn resolve_gh_executable_in(
    path_env: Option<&std::ffi::OsStr>,
    home: Option<&Path>,
    fallback_dirs: &[&str],
) -> PathBuf {
    let binary_name = if cfg!(windows) { "gh.exe" } else { "gh" };

    if let Some(paths) = path_env {
        for dir in std::env::split_paths(paths) {
            let candidate = dir.join(binary_name);
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    for dir in fallback_dirs {
        let candidate = Path::new(dir).join(binary_name);
        if candidate.is_file() {
            return candidate;
        }
    }

    if let Some(home_dir) = home {
        for rel in [".local/bin", "bin"] {
            let candidate = home_dir.join(rel).join(binary_name);
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    PathBuf::from(binary_name)
}

fn augmented_path_env(
    path_env: Option<&std::ffi::OsStr>,
    fallback_dirs: &[&str],
) -> Option<OsString> {
    let mut entries: Vec<PathBuf> = path_env
        .map(|p| std::env::split_paths(p).collect())
        .unwrap_or_default();
    for dir in fallback_dirs {
        let path = PathBuf::from(dir);
        if !entries.contains(&path) && path.is_dir() {
            entries.push(path);
        }
    }
    std::env::join_paths(entries).ok()
}

impl GhCommandRunner for ProcessGhRunner {
    fn run(&self, working_dir: &Path, args: &[&str]) -> Result<GhCommandOutput, GithubError> {
        const GH_TIMEOUT: Duration = Duration::from_secs(30);
        const MAX_GH_STDOUT_BYTES: u64 = 32 * 1024 * 1024;
        const MAX_GH_STDERR_BYTES: u64 = 4 * 1024 * 1024;

        let path_env = std::env::var_os("PATH");
        let home_dir = std::env::var_os("HOME").map(PathBuf::from);
        let gh_bin =
            resolve_gh_executable_in(path_env.as_deref(), home_dir.as_deref(), FALLBACK_GH_DIRS);

        let mut command = Command::new(&gh_bin);
        command
            .args(args)
            .current_dir(working_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(augmented) = augmented_path_env(path_env.as_deref(), FALLBACK_GH_DIRS) {
            command.env("PATH", augmented);
        }

        let mut child = command.spawn().map_err(|err| {
            if err.kind() == ErrorKind::NotFound {
                GithubError::GhNotFound
            } else {
                GithubError::CommandFailed(err.to_string())
            }
        })?;

        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();

        let stdout_handle = std::thread::spawn(move || -> std::io::Result<Vec<u8>> {
            let mut buf = Vec::new();
            if let Some(pipe) = stdout_pipe {
                pipe.take(MAX_GH_STDOUT_BYTES + 1).read_to_end(&mut buf)?;
            }
            Ok(buf)
        });
        let stderr_handle = std::thread::spawn(move || -> std::io::Result<Vec<u8>> {
            let mut buf = Vec::new();
            if let Some(pipe) = stderr_pipe {
                pipe.take(MAX_GH_STDERR_BYTES + 1).read_to_end(&mut buf)?;
            }
            Ok(buf)
        });

        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    if start.elapsed() >= GH_TIMEOUT {
                        let _ = child.kill();
                        let _ = child.wait();
                        let _ = stdout_handle.join();
                        let _ = stderr_handle.join();
                        return Err(GithubError::CommandFailed(format!(
                            "gh command timed out after {}s",
                            GH_TIMEOUT.as_secs()
                        )));
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
                Err(err) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(GithubError::CommandFailed(err.to_string()));
                }
            }
        };

        let stdout_bytes = stdout_handle
            .join()
            .map_err(|_| GithubError::CommandFailed("gh stdout reader panicked".to_owned()))?
            .map_err(|err| GithubError::CommandFailed(err.to_string()))?;
        let stderr_bytes = stderr_handle
            .join()
            .map_err(|_| GithubError::CommandFailed("gh stderr reader panicked".to_owned()))?
            .map_err(|err| GithubError::CommandFailed(err.to_string()))?;

        if stdout_bytes.len() as u64 > MAX_GH_STDOUT_BYTES {
            return Err(GithubError::CommandFailed(
                "gh stdout exceeded maximum size limit".to_owned(),
            ));
        }

        Ok(GhCommandOutput {
            success: status.success(),
            exit_code: status.code(),
            stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
            stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
        })
    }
}

/// Client wrapping the local `gh` CLI for GitHub Pull Request operations.
#[derive(Debug, Clone)]
pub struct GhClient<R = ProcessGhRunner> {
    repo_root: PathBuf,
    remote_slug: Option<RepoSlug>,
    runner: R,
}

impl GhClient<ProcessGhRunner> {
    /// Creates a new [`GhClient`] rooted at a local `repo_root`.
    #[must_use]
    pub fn new(repo_root: PathBuf) -> Self {
        Self::with_runner(repo_root, None, ProcessGhRunner)
    }

    /// Creates a new [`GhClient`] targeting a remote GitHub repository without a local clone.
    #[must_use]
    pub fn for_remote(slug: RepoSlug) -> Self {
        Self::with_runner(std::env::temp_dir(), Some(slug), ProcessGhRunner)
    }
}

impl<R: GhCommandRunner> GhClient<R> {
    /// Creates a [`GhClient`] backed by a custom [`GhCommandRunner`] adapter.
    #[must_use]
    pub fn with_runner(repo_root: PathBuf, remote_slug: Option<RepoSlug>, runner: R) -> Self {
        Self {
            repo_root,
            remote_slug,
            runner,
        }
    }

    fn run_gh(&self, args: &[&str]) -> Result<String, GithubError> {
        let output = self.runner.run(&self.repo_root, args)?;
        if !output.success {
            return Err(classify_gh_failure(&output.stderr, output.exit_code));
        }
        Ok(output.stdout)
    }

    /// Runs `gh pr checks`, tolerating non-zero exit codes (1 = failing, 8 = pending) when stdout holds valid JSON.
    fn run_gh_checks(&self, args: &[&str]) -> Result<String, GithubError> {
        let output = self.runner.run(&self.repo_root, args)?;
        if output.stdout.trim_start().starts_with('[') {
            return Ok(output.stdout);
        }
        if !output.success {
            if output
                .stderr
                .to_ascii_lowercase()
                .contains("no checks reported")
            {
                return Ok("[]".to_owned());
            }
            return Err(classify_gh_failure(&output.stderr, output.exit_code));
        }
        Ok(output.stdout)
    }

    /// Detects the GitHub `owner/name` slug for the current repository.
    pub fn detect_repo(&self) -> Result<RepoSlug, GithubError> {
        if let Some(slug) = &self.remote_slug {
            return Ok(slug.clone());
        }
        let json = self.run_gh(&["repo", "view", "--json", "nameWithOwner"])?;
        parse_repo_slug(&json)
    }

    /// Lists open Pull Requests for the current repository.
    pub fn list_open_prs(&self) -> Result<Vec<PullRequestSummary>, GithubError> {
        let slug = self.detect_repo()?;
        let json = self.run_gh(&[
            "api",
            "graphql",
            "-f",
            &format!("query={OPEN_PRS_QUERY}"),
            "-f",
            &format!("owner={}", slug.owner),
            "-f",
            &format!("name={}", slug.name),
        ])?;
        parse_open_prs_response(&json)
    }

    /// Fetches full details, inline review threads, and unified diff for PR `number`.
    pub fn fetch_pr_detail(&self, number: u64) -> Result<PullRequestDetail, GithubError> {
        let slug = self.detect_repo()?;
        let num_str = number.to_string();
        let json = self.run_gh(&[
            "api",
            "graphql",
            "-f",
            &format!("query={PR_DETAIL_QUERY}"),
            "-f",
            &format!("owner={}", slug.owner),
            "-f",
            &format!("name={}", slug.name),
            "-F",
            &format!("number={num_str}"),
        ])?;
        let repo_flag = format!("{}/{}", slug.owner, slug.name);
        let diff_text = self.run_gh(&["pr", "diff", &num_str, "-R", &repo_flag])?;
        let mut detail = parse_pr_detail_response(&json, &diff_text)?;
        if let Ok(checks) = self.fetch_pr_checks(number) {
            detail.checks = checks;
        }
        Ok(detail)
    }

    /// Fetches CI check runs for Pull Request `number` via `gh pr checks`.
    pub fn fetch_pr_checks(&self, number: u64) -> Result<Vec<PrCheck>, GithubError> {
        let slug = self.detect_repo()?;
        let repo_flag = format!("{}/{}", slug.owner, slug.name);
        let num_str = number.to_string();
        let json = self.run_gh_checks(&[
            "pr",
            "checks",
            &num_str,
            "-R",
            &repo_flag,
            "--json",
            "name,state,bucket,link,workflow",
        ])?;
        parse_pr_checks_json(&json)
    }

    /// Posts a reply to an existing GitHub Pull Request review thread.
    pub fn reply_to_thread(&self, thread_id: &str, body: &str) -> Result<(), GithubError> {
        let _ = self.run_gh(&[
            "api",
            "graphql",
            "-f",
            &format!("query={REPLY_THREAD_MUTATION}"),
            "-f",
            &format!("threadId={thread_id}"),
            "-f",
            &format!("body={body}"),
        ])?;
        Ok(())
    }

    /// Resolves or unresolves a GitHub Pull Request review thread.
    pub fn set_thread_resolved(&self, thread_id: &str, resolved: bool) -> Result<(), GithubError> {
        let mutation = if resolved {
            RESOLVE_THREAD_MUTATION
        } else {
            UNRESOLVE_THREAD_MUTATION
        };
        let _ = self.run_gh(&[
            "api",
            "graphql",
            "-f",
            &format!("query={mutation}"),
            "-f",
            &format!("threadId={thread_id}"),
        ])?;
        Ok(())
    }

    /// Creates a new inline review thread on a Pull Request file and line.
    pub fn create_review_thread(
        &self,
        pr_node_id: &str,
        path: &str,
        line: u32,
        body: &str,
    ) -> Result<(), GithubError> {
        let _ = self.run_gh(&[
            "api",
            "graphql",
            "-f",
            &format!("query={CREATE_THREAD_MUTATION}"),
            "-f",
            &format!("prId={pr_node_id}"),
            "-f",
            &format!("path={path}"),
            "-F",
            &format!("line={line}"),
            "-f",
            &format!("body={body}"),
        ])?;
        Ok(())
    }

    /// Marks or unmarks a file as viewed in a Pull Request.
    pub fn set_file_viewed(
        &self,
        pr_node_id: &str,
        path: &str,
        viewed: bool,
    ) -> Result<(), GithubError> {
        let mutation = if viewed {
            MARK_FILE_VIEWED_MUTATION
        } else {
            UNMARK_FILE_VIEWED_MUTATION
        };
        let _ = self.run_gh(&[
            "api",
            "graphql",
            "-f",
            &format!("query={mutation}"),
            "-f",
            &format!("prId={pr_node_id}"),
            "-f",
            &format!("path={path}"),
        ])?;
        Ok(())
    }

    /// Submits a Pull Request review (`Approve`, `RequestChanges`, or `Comment`).
    pub fn submit_pr_review(
        &self,
        pr_node_id: &str,
        event: PrReviewEvent,
        body: Option<&str>,
    ) -> Result<(), GithubError> {
        let trimmed_body = validate_pr_review_input(pr_node_id, event, body)?;
        let pr_id = pr_node_id.trim();
        let event_str = event.as_graphql_event();

        if let Some(comment_body) = trimmed_body {
            let _ = self.run_gh(&[
                "api",
                "graphql",
                "-f",
                &format!("query={SUBMIT_REVIEW_WITH_BODY_MUTATION}"),
                "-f",
                &format!("prId={pr_id}"),
                "-f",
                &format!("event={event_str}"),
                "-f",
                &format!("body={comment_body}"),
            ])?;
        } else {
            let _ = self.run_gh(&[
                "api",
                "graphql",
                "-f",
                &format!("query={SUBMIT_REVIEW_MUTATION}"),
                "-f",
                &format!("prId={pr_id}"),
                "-f",
                &format!("event={event_str}"),
            ])?;
        }

        Ok(())
    }
}

fn classify_gh_failure(raw_stderr: &str, exit_code: Option<i32>) -> GithubError {
    let stderr = raw_stderr.trim().to_owned();
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("not logged into")
        || lower.contains("gh auth login")
        || lower.contains("authentication")
    {
        return GithubError::NotAuthenticated(stderr);
    }
    GithubError::CommandFailed(if stderr.is_empty() {
        match exit_code {
            Some(code) => format!("exit status: {code}"),
            None => "terminated by signal".to_owned(),
        }
    } else {
        stderr
    })
}

const OPEN_PRS_QUERY: &str = r"
query($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    pullRequests(first: 25, states: OPEN, orderBy: {field: UPDATED_AT, direction: DESC}) {
      nodes {
        id
        number
        title
        url
        isDraft
        headRefName
        baseRefName
        additions
        deletions
        changedFiles
        reviewDecision
        author { login }
        reviewThreads(first: 50) {
          nodes { isResolved }
        }
      }
    }
  }
}";

const PR_DETAIL_QUERY: &str = r"
query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      id
      number
      title
      body
      url
      isDraft
      headRefName
      baseRefName
      additions
      deletions
      changedFiles
      reviewDecision
      author { login }
      files(first: 100) {
        nodes {
          path
          viewerViewedState
        }
      }
      reviewThreads(first: 100) {
        nodes {
          id
          isResolved
          path
          line
          startLine
          comments(first: 50) {
            nodes {
              id
              body
              url
              createdAt
              author { __typename login }
            }
          }
        }
      }
    }
  }
}";

const REPLY_THREAD_MUTATION: &str = r"
mutation($threadId: ID!, $body: String!) {
  addPullRequestReviewThreadReply(input: {pullRequestReviewThreadId: $threadId, body: $body}) {
    comment { id }
  }
}";

const RESOLVE_THREAD_MUTATION: &str = r"
mutation($threadId: ID!) {
  resolveReviewThread(input: {threadId: $threadId}) {
    thread { id isResolved }
  }
}";

const UNRESOLVE_THREAD_MUTATION: &str = r"
mutation($threadId: ID!) {
  unresolveReviewThread(input: {threadId: $threadId}) {
    thread { id isResolved }
  }
}";

const CREATE_THREAD_MUTATION: &str = r"
mutation($prId: ID!, $path: String!, $line: Int!, $body: String!) {
  addPullRequestReviewThread(input: {pullRequestId: $prId, path: $path, line: $line, side: RIGHT, body: $body}) {
    thread { id }
  }
}";

const MARK_FILE_VIEWED_MUTATION: &str = r"
mutation($prId: ID!, $path: String!) {
  markFileAsViewed(input: {pullRequestId: $prId, path: $path}) {
    pullRequest { id }
  }
}";

const UNMARK_FILE_VIEWED_MUTATION: &str = r"
mutation($prId: ID!, $path: String!) {
  unmarkFileAsViewed(input: {pullRequestId: $prId, path: $path}) {
    pullRequest { id }
  }
}";

const SUBMIT_REVIEW_WITH_BODY_MUTATION: &str = r"
mutation($prId: ID!, $event: PullRequestReviewEvent!, $body: String!) {
  addPullRequestReview(input: {pullRequestId: $prId, event: $event, body: $body}) {
    pullRequestReview { id state }
  }
}";

const SUBMIT_REVIEW_MUTATION: &str = r"
mutation($prId: ID!, $event: PullRequestReviewEvent!) {
  addPullRequestReview(input: {pullRequestId: $prId, event: $event}) {
    pullRequestReview { id state }
  }
}";

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use super::*;
    use crate::model::PrCheckStatus;

    struct FakeGhRunner {
        responses: RefCell<VecDeque<Result<GhCommandOutput, GithubError>>>,
        recorded: RefCell<Vec<Vec<String>>>,
    }

    impl FakeGhRunner {
        fn with_responses(responses: Vec<Result<GhCommandOutput, GithubError>>) -> Self {
            Self {
                responses: RefCell::new(responses.into()),
                recorded: RefCell::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<Vec<String>> {
            self.recorded.borrow().clone()
        }
    }

    impl GhCommandRunner for FakeGhRunner {
        fn run(&self, _working_dir: &Path, args: &[&str]) -> Result<GhCommandOutput, GithubError> {
            self.recorded
                .borrow_mut()
                .push(args.iter().map(|s| (*s).to_owned()).collect());
            self.responses
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| Err(GithubError::CommandFailed("unexpected call".to_owned())))
        }
    }

    fn ok_out(stdout: &str) -> Result<GhCommandOutput, GithubError> {
        Ok(GhCommandOutput {
            success: true,
            exit_code: Some(0),
            stdout: stdout.to_owned(),
            stderr: String::new(),
        })
    }

    #[test]
    fn detect_repo_uses_remote_slug_without_invoking_runner() {
        let runner = FakeGhRunner::with_responses(vec![]);
        let slug = RepoSlug {
            owner: "equationlabs".to_owned(),
            name: "quark".to_owned(),
        };
        let client = GhClient::with_runner(PathBuf::from("/tmp"), Some(slug.clone()), runner);

        assert_eq!(client.detect_repo().unwrap(), slug);
        assert!(client.runner.calls().is_empty());
    }

    #[test]
    fn detect_repo_classifies_auth_and_missing_binary_errors() {
        let auth_runner = FakeGhRunner::with_responses(vec![Ok(GhCommandOutput {
            success: false,
            exit_code: Some(4),
            stdout: String::new(),
            stderr: "You are not logged into any GitHub hosts. Run `gh auth login`.".to_owned(),
        })]);
        let client = GhClient::with_runner(PathBuf::from("/tmp"), None, auth_runner);
        assert!(matches!(
            client.detect_repo(),
            Err(GithubError::NotAuthenticated(_))
        ));

        let missing_runner = FakeGhRunner::with_responses(vec![Err(GithubError::GhNotFound)]);
        let client = GhClient::with_runner(PathBuf::from("/tmp"), None, missing_runner);
        assert!(matches!(client.detect_repo(), Err(GithubError::GhNotFound)));
    }

    #[test]
    fn fetch_pr_checks_accepts_failing_exit_code_with_json_and_no_checks_message() {
        let slug = RepoSlug {
            owner: "equationlabs".to_owned(),
            name: "quark".to_owned(),
        };
        let runner = FakeGhRunner::with_responses(vec![
            Ok(GhCommandOutput {
                success: false,
                exit_code: Some(1),
                stdout: r#"[{"name":"clippy","state":"FAILURE","bucket":"fail"}]"#.to_owned(),
                stderr: String::new(),
            }),
            Ok(GhCommandOutput {
                success: false,
                exit_code: Some(1),
                stdout: String::new(),
                stderr: "no checks reported on the 'feat/x' branch".to_owned(),
            }),
        ]);
        let client = GhClient::with_runner(PathBuf::from("/tmp"), Some(slug), runner);

        let checks = client.fetch_pr_checks(42).unwrap();
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0].status, PrCheckStatus::Fail);

        let empty = client.fetch_pr_checks(42).unwrap();
        assert!(empty.is_empty());
    }

    #[test]
    fn fetch_pr_detail_orchestrates_graphql_diff_and_checks() {
        let detail_json = r#"{
          "data": {
            "repository": {
              "pullRequest": {
                "id": "PR_1",
                "number": 7,
                "title": "Hexagonal refactor",
                "body": "Clean split",
                "url": "https://github.com/equationlabs/quark/pull/7",
                "isDraft": false,
                "headRefName": "refactor/hex",
                "baseRefName": "main",
                "additions": 1,
                "deletions": 0,
                "changedFiles": 1,
                "author": { "login": "raul" },
                "files": { "nodes": [] },
                "reviewThreads": { "nodes": [] }
              }
            }
          }
        }"#;
        let diff = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ a/a.rs\n@@ -1 +1 @@\n-old\n+new\n";
        let checks = r#"[{"name":"ci","state":"SUCCESS","bucket":"pass"}]"#;

        let runner = FakeGhRunner::with_responses(vec![
            ok_out(r#"{"nameWithOwner":"equationlabs/quark"}"#),
            ok_out(detail_json),
            ok_out(diff),
            ok_out(r#"{"nameWithOwner":"equationlabs/quark"}"#),
            ok_out(checks),
        ]);
        let client = GhClient::with_runner(PathBuf::from("/repo"), None, runner);

        let detail = client.fetch_pr_detail(7).unwrap();
        assert_eq!(detail.summary.number, 7);
        assert_eq!(detail.files.len(), 1);
        assert_eq!(detail.checks.len(), 1);
        assert_eq!(detail.checks[0].name, "ci");
    }

    #[test]
    fn submit_pr_review_validates_before_invoking_runner_and_wires_mutations() {
        let slug = RepoSlug {
            owner: "equationlabs".to_owned(),
            name: "quark".to_owned(),
        };
        let runner = FakeGhRunner::with_responses(vec![
            ok_out("{}"),
            ok_out("{}"),
            ok_out("{}"),
            ok_out("{}"),
            ok_out("{}"),
            ok_out("{}"),
        ]);
        let client = GhClient::with_runner(PathBuf::from("/tmp"), Some(slug), runner);

        // Domain validation must fail before invoking `gh`.
        assert!(matches!(
            client.submit_pr_review("PR_1", PrReviewEvent::RequestChanges, None),
            Err(GithubError::InvalidInput(_))
        ));
        assert!(client.runner.calls().is_empty());

        client
            .submit_pr_review("PR_1", PrReviewEvent::Approve, None)
            .unwrap();
        client
            .submit_pr_review("PR_1", PrReviewEvent::RequestChanges, Some("Please split"))
            .unwrap();
        client.reply_to_thread("T_1", "Done").unwrap();
        client.set_thread_resolved("T_1", true).unwrap();
        client
            .create_review_thread("PR_1", "src/lib.rs", 12, "Nice")
            .unwrap();
        client.set_file_viewed("PR_1", "src/lib.rs", false).unwrap();

        let calls = client.runner.calls();
        assert_eq!(calls.len(), 6);
        assert!(calls[0].iter().any(|a| a == "event=APPROVE"));
        assert!(calls[1].iter().any(|a| a == "body=Please split"));
        assert!(calls[2].iter().any(|a| a == "threadId=T_1"));
        assert!(calls[3].iter().any(|a| a.contains("resolveReviewThread")));
        assert!(calls[4].iter().any(|a| a == "line=12"));
        assert!(calls[5].iter().any(|a| a.contains("unmarkFileAsViewed")));
    }

    #[test]
    fn list_open_prs_unresolve_mark_viewed_and_error_classification() {
        let slug = RepoSlug {
            owner: "equationlabs".to_owned(),
            name: "quark".to_owned(),
        };
        let list_json = r#"{"data":{"repository":{"pullRequests":{"nodes":[{"id":"PR_9","number":9,"title":"Test PR","url":"https://github.com/equationlabs/quark/pull/9","isDraft":true,"headRefName":"feat/test","baseRefName":"main","additions":5,"deletions":1,"changedFiles":1,"author":{"login":"raul"},"reviewThreads":{"nodes":[]}}]}}}}"#;
        let runner = FakeGhRunner::with_responses(vec![
            ok_out(list_json),
            ok_out("{}"),
            ok_out("{}"),
            Ok(GhCommandOutput {
                success: false,
                exit_code: Some(1),
                stdout: String::new(),
                stderr: "not a git repository (or any of the parent directories)".to_owned(),
            }),
            Ok(GhCommandOutput {
                success: false,
                exit_code: Some(1),
                stdout: String::new(),
                stderr: "GraphQL: Something went wrong".to_owned(),
            }),
        ]);
        let client = GhClient::with_runner(PathBuf::from("/tmp"), Some(slug), runner);

        let prs = client.list_open_prs().unwrap();
        assert_eq!(prs.len(), 1);
        assert_eq!(prs[0].number, 9);
        assert!(prs[0].is_draft);

        client.set_thread_resolved("T_1", false).unwrap();
        client.set_file_viewed("PR_9", "src/lib.rs", true).unwrap();

        let err_not_git = client.list_open_prs().unwrap_err();
        assert!(matches!(err_not_git, GithubError::CommandFailed(_)));

        let err_generic = client.list_open_prs().unwrap_err();
        assert!(matches!(err_generic, GithubError::CommandFailed(_)));

        let calls = client.runner.calls();
        assert!(calls[1].iter().any(|a| a.contains("unresolveReviewThread")));
        assert!(calls[2].iter().any(|a| a.contains("markFileAsViewed")));
    }

    #[test]
    fn resolves_gh_from_fallback_dirs_when_launchservices_path_is_minimal() {
        let base =
            std::env::temp_dir().join(format!("quark-gh-fallback-test-{}", std::process::id()));
        let empty_path_dir = base.join("empty_path");
        let brew_bin = base.join("homebrew_bin");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&empty_path_dir).unwrap();
        std::fs::create_dir_all(&brew_bin).unwrap();
        let fake_gh = brew_bin.join(if cfg!(windows) { "gh.exe" } else { "gh" });
        std::fs::write(&fake_gh, "#!/bin/sh\n").unwrap();

        let fallback = [brew_bin.to_str().unwrap()];
        let resolved =
            super::resolve_gh_executable_in(Some(empty_path_dir.as_os_str()), None, &fallback);
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(resolved, fake_gh);
    }
}
