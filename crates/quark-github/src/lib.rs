//! GitHub Pull Request integration for Quark via the local `gh` CLI / GraphQL API.

pub mod client;
pub mod codec;
pub mod error;
pub mod model;
pub mod patch;

pub use client::{
    GhClient, GhCommandOutput, GhCommandRunner, ProcessGhRunner, probe_gh_availability,
};
pub use codec::{
    parse_open_prs_response, parse_pr_checks_json, parse_pr_detail_response, parse_repo_slug,
};
pub use error::GithubError;
pub use model::{
    PrCheck, PrCheckStatus, PrChecksRollupState, PrChecksSummary, PrReviewComment, PrReviewEvent,
    PrReviewThread, PullRequestDetail, PullRequestSummary, RemotePrTarget, RepoSlug, is_bot_author,
    parse_github_target, summarize_pr_checks, validate_pr_review_input,
};
pub use patch::parse_unified_diff;
