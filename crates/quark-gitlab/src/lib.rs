//! GitLab Merge Request integration for Quark via the local `glab` CLI / GraphQL API.

pub mod client;
pub mod codec;
pub mod error;

pub use client::{
    GlabClient, GlabCommandOutput, GlabCommandRunner, ProcessGlabRunner, probe_glab_availability,
    validate_mr_review_input,
};
pub use codec::{
    parse_mr_checks_response, parse_mr_detail_response, parse_open_mrs_response, parse_project_slug,
};
pub use error::GitlabError;
pub use quark_forge::{
    DiffRefs, GitlabProjectSlug, PrCheck, PrCheckStatus, PrChecksRollupState, PrChecksSummary,
    PrReviewComment, PrReviewEvent, PrReviewThread, PullRequestDetail, PullRequestSummary,
    parse_unified_diff, summarize_pr_checks,
};
