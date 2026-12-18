//! Wire adapter translating `glab` CLI / GitLab GraphQL JSON payloads into shared Forge models.

use std::collections::HashSet;
use std::path::PathBuf;

use quark_forge::{
    DiffRefs, GitlabProjectSlug, PrCheck, PrCheckStatus, PrReviewComment, PrReviewThread,
    PullRequestDetail, PullRequestSummary, is_bot_author, parse_unified_diff,
};
use serde::Deserialize;

use crate::error::GitlabError;

#[derive(Deserialize)]
struct RepoViewJson {
    #[serde(default)]
    path_with_namespace: Option<String>,
    #[serde(default)]
    full_path: Option<String>,
    #[serde(default)]
    web_url: Option<String>,
}

#[derive(Deserialize)]
struct GraphQlEnvelope<T> {
    data: T,
}

#[derive(Deserialize)]
struct ProjectData<T> {
    project: Option<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpenMrsProject {
    merge_requests: Nodes<MrNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MrDetailProject {
    merge_request: Option<MrDetailNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MrChecksProject {
    merge_request: Option<MrChecksNode>,
}

#[derive(Deserialize)]
struct MrChecksNode {
    #[serde(rename = "headPipeline", default)]
    head_pipeline: Option<PipelineNode>,
}

#[derive(Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

#[derive(Deserialize)]
struct AuthorNode {
    username: String,
    #[serde(default)]
    bot: Option<bool>,
    #[serde(rename = "avatarUrl", default)]
    avatar_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiffStatsSummaryNode {
    #[serde(default)]
    additions: usize,
    #[serde(default)]
    deletions: usize,
    #[serde(default)]
    file_count: usize,
}

#[derive(Deserialize)]
struct DiscussionStatusNode {
    #[serde(default)]
    resolvable: bool,
    #[serde(default)]
    resolved: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MrNode {
    id: String,
    iid: String,
    title: String,
    web_url: String,
    #[serde(default)]
    draft: bool,
    source_branch: String,
    target_branch: String,
    #[serde(default)]
    diff_stats_summary: Option<DiffStatsSummaryNode>,
    #[serde(default)]
    approved: bool,
    author: Option<AuthorNode>,
    discussions: Nodes<DiscussionStatusNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiffRefsNode {
    base_sha: String,
    head_sha: String,
    start_sha: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MrDetailNode {
    id: String,
    iid: String,
    title: String,
    #[serde(default)]
    description: Option<String>,
    web_url: String,
    #[serde(default)]
    draft: bool,
    source_branch: String,
    target_branch: String,
    #[serde(default)]
    diff_stats_summary: Option<DiffStatsSummaryNode>,
    #[serde(default)]
    approved: bool,
    author: Option<AuthorNode>,
    #[serde(default)]
    diff_refs: Option<DiffRefsNode>,
    #[serde(default)]
    head_pipeline: Option<PipelineNode>,
    discussions: Nodes<DiscussionNode>,
}

#[derive(Deserialize)]
struct PipelineNode {
    #[serde(default)]
    jobs: Option<Nodes<JobNode>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JobNode {
    name: String,
    #[serde(default)]
    stage: Option<StageNode>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    detailed_status: Option<DetailedStatusNode>,
}

#[derive(Deserialize)]
struct StageNode {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DetailedStatusNode {
    #[serde(default)]
    details_path: Option<String>,
}

#[derive(Deserialize)]
struct DiscussionNode {
    id: String,
    #[serde(default)]
    resolvable: bool,
    #[serde(default)]
    resolved: bool,
    notes: Nodes<NoteNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NoteNode {
    id: String,
    body: String,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    system: bool,
    created_at: String,
    author: Option<AuthorNode>,
    #[serde(default)]
    position: Option<NotePositionNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotePositionNode {
    #[serde(default)]
    new_path: Option<String>,
    #[serde(default)]
    old_path: Option<String>,
    #[serde(default)]
    new_line: Option<u32>,
    #[serde(default)]
    old_line: Option<u32>,
}

fn parse_iid(raw: &str) -> Result<u64, GitlabError> {
    raw.trim()
        .parse::<u64>()
        .map_err(|_| GitlabError::ParseError(format!("invalid MR iid `{raw}`")))
}

fn host_from_web_url(url: &str) -> Option<String> {
    let rest = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))?;
    let host = rest.split('/').next()?.trim();
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

fn base_origin_from_web_url(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let scheme = if trimmed.starts_with("https://") {
        "https://"
    } else if trimmed.starts_with("http://") {
        "http://"
    } else {
        return None;
    };
    let rest = trimmed.strip_prefix(scheme)?;
    let host = rest.split('/').next()?.trim();
    (!host.is_empty()).then(|| format!("{scheme}{host}"))
}

/// Parses `glab repo view --output json` output into a [`GitlabProjectSlug`].
pub fn parse_project_slug(
    json: &str,
    fallback_host: &str,
) -> Result<GitlabProjectSlug, GitlabError> {
    let parsed: RepoViewJson =
        serde_json::from_str(json).map_err(|e| GitlabError::ParseError(e.to_string()))?;
    let project_path = parsed
        .path_with_namespace
        .or(parsed.full_path)
        .map(|p| p.trim().trim_matches('/').to_owned())
        .filter(|p| !p.is_empty())
        .ok_or_else(|| GitlabError::ParseError("missing path_with_namespace".to_owned()))?;
    let host = parsed
        .web_url
        .as_deref()
        .and_then(host_from_web_url)
        .unwrap_or_else(|| fallback_host.to_owned());

    Ok(GitlabProjectSlug { host, project_path })
}

/// Parses GraphQL open Merge Requests response.
pub fn parse_open_mrs_response(json: &str) -> Result<Vec<PullRequestSummary>, GitlabError> {
    let parsed: GraphQlEnvelope<ProjectData<OpenMrsProject>> =
        serde_json::from_str(json).map_err(|e| GitlabError::ParseError(e.to_string()))?;
    let project = parsed
        .data
        .project
        .ok_or_else(|| GitlabError::ParseError("GitLab project not found".to_owned()))?;

    let mut out = Vec::with_capacity(project.merge_requests.nodes.len());
    for mr in project.merge_requests.nodes {
        let stats = mr.diff_stats_summary.unwrap_or(DiffStatsSummaryNode {
            additions: 0,
            deletions: 0,
            file_count: 0,
        });
        let unresolved_threads = mr
            .discussions
            .nodes
            .iter()
            .filter(|d| d.resolvable && !d.resolved)
            .count();
        out.push(PullRequestSummary {
            number: parse_iid(&mr.iid)?,
            node_id: mr.id,
            title: mr.title,
            author: mr.author.map_or_else(|| "ghost".to_owned(), |a| a.username),
            url: mr.web_url,
            head_ref: mr.source_branch,
            base_ref: mr.target_branch,
            is_draft: mr.draft,
            additions: stats.additions,
            deletions: stats.deletions,
            changed_files: stats.file_count,
            unresolved_threads,
            review_decision: mr.approved.then(|| "APPROVED".to_owned()),
        });
    }
    Ok(out)
}

/// Parses GraphQL Merge Request detail response + unified diff text.
pub fn parse_mr_detail_response(
    json: &str,
    diff_text: &str,
) -> Result<PullRequestDetail, GitlabError> {
    let parsed: GraphQlEnvelope<ProjectData<MrDetailProject>> =
        serde_json::from_str(json).map_err(|e| GitlabError::ParseError(e.to_string()))?;
    let mr = parsed
        .data
        .project
        .and_then(|p| p.merge_request)
        .ok_or_else(|| GitlabError::ParseError("mergeRequest not found".to_owned()))?;

    let stats = mr.diff_stats_summary.unwrap_or(DiffStatsSummaryNode {
        additions: 0,
        deletions: 0,
        file_count: 0,
    });
    let base_origin = base_origin_from_web_url(&mr.web_url);

    let mut threads = Vec::new();
    for discussion in mr.discussions.nodes {
        let user_notes: Vec<NoteNode> = discussion
            .notes
            .nodes
            .into_iter()
            .filter(|n| !n.system)
            .collect();
        let Some(first_pos) = user_notes.iter().find_map(|n| n.position.as_ref()) else {
            continue;
        };
        let Some(raw_path) = first_pos
            .new_path
            .as_deref()
            .or(first_pos.old_path.as_deref())
            .filter(|p| !p.trim().is_empty())
        else {
            continue;
        };
        let path = PathBuf::from(raw_path);
        let line = first_pos.new_line.or(first_pos.old_line).unwrap_or(1);

        let comments = user_notes
            .into_iter()
            .map(|note| {
                let (author, bot_flag, avatar_url) = match note.author {
                    Some(a) => (
                        a.username,
                        a.bot,
                        a.avatar_url
                            .and_then(|url| resolve_job_link(&url, base_origin.as_deref())),
                    ),
                    None => ("ghost".to_owned(), None, None),
                };
                let author_is_bot = is_bot_author(&author, None, bot_flag);
                let note_url = note
                    .url
                    .filter(|u| !u.trim().is_empty())
                    .unwrap_or_else(|| mr.web_url.clone());
                PrReviewComment {
                    id: note.id,
                    author,
                    author_is_bot,
                    avatar_url,
                    body: note.body,
                    url: note_url,
                    created_at: note.created_at,
                }
            })
            .collect();

        threads.push(PrReviewThread {
            id: discussion.id,
            path,
            line,
            start_line: line,
            is_resolved: !discussion.resolvable || discussion.resolved,
            comments,
        });
    }

    let unresolved_threads = threads.iter().filter(|t| !t.is_resolved).count();
    let summary = PullRequestSummary {
        number: parse_iid(&mr.iid)?,
        node_id: mr.id,
        title: mr.title,
        author: mr.author.map_or_else(|| "ghost".to_owned(), |a| a.username),
        url: mr.web_url,
        head_ref: mr.source_branch,
        base_ref: mr.target_branch,
        is_draft: mr.draft,
        additions: stats.additions,
        deletions: stats.deletions,
        changed_files: stats.file_count,
        unresolved_threads,
        review_decision: mr.approved.then(|| "APPROVED".to_owned()),
    };

    let checks = parse_pipeline_jobs(mr.head_pipeline, base_origin.as_deref());
    let diff_refs = mr.diff_refs.map(|r| DiffRefs {
        base_sha: r.base_sha,
        head_sha: r.head_sha,
        start_sha: r.start_sha,
    });

    Ok(PullRequestDetail {
        summary,
        body: mr.description.unwrap_or_default(),
        checks,
        files: parse_unified_diff(diff_text),
        threads,
        viewed_files: HashSet::new(),
        diff_refs,
    })
}

/// Parses GraphQL Merge Request pipeline jobs response.
pub fn parse_mr_checks_response(
    json: &str,
    base_origin: Option<&str>,
) -> Result<Vec<PrCheck>, GitlabError> {
    let parsed: GraphQlEnvelope<ProjectData<MrChecksProject>> =
        serde_json::from_str(json).map_err(|e| GitlabError::ParseError(e.to_string()))?;
    let pipeline = parsed
        .data
        .project
        .and_then(|p| p.merge_request)
        .and_then(|m| m.head_pipeline);
    Ok(parse_pipeline_jobs(pipeline, base_origin))
}

fn parse_pipeline_jobs(pipeline: Option<PipelineNode>, base_origin: Option<&str>) -> Vec<PrCheck> {
    let Some(jobs) = pipeline.and_then(|p| p.jobs) else {
        return Vec::new();
    };
    jobs.nodes
        .into_iter()
        .map(|job| {
            let raw_status = job.status.unwrap_or_else(|| "UNKNOWN".to_owned());
            let upper = raw_status.trim().to_ascii_uppercase();
            let status = match upper.as_str() {
                "SUCCESS" => PrCheckStatus::Pass,
                "FAILED" => PrCheckStatus::Fail,
                "RUNNING"
                | "PENDING"
                | "CREATED"
                | "WAITING_FOR_RESOURCE"
                | "PREPARING"
                | "SCHEDULED" => PrCheckStatus::Pending,
                "SKIPPED" | "MANUAL" => PrCheckStatus::Skipping,
                "CANCELED" => PrCheckStatus::Cancel,
                _ => PrCheckStatus::Unknown,
            };
            let workflow = job.stage.map(|s| s.name).filter(|s| !s.trim().is_empty());
            let link = job
                .detailed_status
                .and_then(|d| d.details_path)
                .and_then(|path| resolve_job_link(&path, base_origin));
            PrCheck {
                name: job.name,
                workflow,
                status,
                state_label: upper,
                link,
            }
        })
        .collect()
}

fn resolve_job_link(raw_path: &str, base_origin: Option<&str>) -> Option<String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return Some(trimmed.to_owned());
    }
    if trimmed.starts_with('/')
        && let Some(origin) = base_origin
    {
        return Some(format!("{origin}{trimmed}"));
    }
    None
}

/// Checks a GitLab GraphQL response for top-level or mutation-level `errors` arrays.
pub fn check_graphql_errors(json: &str) -> Result<(), GitlabError> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(json) else {
        return Ok(());
    };
    if let Some(errors) = val.get("errors").and_then(|v| v.as_array()) {
        let msgs: Vec<&str> = errors
            .iter()
            .filter_map(|e| {
                e.get("message")
                    .and_then(|m| m.as_str())
                    .or_else(|| e.as_str())
            })
            .collect();
        if !msgs.is_empty() {
            return Err(GitlabError::CommandFailed(msgs.join("; ")));
        }
    }
    if let Some(data) = val.get("data").and_then(|d| d.as_object()) {
        for payload in data.values() {
            if let Some(errors) = payload.get("errors").and_then(|e| e.as_array()) {
                let msgs: Vec<&str> = errors.iter().filter_map(|e| e.as_str()).collect();
                if !msgs.is_empty() {
                    return Err(GitlabError::CommandFailed(msgs.join("; ")));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use quark_forge::{PrChecksRollupState, summarize_pr_checks};

    use super::*;

    #[test]
    fn parses_gitlab_project_slug_including_subgroups_and_self_hosted() {
        let slug = parse_project_slug(
            r#"{"path_with_namespace":"acme/platform/backend","web_url":"https://gitlab.corp.io/acme/platform/backend"}"#,
            "gitlab.com",
        )
        .unwrap();
        assert_eq!(slug.host, "gitlab.corp.io");
        assert_eq!(slug.project_path, "acme/platform/backend");

        let fallback =
            parse_project_slug(r#"{"path_with_namespace":"acme/api"}"#, "gitlab.com").unwrap();
        assert_eq!(fallback.host, "gitlab.com");
        assert_eq!(fallback.project_path, "acme/api");
    }

    #[test]
    fn parses_open_mrs_response() {
        let json = r#"{
          "data": {
            "project": {
              "mergeRequests": {
                "nodes": [
                  {
                    "id": "gid://gitlab/MergeRequest/101",
                    "iid": "17",
                    "title": "Add GitLab MR integration",
                    "webUrl": "https://gitlab.com/acme/api/-/merge_requests/17",
                    "draft": false,
                    "sourceBranch": "feat/gitlab",
                    "targetBranch": "main",
                    "diffStatsSummary": { "additions": 84, "deletions": 12, "fileCount": 4 },
                    "approved": true,
                    "author": { "username": "raul" },
                    "discussions": {
                      "nodes": [
                        { "resolvable": true, "resolved": false },
                        { "resolvable": true, "resolved": true },
                        { "resolvable": false, "resolved": false }
                      ]
                    }
                  }
                ]
              }
            }
          }
        }"#;

        let mrs = parse_open_mrs_response(json).unwrap();
        assert_eq!(mrs.len(), 1);
        assert_eq!(mrs[0].number, 17);
        assert_eq!(mrs[0].unresolved_threads, 1);
        assert_eq!(mrs[0].changed_files, 4);
        assert_eq!(mrs[0].review_decision.as_deref(), Some("APPROVED"));
    }

    #[test]
    fn parses_mr_detail_discussions_bots_diff_refs_and_pipeline_jobs() {
        let json = r#"{
          "data": {
            "project": {
              "mergeRequest": {
                "id": "gid://gitlab/MergeRequest/101",
                "iid": "17",
                "title": "Add GitLab MR integration",
                "description": "Implements native GitLab MRs.",
                "webUrl": "https://gitlab.com/acme/api/-/merge_requests/17",
                "draft": false,
                "sourceBranch": "feat/gitlab",
                "targetBranch": "main",
                "diffStatsSummary": { "additions": 5, "deletions": 1, "fileCount": 1 },
                "approved": false,
                "author": { "username": "raul" },
                "diffRefs": {
                  "baseSha": "aaa111",
                  "headSha": "bbb222",
                  "startSha": "ccc333"
                },
                "headPipeline": {
                  "jobs": {
                    "nodes": [
                      {
                        "name": "cargo-test",
                        "stage": { "name": "test" },
                        "status": "SUCCESS",
                        "detailedStatus": { "detailsPath": "/acme/api/-/jobs/55" }
                      },
                      {
                        "name": "clippy",
                        "stage": { "name": "lint" },
                        "status": "FAILED",
                        "detailedStatus": { "detailsPath": "javascript:alert(1)" }
                      }
                    ]
                  }
                },
                "discussions": {
                  "nodes": [
                    {
                      "id": "gid://gitlab/Discussion/d1",
                      "resolvable": true,
                      "resolved": false,
                      "notes": {
                        "nodes": [
                          {
                            "id": "gid://gitlab/DiffNote/n1",
                            "body": "Consider extracting a helper.",
                            "url": "https://gitlab.com/acme/api/-/merge_requests/17#note_1",
                            "system": false,
                            "createdAt": "2026-12-18T10:00:00Z",
                            "author": { "username": "coderabbitai", "bot": true, "avatarUrl": "/uploads/-/system/user/avatar/42/avatar.png" },
                            "position": {
                              "newPath": "src/lib.rs",
                              "oldPath": "src/lib.rs",
                              "newLine": 12,
                              "oldLine": null
                            }
                          }
                        ]
                      }
                    },
                    {
                      "id": "gid://gitlab/Discussion/sys",
                      "resolvable": false,
                      "resolved": false,
                      "notes": {
                        "nodes": [
                          {
                            "id": "gid://gitlab/Note/sys1",
                            "body": "assigned to @raul",
                            "system": true,
                            "createdAt": "2026-12-18T09:00:00Z",
                            "author": { "username": "raul", "bot": false },
                            "position": null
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

        let diff = "diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,2 +1,2 @@\n fn a() {}\n-old\n+new\n";
        let detail = parse_mr_detail_response(json, diff).unwrap();
        assert_eq!(detail.summary.number, 17);
        assert_eq!(detail.body, "Implements native GitLab MRs.");
        assert_eq!(
            detail.diff_refs,
            Some(DiffRefs {
                base_sha: "aaa111".to_owned(),
                head_sha: "bbb222".to_owned(),
                start_sha: "ccc333".to_owned(),
            })
        );
        assert_eq!(detail.threads.len(), 1);
        assert_eq!(detail.threads[0].path, PathBuf::from("src/lib.rs"));
        assert_eq!(detail.threads[0].line, 12);
        assert!(detail.threads[0].is_bot_thread());
        assert_eq!(
            detail.threads[0].comments[0].avatar_url.as_deref(),
            Some("https://gitlab.com/uploads/-/system/user/avatar/42/avatar.png")
        );

        assert_eq!(detail.checks.len(), 2);
        assert_eq!(
            detail.checks[0].link.as_deref(),
            Some("https://gitlab.com/acme/api/-/jobs/55")
        );
        assert_eq!(detail.checks[1].link, None);
        assert_eq!(
            summarize_pr_checks(&detail.checks).state,
            PrChecksRollupState::Failing
        );
    }
}
