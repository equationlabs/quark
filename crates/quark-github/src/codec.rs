//! Wire adapter translating GitHub CLI / GraphQL JSON payloads into domain models.

use std::collections::HashSet;
use std::path::PathBuf;

use serde::Deserialize;

use crate::error::GithubError;
use crate::model::{
    PrCheck, PrCheckStatus, PrReviewComment, PrReviewThread, PullRequestDetail, PullRequestSummary,
    RepoSlug, is_bot_author,
};
use crate::patch::parse_unified_diff;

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
    #[serde(rename = "avatarUrl", default)]
    avatar_url: Option<String>,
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
                        let (author, typename, avatar_url) = match c.author {
                            Some(a) => (a.login, a.typename, sanitize_http_url(a.avatar_url)),
                            None => ("ghost".to_owned(), None, None),
                        };
                        let author_is_bot = is_bot_author(&author, typename.as_deref());
                        PrReviewComment {
                            id: c.id,
                            author,
                            author_is_bot,
                            avatar_url,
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
        diff_refs: None,
    })
}

fn sanitize_http_url(raw: Option<String>) -> Option<String> {
    raw.and_then(|u| {
        let trimmed = u.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("https://") || lower.starts_with("http://") {
            Some(trimmed.to_owned())
        } else {
            None
        }
    })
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
            let link = item.link.and_then(|l| {
                let trimmed = l.trim();
                let lower = trimmed.to_ascii_lowercase();
                if lower.starts_with("https://") || lower.starts_with("http://") {
                    Some(trimmed.to_owned())
                } else {
                    None
                }
            });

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PrChecksRollupState, summarize_pr_checks};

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
                            "author": { "__typename": "Bot", "login": "coderabbitai", "avatarUrl": "https://avatars.githubusercontent.com/in/347564?v=4" }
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
        assert_eq!(
            detail.threads[0].comments[0].avatar_url.as_deref(),
            Some("https://avatars.githubusercontent.com/in/347564?v=4")
        );
        assert!(detail.threads[0].is_bot_thread());
        assert_eq!(detail.threads[0].line, 2);
        assert!(detail.viewed_files.contains(&PathBuf::from("src/lib.rs")));
        assert!(!detail.viewed_files.contains(&PathBuf::from("src/main.rs")));
        assert!(!detail.viewed_files.contains(&PathBuf::from("README.md")));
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

    #[test]
    fn filters_non_http_schemes_from_pr_check_links() {
        let json = r#"[
            {"name":"ci","bucket":"pass","state":"SUCCESS","link":"https://github.com/org/repo/runs/1"},
            {"name":"http-ok","bucket":"pass","state":"SUCCESS","link":"http://ci.internal/2"},
            {"name":"evil-file","bucket":"fail","state":"FAILURE","link":"file:///etc/passwd"},
            {"name":"evil-smb","bucket":"fail","state":"FAILURE","link":"smb://attacker/share"},
            {"name":"evil-js","bucket":"fail","state":"FAILURE","link":"javascript:alert(1)"}
        ]"#;
        let checks = parse_pr_checks_json(json).expect("parse checks");
        assert_eq!(checks.len(), 5);
        assert_eq!(
            checks[0].link.as_deref(),
            Some("https://github.com/org/repo/runs/1")
        );
        assert_eq!(checks[1].link.as_deref(), Some("http://ci.internal/2"));
        assert_eq!(checks[2].link, None);
        assert_eq!(checks[3].link, None);
        assert_eq!(checks[4].link, None);
    }
}
