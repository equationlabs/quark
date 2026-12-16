//! Functional core for GitHub Pull Requests: domain types, parsers, and invariants.

use std::collections::HashSet;
use std::path::PathBuf;

use crate::error::GithubError;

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
        let (Some(raw_owner), Some(raw_name)) = (segments.first(), segments.get(1)) else {
            return Err(GithubError::ParseError(format!(
                "expected owner/repo in `{trimmed}`"
            )));
        };
        let owner = (*raw_owner).to_owned();
        let name = raw_name.trim_end_matches(".git").to_owned();
        if owner.is_empty() || name.is_empty() {
            return Err(GithubError::ParseError(format!(
                "invalid owner/repo in `{trimmed}`"
            )));
        }
        let pr_number = match (segments.get(2), segments.get(3)) {
            (Some(&"pull"), Some(raw_num)) => {
                let num = raw_num.parse::<u64>().map_err(|_| {
                    GithubError::ParseError(format!("invalid PR number in `{trimmed}`"))
                })?;
                Some(num)
            }
            _ => None,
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

/// Validates inputs for [`crate::GhClient::submit_pr_review`] before invoking `gh`.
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
}
