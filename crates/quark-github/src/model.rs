//! GitHub Pull Request domain re-exports and GitHub-specific input validation.

use crate::error::GithubError;

pub use quark_forge::{
    PrCheck, PrCheckStatus, PrChecksRollupState, PrChecksSummary, PrReviewComment, PrReviewEvent,
    PrReviewThread, PullRequestDetail, PullRequestSummary, RemotePrTarget, RepoSlug,
    summarize_pr_checks,
};

/// Parses a GitHub repository or Pull Request URL / shorthand (`https://github.com/owner/repo/pull/42`,
/// `https://github.com/owner/repo`, `owner/repo#42`, or `owner/repo`).
pub fn parse_github_target(input: &str) -> Result<RemotePrTarget, GithubError> {
    quark_forge::parse_github_target(input).map_err(GithubError::ParseError)
}

/// Returns `true` when a GitHub comment author is a bot account.
#[must_use]
pub fn is_bot_author(login: &str, typename: Option<&str>) -> bool {
    quark_forge::is_bot_author(login, typename, None)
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
