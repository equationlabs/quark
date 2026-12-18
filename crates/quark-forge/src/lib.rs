//! Shared pure Forge domain models, unified diff parser, remote target parsers,
//! and CLI availability types for GitHub and GitLab integrations.

pub mod cli_status;
pub mod model;
pub mod patch;
pub mod remote;

pub use cli_status::{
    CliAvailability, FALLBACK_CLI_DIRS, ForgeCliStatus, augmented_path_env, resolve_executable_in,
};
pub use model::{
    DiffRefs, ForgeKind, PrCheck, PrCheckStatus, PrChecksRollupState, PrChecksSummary,
    PrReviewComment, PrReviewEvent, PrReviewThread, PullRequestDetail, PullRequestSummary,
    is_bot_author, summarize_pr_checks,
};
pub use patch::{parse_unified_diff, strip_ansi_codes};
pub use remote::{
    GitlabProjectSlug, RemotePrTarget, RemoteTarget, RepoSlug, detect_forge_from_remote_url,
    parse_github_target, parse_gitlab_target, parse_remote_target,
};
