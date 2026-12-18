//! Pure Forge domain models for Pull Requests / Merge Requests, review threads, and CI checks.

use std::collections::HashSet;
use std::path::PathBuf;

/// Supported Git hosting forge backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ForgeKind {
    #[default]
    GitHub,
    GitLab,
}

impl ForgeKind {
    /// Human-readable forge name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::GitHub => "GitHub",
            Self::GitLab => "GitLab",
        }
    }

    /// Short plural label used in the top segmented mode switcher (`PRs` / `MRs`).
    #[must_use]
    pub const fn short_request_plural(self) -> &'static str {
        match self {
            Self::GitHub => "PRs",
            Self::GitLab => "MRs",
        }
    }

    /// Full plural label (`Pull Requests` / `Merge Requests`).
    #[must_use]
    pub const fn request_plural(self) -> &'static str {
        match self {
            Self::GitHub => "Pull Requests",
            Self::GitLab => "Merge Requests",
        }
    }

    /// Full singular label (`Pull Request` / `Merge Request`).
    #[must_use]
    pub const fn request_singular(self) -> &'static str {
        match self {
            Self::GitHub => "Pull Request",
            Self::GitLab => "Merge Request",
        }
    }

    /// Short prefix for request numbers (`#` for GitHub PRs, `!` for GitLab MRs).
    #[must_use]
    pub const fn request_prefix(self) -> &'static str {
        match self {
            Self::GitHub => "#",
            Self::GitLab => "!",
        }
    }

    /// Pill badge label displayed in remote review workspaces.
    #[must_use]
    pub const fn remote_badge(self) -> &'static str {
        match self {
            Self::GitHub => "Remote PR",
            Self::GitLab => "Remote MR",
        }
    }

    /// Section title for CI checks / pipelines.
    #[must_use]
    pub const fn checks_label(self) -> &'static str {
        match self {
            Self::GitHub => "CI Checks",
            Self::GitLab => "CI Pipeline",
        }
    }

    /// Required CLI tool name (`gh` / `glab`).
    #[must_use]
    pub const fn cli_name(self) -> &'static str {
        match self {
            Self::GitHub => "gh",
            Self::GitLab => "glab",
        }
    }
}

/// Git commit SHAs anchoring a Merge Request diff (required by GitLab `createDiffNote`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRefs {
    pub base_sha: String,
    pub head_sha: String,
    pub start_sha: String,
}

/// Summary of an open Pull Request or Merge Request.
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

/// Review decision event submitted for a Pull Request or Merge Request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrReviewEvent {
    Approve,
    RequestChanges,
    Comment,
}

impl PrReviewEvent {
    /// Returns the GraphQL `PullRequestReviewEvent` enum string (GitHub).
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

/// A single comment inside a PR/MR review thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrReviewComment {
    pub id: String,
    pub author: String,
    pub author_is_bot: bool,
    pub avatar_url: Option<String>,
    pub body: String,
    pub url: String,
    pub created_at: String,
}

/// An inline review thread attached to a file and line in a PR or MR.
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

/// Status bucket of a CI check run or GitLab pipeline job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrCheckStatus {
    Pass,
    Fail,
    Pending,
    Skipping,
    Cancel,
    Unknown,
}

/// A single CI check run or pipeline job associated with a PR/MR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrCheck {
    pub name: String,
    pub workflow: Option<String>,
    pub status: PrCheckStatus,
    pub state_label: String,
    pub link: Option<String>,
}

/// Aggregate CI rollup state across all checks on a PR/MR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrChecksRollupState {
    Passing,
    Failing,
    Pending,
    Empty,
}

/// Counts and rollup state for a PR/MR's CI checks.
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

/// Full Pull Request / Merge Request detail including description, CI checks, parsed diff files, and inline review threads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequestDetail {
    pub summary: PullRequestSummary,
    pub body: String,
    pub checks: Vec<PrCheck>,
    pub files: Vec<quark_git::FileDiff>,
    pub threads: Vec<PrReviewThread>,
    pub viewed_files: HashSet<PathBuf>,
    pub diff_refs: Option<DiffRefs>,
}

/// Returns `true` when a comment author is a bot account across GitHub or GitLab.
#[must_use]
pub fn is_bot_author(login: &str, typename: Option<&str>, is_bot_flag: Option<bool>) -> bool {
    if is_bot_flag == Some(true) {
        return true;
    }
    if typename.is_some_and(|t| t.eq_ignore_ascii_case("Bot")) {
        return true;
    }
    let lower = login.trim().to_ascii_lowercase();
    if lower.ends_with("[bot]") {
        return true;
    }
    if is_gitlab_token_bot(&lower) {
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
            | "gitlab-bot"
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

fn is_gitlab_token_bot(lower_login: &str) -> bool {
    let rest = lower_login
        .strip_prefix("project_")
        .or_else(|| lower_login.strip_prefix("group_"));
    if let Some(after_prefix) = rest
        && let Some((digits, suffix)) = after_prefix.split_once("_bot")
    {
        return !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
            && (suffix.is_empty() || suffix.starts_with('_'));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forge_kind_labels_match_conventions() {
        assert_eq!(ForgeKind::GitHub.short_request_plural(), "PRs");
        assert_eq!(ForgeKind::GitLab.short_request_plural(), "MRs");
        assert_eq!(ForgeKind::GitHub.request_prefix(), "#");
        assert_eq!(ForgeKind::GitLab.request_prefix(), "!");
        assert_eq!(ForgeKind::GitHub.remote_badge(), "Remote PR");
        assert_eq!(ForgeKind::GitLab.remote_badge(), "Remote MR");
        assert_eq!(ForgeKind::GitHub.checks_label(), "CI Checks");
        assert_eq!(ForgeKind::GitLab.checks_label(), "CI Pipeline");
    }

    #[test]
    fn detects_github_and_gitlab_bot_authors() {
        assert!(is_bot_author("dependabot[bot]", Some("Bot"), None));
        assert!(is_bot_author("custom-ci[bot]", None, None));
        assert!(is_bot_author("some-app", Some("Bot"), None));
        assert!(is_bot_author("gitlab-service", None, Some(true)));
        assert!(is_bot_author("project_12345_bot_abc", None, Some(false)));
        assert!(is_bot_author("group_99_bot", None, None));
        assert!(is_bot_author("gitlab-bot", None, None));
        assert!(is_bot_author("coderabbitai", Some("User"), None));
        assert!(!is_bot_author("racastellanosm", Some("User"), Some(false)));
        assert!(!is_bot_author("project_name_user", None, None));
    }
}
