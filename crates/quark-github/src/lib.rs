//! GitHub Pull Request integration for Quark via the local `gh` CLI / GraphQL API.

pub mod patch;

use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::Command;

use serde::Deserialize;
use thiserror::Error;

pub use patch::parse_unified_diff;

/// Crate identifier for workspace wiring checks.
pub const CRATE_NAME: &str = "quark-github";

/// Errors returned by GitHub CLI / GraphQL operations.
#[derive(Debug, Error)]
pub enum GithubError {
    /// The `gh` binary is not installed or not in `PATH`.
    #[error("GitHub CLI (`gh`) not found in PATH")]
    GhNotFound,

    /// The `gh` CLI is not authenticated.
    #[error("GitHub CLI is not authenticated (run `gh auth login`): {0}")]
    NotAuthenticated(String),

    /// A `gh` command exited with a non-zero status.
    #[error("GitHub CLI command failed: {0}")]
    CommandFailed(String),

    /// Failed to parse JSON returned by `gh`.
    #[error("failed to parse GitHub response: {0}")]
    ParseError(String),

    /// Caller supplied invalid input before invoking `gh`.
    #[error("invalid GitHub input: {0}")]
    InvalidInput(String),
}

/// GitHub repository `owner/name` slug.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoSlug {
    pub owner: String,
    pub name: String,
}

/// Parsed remote GitHub target (`owner/repo` and optional PR number).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemotePrTarget {
    pub slug: RepoSlug,
    pub pr_number: Option<u64>,
}

/// Parses a GitHub repository or Pull Request URL / shorthand (`https://github.com/owner/repo/pull/42`,
/// `https://github.com/owner/repo`, `owner/repo#42`, or `owner/repo`).
pub fn parse_github_target(input: &str) -> Result<RemotePrTarget, GithubError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(GithubError::ParseError("empty GitHub target".to_owned()));
    }

    let is_url = trimmed.starts_with("https://")
        || trimmed.starts_with("http://")
        || trimmed.starts_with("github.com/");

    if is_url {
        let without_scheme = trimmed
            .strip_prefix("https://")
            .or_else(|| trimmed.strip_prefix("http://"))
            .unwrap_or(trimmed);
        let without_host = without_scheme
            .strip_prefix("github.com/")
            .ok_or_else(|| GithubError::ParseError(format!("unsupported host in `{trimmed}`")))?;
        let clean = without_host
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .trim_matches('/');
        let segments: Vec<&str> = clean.split('/').filter(|s| !s.is_empty()).collect();
        if segments.len() < 2 {
            return Err(GithubError::ParseError(format!(
                "expected owner/repo in `{trimmed}`"
            )));
        }
        let owner = segments[0].to_owned();
        let name = segments[1].trim_end_matches(".git").to_owned();
        if owner.is_empty() || name.is_empty() {
            return Err(GithubError::ParseError(format!(
                "invalid owner/repo in `{trimmed}`"
            )));
        }
        let pr_number = if segments.len() >= 4 && segments[2] == "pull" {
            let num = segments[3].parse::<u64>().map_err(|_| {
                GithubError::ParseError(format!("invalid PR number in `{trimmed}`"))
            })?;
            Some(num)
        } else {
            None
        };
        return Ok(RemotePrTarget {
            slug: RepoSlug { owner, name },
            pr_number,
        });
    }

    let (slug_part, pr_part) = match trimmed.split_once('#') {
        Some((s, p)) => (s, Some(p)),
        None => (trimmed, None),
    };
    let (owner, name) = slug_part
        .split_once('/')
        .ok_or_else(|| GithubError::ParseError(format!("expected owner/repo in `{trimmed}`")))?;
    let owner = owner.trim();
    let name = name.trim().trim_end_matches(".git");
    if owner.is_empty() || name.is_empty() || name.contains('/') {
        return Err(GithubError::ParseError(format!(
            "invalid owner/repo in `{trimmed}`"
        )));
    }
    let pr_number =
        match pr_part {
            Some(p) => Some(p.parse::<u64>().map_err(|_| {
                GithubError::ParseError(format!("invalid PR number in `{trimmed}`"))
            })?),
            None => None,
        };

    Ok(RemotePrTarget {
        slug: RepoSlug {
            owner: owner.to_owned(),
            name: name.to_owned(),
        },
        pr_number,
    })
}

/// Summary of an open GitHub Pull Request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequestSummary {
    pub number: u64,
    pub node_id: String,
    pub title: String,
    pub author: String,
    pub url: String,
    pub head_ref: String,
    pub base_ref: String,
    pub is_draft: bool,
    pub additions: usize,
    pub deletions: usize,
    pub changed_files: usize,
    pub unresolved_threads: usize,
    pub review_decision: Option<String>,
}

/// Review decision event submitted via `addPullRequestReview`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrReviewEvent {
    Approve,
    RequestChanges,
    Comment,
}

impl PrReviewEvent {
    /// Returns the GraphQL `PullRequestReviewEvent` enum string.
    #[must_use]
    pub const fn as_graphql_event(self) -> &'static str {
        match self {
            Self::Approve => "APPROVE",
            Self::RequestChanges => "REQUEST_CHANGES",
            Self::Comment => "COMMENT",
        }
    }

    /// Returns a human-readable label for UI display and status messages.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Approve => "Approve",
            Self::RequestChanges => "Request Changes",
            Self::Comment => "Comment",
        }
    }
}

/// A single comment inside a GitHub Pull Request review thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrReviewComment {
    pub id: String,
    pub author: String,
    pub author_is_bot: bool,
    pub body: String,
    pub url: String,
    pub created_at: String,
}

/// An inline review thread attached to a file and line in a Pull Request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrReviewThread {
    pub id: String,
    pub path: PathBuf,
    pub line: u32,
    pub start_line: u32,
    pub is_resolved: bool,
    pub comments: Vec<PrReviewComment>,
}

impl PrReviewThread {
    /// Returns `true` if the thread was started by a bot author.
    #[must_use]
    pub fn is_bot_thread(&self) -> bool {
        self.comments.first().is_some_and(|c| c.author_is_bot)
    }
}

/// Status bucket of a GitHub Pull Request CI check (`gh pr checks`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrCheckStatus {
    Pass,
    Fail,
    Pending,
    Skipping,
    Cancel,
    Unknown,
}

/// A single CI check run associated with a GitHub Pull Request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrCheck {
    pub name: String,
    pub workflow: Option<String>,
    pub status: PrCheckStatus,
    pub state_label: String,
    pub link: Option<String>,
}

/// Aggregate CI rollup state across all checks on a Pull Request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrChecksRollupState {
    Passing,
    Failing,
    Pending,
    Empty,
}

/// Counts and rollup state for a Pull Request's CI checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrChecksSummary {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub pending: usize,
    pub state: PrChecksRollupState,
}

/// Computes aggregate CI check counts and rollup state.
#[must_use]
pub fn summarize_pr_checks(checks: &[PrCheck]) -> PrChecksSummary {
    if checks.is_empty() {
        return PrChecksSummary {
            total: 0,
            passed: 0,
            failed: 0,
            pending: 0,
            state: PrChecksRollupState::Empty,
        };
    }

    let mut passed = 0;
    let mut failed = 0;
    let mut pending = 0;
    for check in checks {
        match check.status {
            PrCheckStatus::Pass | PrCheckStatus::Skipping => passed += 1,
            PrCheckStatus::Fail | PrCheckStatus::Cancel => failed += 1,
            PrCheckStatus::Pending => pending += 1,
            PrCheckStatus::Unknown => {}
        }
    }

    let state = if failed > 0 {
        PrChecksRollupState::Failing
    } else if pending > 0 {
        PrChecksRollupState::Pending
    } else {
        PrChecksRollupState::Passing
    };

    PrChecksSummary {
        total: checks.len(),
        passed,
        failed,
        pending,
        state,
    }
}

/// Full Pull Request detail including description, CI checks, parsed diff files, and inline review threads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequestDetail {
    pub summary: PullRequestSummary,
    pub body: String,
    pub checks: Vec<PrCheck>,
    pub files: Vec<quark_git::FileDiff>,
    pub threads: Vec<PrReviewThread>,
    pub viewed_files: HashSet<PathBuf>,
}

/// Returns `true` when a GitHub comment author is a bot account.
#[must_use]
pub fn is_bot_author(login: &str, typename: Option<&str>) -> bool {
    if typename.is_some_and(|t| t.eq_ignore_ascii_case("Bot")) {
        return true;
    }
    let lower = login.trim().to_ascii_lowercase();
    if lower.ends_with("[bot]") {
        return true;
    }
    matches!(
        lower.as_str(),
        "coderabbitai"
            | "qodo-merge-pro"
            | "qodo-code-review"
            | "greptile-apps"
            | "copilot"
            | "copilot-pull-request-reviewer"
            | "github-actions"
            | "dependabot"
            | "renovate"
            | "sonarcloud"
            | "codecov"
            | "cursor"
            | "ellipsis-dev"
            | "sourcery-ai"
            | "graphite-app"
    )
}

/// Client wrapping the local `gh` CLI for GitHub Pull Request operations.
#[derive(Debug, Clone)]
pub struct GhClient {
    repo_root: PathBuf,
    remote_slug: Option<RepoSlug>,
}

impl GhClient {
    /// Creates a new [`GhClient`] rooted at a local `repo_root`.
    #[must_use]
    pub fn new(repo_root: PathBuf) -> Self {
        Self {
            repo_root,
            remote_slug: None,
        }
    }

    /// Creates a new [`GhClient`] targeting a remote GitHub repository without a local clone.
    #[must_use]
    pub fn for_remote(slug: RepoSlug) -> Self {
        Self {
            repo_root: std::env::temp_dir(),
            remote_slug: Some(slug),
        }
    }

    fn run_gh(&self, args: &[&str]) -> Result<String, GithubError> {
        let output = Command::new("gh")
            .args(args)
            .current_dir(&self.repo_root)
            .output()
            .map_err(|err| {
                if err.kind() == ErrorKind::NotFound {
                    GithubError::GhNotFound
                } else {
                    GithubError::CommandFailed(err.to_string())
                }
            })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            let lower = stderr.to_lowercase();
            if lower.contains("not logged into")
                || lower.contains("gh auth login")
                || lower.contains("authentication")
            {
                return Err(GithubError::NotAuthenticated(stderr));
            }
            return Err(GithubError::CommandFailed(if stderr.is_empty() {
                format!("exit code {}", output.status)
            } else {
                stderr
            }));
        }

        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// Runs `gh pr checks`, tolerating non-zero exit codes (1 = failing, 8 = pending) when stdout holds valid JSON.
    fn run_gh_checks(&self, args: &[&str]) -> Result<String, GithubError> {
        let output = Command::new("gh")
            .args(args)
            .current_dir(&self.repo_root)
            .output()
            .map_err(|err| {
                if err.kind() == ErrorKind::NotFound {
                    GithubError::GhNotFound
                } else {
                    GithubError::CommandFailed(err.to_string())
                }
            })?;

        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        if stdout.trim_start().starts_with('[') {
            return Ok(stdout);
        }

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            let lower = stderr.to_lowercase();
            if lower.contains("not logged into")
                || lower.contains("gh auth login")
                || lower.contains("authentication")
            {
                return Err(GithubError::NotAuthenticated(stderr));
            }
            if lower.contains("no checks reported") {
                return Ok("[]".to_owned());
            }
            return Err(GithubError::CommandFailed(if stderr.is_empty() {
                format!("exit code {}", output.status)
            } else {
                stderr
            }));
        }

        Ok(stdout)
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
        let query = r"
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
        let json = self.run_gh(&[
            "api",
            "graphql",
            "-f",
            &format!("query={query}"),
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
        let query = r"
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
        let num_str = number.to_string();
        let json = self.run_gh(&[
            "api",
            "graphql",
            "-f",
            &format!("query={query}"),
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
        let mutation = r"
mutation($threadId: ID!, $body: String!) {
  addPullRequestReviewThreadReply(input: {pullRequestReviewThreadId: $threadId, body: $body}) {
    comment { id }
  }
}";
        let _ = self.run_gh(&[
            "api",
            "graphql",
            "-f",
            &format!("query={mutation}"),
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
            r"
mutation($threadId: ID!) {
  resolveReviewThread(input: {threadId: $threadId}) {
    thread { id isResolved }
  }
}"
        } else {
            r"
mutation($threadId: ID!) {
  unresolveReviewThread(input: {threadId: $threadId}) {
    thread { id isResolved }
  }
}"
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
        let mutation = r"
mutation($prId: ID!, $path: String!, $line: Int!, $body: String!) {
  addPullRequestReviewThread(input: {pullRequestId: $prId, path: $path, line: $line, side: RIGHT, body: $body}) {
    thread { id }
  }
}";
        let _ = self.run_gh(&[
            "api",
            "graphql",
            "-f",
            &format!("query={mutation}"),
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
            r"
mutation($prId: ID!, $path: String!) {
  markFileAsViewed(input: {pullRequestId: $prId, path: $path}) {
    pullRequest { id }
  }
}"
        } else {
            r"
mutation($prId: ID!, $path: String!) {
  unmarkFileAsViewed(input: {pullRequestId: $prId, path: $path}) {
    pullRequest { id }
  }
}"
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
            let mutation = r"
mutation($prId: ID!, $event: PullRequestReviewEvent!, $body: String!) {
  addPullRequestReview(input: {pullRequestId: $prId, event: $event, body: $body}) {
    pullRequestReview { id state }
  }
}";
            let _ = self.run_gh(&[
                "api",
                "graphql",
                "-f",
                &format!("query={mutation}"),
                "-f",
                &format!("prId={pr_id}"),
                "-f",
                &format!("event={event_str}"),
                "-f",
                &format!("body={comment_body}"),
            ])?;
        } else {
            let mutation = r"
mutation($prId: ID!, $event: PullRequestReviewEvent!) {
  addPullRequestReview(input: {pullRequestId: $prId, event: $event}) {
    pullRequestReview { id state }
  }
}";
            let _ = self.run_gh(&[
                "api",
                "graphql",
                "-f",
                &format!("query={mutation}"),
                "-f",
                &format!("prId={pr_id}"),
                "-f",
                &format!("event={event_str}"),
            ])?;
        }

        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoViewJson {
    name_with_owner: String,
}

#[derive(Deserialize)]
struct GraphQlEnvelope<T> {
    data: T,
}

#[derive(Deserialize)]
struct RepoData<T> {
    repository: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpenPrsRepo {
    pull_requests: Nodes<PrNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrDetailRepo {
    pull_request: Option<PrDetailNode>,
}

#[derive(Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

#[derive(Deserialize)]
struct AuthorNode {
    #[serde(rename = "__typename", default)]
    typename: Option<String>,
    login: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrFileNode {
    path: String,
    viewer_viewed_state: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThreadStatusNode {
    is_resolved: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrNode {
    id: String,
    number: u64,
    title: String,
    url: String,
    is_draft: bool,
    head_ref_name: String,
    base_ref_name: String,
    additions: usize,
    deletions: usize,
    changed_files: usize,
    #[serde(default)]
    review_decision: Option<String>,
    author: Option<AuthorNode>,
    review_threads: Nodes<ThreadStatusNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrDetailNode {
    id: String,
    number: u64,
    title: String,
    #[serde(default)]
    body: Option<String>,
    url: String,
    is_draft: bool,
    head_ref_name: String,
    base_ref_name: String,
    additions: usize,
    deletions: usize,
    changed_files: usize,
    #[serde(default)]
    review_decision: Option<String>,
    author: Option<AuthorNode>,
    #[serde(default)]
    files: Option<Nodes<PrFileNode>>,
    review_threads: Nodes<ReviewThreadNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewThreadNode {
    id: String,
    is_resolved: bool,
    path: String,
    line: Option<u32>,
    start_line: Option<u32>,
    comments: Nodes<ReviewCommentNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewCommentNode {
    id: String,
    body: String,
    url: String,
    created_at: String,
    author: Option<AuthorNode>,
}

/// Parses `gh repo view --json nameWithOwner` output.
pub fn parse_repo_slug(json: &str) -> Result<RepoSlug, GithubError> {
    let parsed: RepoViewJson =
        serde_json::from_str(json).map_err(|e| GithubError::ParseError(e.to_string()))?;
    let (owner, name) = parsed
        .name_with_owner
        .split_once('/')
        .ok_or_else(|| GithubError::ParseError("invalid nameWithOwner".to_owned()))?;
    Ok(RepoSlug {
        owner: owner.to_owned(),
        name: name.to_owned(),
    })
}

/// Parses GraphQL open Pull Requests response.
pub fn parse_open_prs_response(json: &str) -> Result<Vec<PullRequestSummary>, GithubError> {
    let parsed: GraphQlEnvelope<RepoData<OpenPrsRepo>> =
        serde_json::from_str(json).map_err(|e| GithubError::ParseError(e.to_string()))?;

    Ok(parsed
        .data
        .repository
        .pull_requests
        .nodes
        .into_iter()
        .map(|pr| PullRequestSummary {
            number: pr.number,
            node_id: pr.id,
            title: pr.title,
            author: pr.author.map_or_else(|| "ghost".to_owned(), |a| a.login),
            url: pr.url,
            head_ref: pr.head_ref_name,
            base_ref: pr.base_ref_name,
            is_draft: pr.is_draft,
            additions: pr.additions,
            deletions: pr.deletions,
            changed_files: pr.changed_files,
            unresolved_threads: pr
                .review_threads
                .nodes
                .iter()
                .filter(|t| !t.is_resolved)
                .count(),
            review_decision: pr.review_decision.filter(|d| !d.trim().is_empty()),
        })
        .collect())
}

/// Parses GraphQL Pull Request detail response + unified diff text.
pub fn parse_pr_detail_response(
    json: &str,
    diff_text: &str,
) -> Result<PullRequestDetail, GithubError> {
    let parsed: GraphQlEnvelope<RepoData<PrDetailRepo>> =
        serde_json::from_str(json).map_err(|e| GithubError::ParseError(e.to_string()))?;
    let pr = parsed
        .data
        .repository
        .pull_request
        .ok_or_else(|| GithubError::ParseError("pullRequest not found".to_owned()))?;

    let unresolved_threads = pr
        .review_threads
        .nodes
        .iter()
        .filter(|t| !t.is_resolved)
        .count();

    let summary = PullRequestSummary {
        number: pr.number,
        node_id: pr.id,
        title: pr.title,
        author: pr.author.map_or_else(|| "ghost".to_owned(), |a| a.login),
        url: pr.url,
        head_ref: pr.head_ref_name,
        base_ref: pr.base_ref_name,
        is_draft: pr.is_draft,
        additions: pr.additions,
        deletions: pr.deletions,
        changed_files: pr.changed_files,
        unresolved_threads,
        review_decision: pr.review_decision.filter(|d| !d.trim().is_empty()),
    };

    let viewed_files: HashSet<PathBuf> = pr
        .files
        .map(|f| {
            f.nodes
                .into_iter()
                .filter(|node| node.viewer_viewed_state == "VIEWED")
                .map(|node| PathBuf::from(node.path))
                .collect()
        })
        .unwrap_or_default();

    let threads = pr
        .review_threads
        .nodes
        .into_iter()
        .map(|t| {
            let line = t.line.unwrap_or(1);
            let start_line = t.start_line.unwrap_or(line).min(line);
            PrReviewThread {
                id: t.id,
                path: PathBuf::from(t.path),
                line,
                start_line,
                is_resolved: t.is_resolved,
                comments: t
                    .comments
                    .nodes
                    .into_iter()
                    .map(|c| {
                        let (author, typename) = match c.author {
                            Some(a) => (a.login, a.typename),
                            None => ("ghost".to_owned(), None),
                        };
                        let author_is_bot = is_bot_author(&author, typename.as_deref());
                        PrReviewComment {
                            id: c.id,
                            author,
                            author_is_bot,
                            body: c.body,
                            url: c.url,
                            created_at: c.created_at,
                        }
                    })
                    .collect(),
            }
        })
        .collect();

    Ok(PullRequestDetail {
        summary,
        body: pr.body.unwrap_or_default(),
        checks: Vec::new(),
        files: parse_unified_diff(diff_text),
        threads,
        viewed_files,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrCheckJson {
    name: String,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    bucket: Option<String>,
    #[serde(default)]
    link: Option<String>,
    #[serde(default)]
    workflow: Option<String>,
}

/// Parses `gh pr checks --json name,state,bucket,link,workflow` output.
pub fn parse_pr_checks_json(json: &str) -> Result<Vec<PrCheck>, GithubError> {
    let items: Vec<PrCheckJson> =
        serde_json::from_str(json).map_err(|e| GithubError::ParseError(e.to_string()))?;

    Ok(items
        .into_iter()
        .map(|item| {
            let bucket_lower = item
                .bucket
                .as_deref()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            let status = match bucket_lower.as_str() {
                "pass" => PrCheckStatus::Pass,
                "fail" => PrCheckStatus::Fail,
                "pending" => PrCheckStatus::Pending,
                "skipping" => PrCheckStatus::Skipping,
                "cancel" => PrCheckStatus::Cancel,
                _ => PrCheckStatus::Unknown,
            };
            let state_label = item
                .state
                .filter(|s| !s.trim().is_empty())
                .or(item.bucket.filter(|b| !b.trim().is_empty()))
                .unwrap_or_else(|| "UNKNOWN".to_owned());
            let workflow = item.workflow.filter(|w| !w.trim().is_empty());
            let link = item.link.filter(|l| !l.trim().is_empty());

            PrCheck {
                name: item.name,
                workflow,
                status,
                state_label,
                link,
            }
        })
        .collect())
}

/// Validates inputs for [`GhClient::submit_pr_review`] before invoking `gh`.
pub fn validate_pr_review_input(
    pr_node_id: &str,
    event: PrReviewEvent,
    body: Option<&str>,
) -> Result<Option<String>, GithubError> {
    if pr_node_id.trim().is_empty() {
        return Err(GithubError::InvalidInput(
            "Pull Request node ID cannot be empty".to_owned(),
        ));
    }

    let trimmed = body.map(str::trim).filter(|s| !s.is_empty());
    if trimmed.is_none()
        && matches!(
            event,
            PrReviewEvent::RequestChanges | PrReviewEvent::Comment
        )
    {
        return Err(GithubError::InvalidInput(
            "a review comment is required for Request Changes and Comment".to_owned(),
        ));
    }

    Ok(trimmed.map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_name_is_set() {
        assert_eq!(CRATE_NAME, "quark-github");
    }

    #[test]
    fn parses_github_urls_and_shorthands() {
        let pr_url =
            parse_github_target("https://github.com/php/web-php/pull/123/files#diff-abc").unwrap();
        assert_eq!(pr_url.slug.owner, "php");
        assert_eq!(pr_url.slug.name, "web-php");
        assert_eq!(pr_url.pr_number, Some(123));

        let repo_url = parse_github_target("https://github.com/php/web-php/").unwrap();
        assert_eq!(repo_url.slug.owner, "php");
        assert_eq!(repo_url.slug.name, "web-php");
        assert_eq!(repo_url.pr_number, None);

        let short_pr = parse_github_target("equationlabs/quark#42").unwrap();
        assert_eq!(short_pr.slug.owner, "equationlabs");
        assert_eq!(short_pr.slug.name, "quark");
        assert_eq!(short_pr.pr_number, Some(42));

        let short_repo = parse_github_target("equationlabs/quark").unwrap();
        assert_eq!(short_repo.pr_number, None);

        assert!(parse_github_target("not-a-repo").is_err());
        assert!(parse_github_target("https://gitlab.com/a/b").is_err());
    }

    #[test]
    fn parses_repo_slug_and_open_prs() {
        let slug = parse_repo_slug(r#"{"nameWithOwner":"equationlabs/quark"}"#).unwrap();
        assert_eq!(slug.owner, "equationlabs");
        assert_eq!(slug.name, "quark");

        let prs_json = r#"{
          "data": {
            "repository": {
              "pullRequests": {
                "nodes": [
                  {
                    "id": "PR_1",
                    "number": 42,
                    "title": "Add PR viewer",
                    "url": "https://github.com/equationlabs/quark/pull/42",
                    "isDraft": false,
                    "headRefName": "feat/prs",
                    "baseRefName": "main",
                    "additions": 120,
                    "deletions": 15,
                    "changedFiles": 3,
                    "author": { "login": "racastellanosm" },
                    "reviewThreads": {
                      "nodes": [
                        { "isResolved": false },
                        { "isResolved": true },
                        { "isResolved": false }
                      ]
                    }
                  }
                ]
              }
            }
          }
        }"#;

        let prs = parse_open_prs_response(prs_json).unwrap();
        assert_eq!(prs.len(), 1);
        assert_eq!(prs[0].number, 42);
        assert_eq!(prs[0].unresolved_threads, 2);
        assert_eq!(prs[0].author, "racastellanosm");
    }

    #[test]
    fn parses_pr_detail_with_threads_and_diff() {
        let detail_json = r#"{
          "data": {
            "repository": {
              "pullRequest": {
                "id": "PR_1",
                "number": 42,
                "title": "Add PR viewer",
                "body": "Adds PR diff viewer.",
                "url": "https://github.com/equationlabs/quark/pull/42",
                "isDraft": false,
                "headRefName": "feat/prs",
                "baseRefName": "main",
                "additions": 10,
                "deletions": 2,
                "changedFiles": 1,
                "author": { "login": "racastellanosm" },
                "files": {
                  "nodes": [
                    { "path": "src/lib.rs", "viewerViewedState": "VIEWED" },
                    { "path": "src/main.rs", "viewerViewedState": "UNVIEWED" },
                    { "path": "README.md", "viewerViewedState": "DISMISSED" }
                  ]
                },
                "reviewThreads": {
                  "nodes": [
                    {
                      "id": "THREAD_1",
                      "isResolved": false,
                      "path": "src/lib.rs",
                      "line": 2,
                      "startLine": null,
                      "comments": {
                        "nodes": [
                          {
                            "id": "C_1",
                            "body": "Please rename this helper.",
                            "url": "https://github.com/equationlabs/quark/pull/42#discussion_r1",
                            "createdAt": "2026-12-09T12:00:00Z",
                            "author": { "__typename": "Bot", "login": "coderabbitai" }
                          }
                        ]
                      }
                    }
                  ]
                }
              }
            }
          }
        }"#;

        let diff = "\
diff --git a/src/lib.rs b/src/lib.rs
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1,2 +1,2 @@
 fn a() {}
-fn b() {}
+fn c() {}
";

        let detail = parse_pr_detail_response(detail_json, diff).unwrap();
        assert_eq!(detail.body, "Adds PR diff viewer.");
        assert!(detail.checks.is_empty());
        assert_eq!(detail.summary.unresolved_threads, 1);
        assert_eq!(detail.files.len(), 1);
        assert_eq!(detail.threads.len(), 1);
        assert_eq!(detail.threads[0].comments[0].author, "coderabbitai");
        assert!(detail.threads[0].comments[0].author_is_bot);
        assert!(detail.threads[0].is_bot_thread());
        assert_eq!(detail.threads[0].line, 2);
        assert!(detail.viewed_files.contains(&PathBuf::from("src/lib.rs")));
        assert!(!detail.viewed_files.contains(&PathBuf::from("src/main.rs")));
        assert!(!detail.viewed_files.contains(&PathBuf::from("README.md")));
    }

    #[test]
    fn detects_bot_authors() {
        assert!(is_bot_author("dependabot[bot]", Some("Bot")));
        assert!(is_bot_author("custom-ci[bot]", None));
        assert!(is_bot_author("some-app", Some("Bot")));
        assert!(is_bot_author("coderabbitai", Some("User")));
        assert!(is_bot_author("qodo-merge-pro", None));
        assert!(is_bot_author("greptile-apps", None));
        assert!(is_bot_author("copilot", None));
        assert!(!is_bot_author("racastellanosm", Some("User")));
        assert!(!is_bot_author("alice", None));
    }

    #[test]
    fn parses_pr_checks_and_summarizes_rollup() {
        let json = r#"[
          { "name": "fmt", "state": "SUCCESS", "bucket": "pass", "link": "https://github.com/org/repo/runs/1", "workflow": "CI" },
          { "name": "clippy", "state": "FAILURE", "bucket": "fail", "link": "https://github.com/org/repo/runs/2", "workflow": "CI" },
          { "name": "test-mac", "state": "IN_PROGRESS", "bucket": "pending", "link": "", "workflow": "" },
          { "name": "docs", "state": "SKIPPED", "bucket": "skipping", "link": null, "workflow": null },
          { "name": "old", "state": "CANCELLED", "bucket": "cancel", "link": null, "workflow": "Nightly" }
        ]"#;

        let checks = parse_pr_checks_json(json).unwrap();
        assert_eq!(checks.len(), 5);
        assert_eq!(checks[0].status, PrCheckStatus::Pass);
        assert_eq!(checks[0].workflow.as_deref(), Some("CI"));
        assert_eq!(checks[1].status, PrCheckStatus::Fail);
        assert_eq!(checks[2].status, PrCheckStatus::Pending);
        assert_eq!(checks[2].link, None);
        assert_eq!(checks[2].workflow, None);
        assert_eq!(checks[3].status, PrCheckStatus::Skipping);
        assert_eq!(checks[4].status, PrCheckStatus::Cancel);

        let summary = summarize_pr_checks(&checks);
        assert_eq!(summary.total, 5);
        assert_eq!(summary.passed, 2);
        assert_eq!(summary.failed, 2);
        assert_eq!(summary.pending, 1);
        assert_eq!(summary.state, PrChecksRollupState::Failing);

        let empty = parse_pr_checks_json("[]").unwrap();
        assert!(empty.is_empty());
        assert_eq!(
            summarize_pr_checks(&empty).state,
            PrChecksRollupState::Empty
        );

        let passing = summarize_pr_checks(&checks[0..1]);
        assert_eq!(passing.state, PrChecksRollupState::Passing);
        let pending = summarize_pr_checks(&checks[2..3]);
        assert_eq!(pending.state, PrChecksRollupState::Pending);
    }

    #[test]
    fn pr_review_event_and_validation_rules() {
        assert_eq!(PrReviewEvent::Approve.as_graphql_event(), "APPROVE");
        assert_eq!(
            PrReviewEvent::RequestChanges.as_graphql_event(),
            "REQUEST_CHANGES"
        );
        assert_eq!(PrReviewEvent::Comment.as_graphql_event(), "COMMENT");

        assert!(matches!(
            validate_pr_review_input("  ", PrReviewEvent::Approve, None),
            Err(GithubError::InvalidInput(_))
        ));
        assert!(matches!(
            validate_pr_review_input("PR_123", PrReviewEvent::RequestChanges, None),
            Err(GithubError::InvalidInput(_))
        ));
        assert!(matches!(
            validate_pr_review_input("PR_123", PrReviewEvent::Comment, Some("   ")),
            Err(GithubError::InvalidInput(_))
        ));

        assert_eq!(
            validate_pr_review_input("PR_123", PrReviewEvent::Approve, None).unwrap(),
            None
        );
        assert_eq!(
            validate_pr_review_input("PR_123", PrReviewEvent::Approve, Some("  LGTM!  ")).unwrap(),
            Some("LGTM!".to_owned())
        );
        assert_eq!(
            validate_pr_review_input("PR_123", PrReviewEvent::RequestChanges, Some(" Fix bug "))
                .unwrap(),
            Some("Fix bug".to_owned())
        );
    }

    #[test]
    fn parses_review_decision_in_open_prs_and_detail() {
        let open_prs_json = r#"{
          "data": {
            "repository": {
              "pullRequests": {
                "nodes": [
                  {
                    "id": "PR_1",
                    "number": 42,
                    "title": "Add closing actions",
                    "url": "https://github.com/org/repo/pull/42",
                    "isDraft": false,
                    "headRefName": "feat/closing",
                    "baseRefName": "main",
                    "additions": 10,
                    "deletions": 2,
                    "changedFiles": 1,
                    "reviewDecision": "APPROVED",
                    "author": { "login": "alice" },
                    "reviewThreads": { "nodes": [] }
                  },
                  {
                    "id": "PR_2",
                    "number": 43,
                    "title": "WIP",
                    "url": "https://github.com/org/repo/pull/43",
                    "isDraft": true,
                    "headRefName": "wip",
                    "baseRefName": "main",
                    "additions": 1,
                    "deletions": 0,
                    "changedFiles": 1,
                    "reviewDecision": null,
                    "author": { "login": "bob" },
                    "reviewThreads": { "nodes": [] }
                  }
                ]
              }
            }
          }
        }"#;

        let prs = parse_open_prs_response(open_prs_json).unwrap();
        assert_eq!(prs.len(), 2);
        assert_eq!(prs[0].review_decision.as_deref(), Some("APPROVED"));
        assert_eq!(prs[1].review_decision, None);
    }
}
