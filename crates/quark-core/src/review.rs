//! Local inline review comments persistence and `"Copy for Agent"` Markdown serializer.

use std::fmt::Write as _;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::CoreError;

static COMMENT_COUNTER: AtomicU64 = AtomicU64::new(1);

/// A local inline review annotation attached to a line or range in a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewComment {
    pub id: String,
    pub file_path: PathBuf,
    pub start_line: u32,
    pub end_line: u32,
    pub hunk_context: String,
    pub body: String,
    pub created_at_unix: u64,
}

/// Zero-pollution store of local review comments persisted under `~/.local/share/quark/workspaces/<repo-hash>/comments.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReviewStore {
    pub comments: Vec<ReviewComment>,
}

impl ReviewStore {
    /// Loads `comments.json` from `state_dir`, returning an empty store if missing.
    pub fn load(state_dir: &Path) -> Result<Self, CoreError> {
        let path = state_dir.join("comments.json");
        match fs::read_to_string(path) {
            Ok(raw) => Ok(serde_json::from_str(&raw)?),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(CoreError::Io(err)),
        }
    }

    /// Atomically persists `comments.json` inside `state_dir` via temp file + rename.
    pub fn save(&self, state_dir: &Path) -> Result<(), CoreError> {
        fs::create_dir_all(state_dir)?;
        let target = state_dir.join("comments.json");
        let tmp = state_dir.join("comments.json.tmp");
        let json = serde_json::to_string_pretty(self)?;
        fs::write(&tmp, json)?;
        fs::rename(tmp, target)?;
        Ok(())
    }

    /// Adds a new comment, normalizing `start_line <= end_line`.
    pub fn add(
        &mut self,
        file_path: PathBuf,
        start_line: u32,
        end_line: u32,
        hunk_context: String,
        body: String,
    ) -> ReviewComment {
        let (lo, hi) = if start_line <= end_line {
            (start_line, end_line)
        } else {
            (end_line, start_line)
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let seq = COMMENT_COUNTER.fetch_add(1, Ordering::Relaxed);
        let comment = ReviewComment {
            id: format!("c-{}-{seq}", now.as_nanos()),
            file_path,
            start_line: lo,
            end_line: hi,
            hunk_context,
            body,
            created_at_unix: now.as_secs(),
        };
        self.comments.push(comment.clone());
        comment
    }

    /// Updates the body of an existing comment by ID.
    pub fn update(&mut self, id: &str, new_body: String) -> bool {
        if let Some(c) = self.comments.iter_mut().find(|c| c.id == id) {
            c.body = new_body;
            true
        } else {
            false
        }
    }

    /// Removes a comment by ID.
    pub fn delete(&mut self, id: &str) -> bool {
        let before = self.comments.len();
        self.comments.retain(|c| c.id != id);
        self.comments.len() != before
    }

    /// Removes all pending comments.
    pub fn clear(&mut self) {
        self.comments.clear();
    }

    /// Returns all comments targeting `path`.
    #[must_use]
    pub fn for_file(&self, path: &Path) -> Vec<&ReviewComment> {
        self.comments
            .iter()
            .filter(|c| c.file_path == path)
            .collect()
    }

    /// Returns the number of pending comments targeting `path`.
    #[must_use]
    pub fn count_for_file(&self, path: &Path) -> usize {
        self.comments.iter().filter(|c| c.file_path == path).count()
    }
}

/// Metadata included in `"Copy for Agent"` clipboard prompts.
#[derive(Debug, Clone, Copy)]
pub struct HandoffContext<'a> {
    pub repo_name: &'a str,
    pub branch: Option<&'a str>,
    pub pr_number: Option<u64>,
    pub pr_url: Option<&'a str>,
}

/// Serializes one or more review comments into a structured Markdown prompt for external AI CLIs.
#[must_use]
pub fn format_comments_for_agent(ctx: &HandoffContext<'_>, comments: &[&ReviewComment]) -> String {
    if comments.is_empty() {
        return String::new();
    }

    let mut out = String::new();
    let _ = write!(
        out,
        "Please address the following review feedback in repository `{}`",
        ctx.repo_name
    );
    if let Some(branch) = ctx.branch {
        let _ = write!(out, " (branch `{branch}`)");
    }
    if let Some(pr_num) = ctx.pr_number {
        let _ = write!(out, " [PR #{pr_num}]");
    }
    out.push_str(":\n");
    if let Some(pr_url) = ctx.pr_url {
        let _ = writeln!(out, "PR: {pr_url}");
    }

    for (idx, c) in comments.iter().enumerate() {
        let line_label = if c.start_line == c.end_line {
            format!("line {}", c.start_line)
        } else {
            format!("lines {}-{}", c.start_line, c.end_line)
        };
        let _ = writeln!(
            out,
            "\n### {}. `{}` ({line_label})",
            idx + 1,
            c.file_path.display()
        );
        if !c.hunk_context.trim().is_empty() {
            out.push_str("```diff\n");
            out.push_str(c.hunk_context.trim_end());
            out.push_str("\n```\n");
        }
        let _ = writeln!(out, "**Comment:** {}", c.body.trim());
    }

    out
}

/// A single comment inside a GitHub Pull Request thread for `"Copy for Agent"` serialization.
#[derive(Debug, Clone, Copy)]
pub struct PrThreadComment<'a> {
    pub author: &'a str,
    pub body: &'a str,
    pub url: Option<&'a str>,
}

/// A GitHub Pull Request review thread payload for `"Copy for Agent"`.
#[derive(Debug, Clone, Copy)]
pub struct PrThreadHandoff<'a> {
    pub file_path: &'a Path,
    pub start_line: u32,
    pub end_line: u32,
    pub resolved: bool,
    pub hunk_context: &'a str,
    pub comments: &'a [PrThreadComment<'a>],
}

/// Serializes one or more GitHub Pull Request review threads into a Markdown prompt for external AI CLIs.
#[must_use]
pub fn format_pr_threads_for_agent(
    ctx: &HandoffContext<'_>,
    threads: &[PrThreadHandoff<'_>],
) -> String {
    if threads.is_empty() {
        return String::new();
    }

    let mut out = String::new();
    let _ = write!(
        out,
        "Please address the following GitHub Pull Request review feedback in repository `{}`",
        ctx.repo_name
    );
    if let Some(branch) = ctx.branch {
        let _ = write!(out, " (branch `{branch}`)");
    }
    if let Some(pr_num) = ctx.pr_number {
        let _ = write!(out, " [PR #{pr_num}]");
    }
    out.push_str(":\n");
    if let Some(pr_url) = ctx.pr_url {
        let _ = writeln!(out, "PR: {pr_url}");
    }

    for (idx, t) in threads.iter().enumerate() {
        let line_label = if t.start_line == t.end_line {
            format!("line {}", t.start_line)
        } else {
            format!("lines {}-{}", t.start_line, t.end_line)
        };
        let status = if t.resolved { "resolved" } else { "unresolved" };
        let _ = writeln!(
            out,
            "\n### {}. `{}` ({line_label}, {status})",
            idx + 1,
            t.file_path.display()
        );
        if !t.hunk_context.trim().is_empty() {
            out.push_str("```diff\n");
            out.push_str(t.hunk_context.trim_end());
            out.push_str("\n```\n");
        }
        for c in t.comments {
            if let Some(url) = c.url.filter(|u| !u.is_empty()) {
                let _ = writeln!(out, "- **@{}** ({url}): {}", c.author, c.body.trim());
            } else {
                let _ = writeln!(out, "- **@{}**: {}", c.author, c.body.trim());
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use tempfile::tempdir;

    use super::{HandoffContext, ReviewStore, format_comments_for_agent};

    #[test]
    fn review_store_atomic_save_load_and_crud() {
        let repo = tempdir().expect("repo dir");
        let state_dir = tempdir().expect("state dir");

        let mut store = ReviewStore::load(state_dir.path()).expect("load missing");
        assert!(store.comments.is_empty());

        let c1 = store.add(
            PathBuf::from("src/lib.rs"),
            20,
            15,
            "- old\n+ new".to_owned(),
            "Return typed error".to_owned(),
        );
        assert_eq!(c1.start_line, 15);
        assert_eq!(c1.end_line, 20);
        assert_eq!(store.count_for_file(Path::new("src/lib.rs")), 1);

        assert!(store.update(&c1.id, "Use CoreError here".to_owned()));
        store.save(state_dir.path()).expect("save comments");

        let reloaded = ReviewStore::load(state_dir.path()).expect("reload");
        assert_eq!(reloaded.comments.len(), 1);
        assert_eq!(reloaded.comments[0].body, "Use CoreError here");
        assert_eq!(
            std::fs::read_dir(repo.path()).expect("read repo").count(),
            0
        );

        let mut mutable = reloaded;
        assert!(mutable.delete(&c1.id));
        assert!(mutable.comments.is_empty());
    }

    #[test]
    fn format_comments_for_agent_single_range_and_batch() {
        let mut store = ReviewStore::default();
        let c1 = store.add(
            PathBuf::from("crates/quark-core/src/tree.rs"),
            42,
            42,
            "- sort_by\n+ sort_by_key".to_owned(),
            "Keep case-insensitive tie-breaking.".to_owned(),
        );
        let c2 = store.add(
            PathBuf::from("crates/quark-git/src/diff.rs"),
            10,
            14,
            String::new(),
            "Document MAX_DIFF_LINES_PER_FILE.".to_owned(),
        );

        let ctx = HandoffContext {
            repo_name: "quark-ide",
            branch: Some("feat/diff"),
            pr_number: None,
            pr_url: None,
        };

        let refs: Vec<&_> = vec![&c1, &c2];
        let prompt = format_comments_for_agent(&ctx, &refs);
        assert!(prompt.contains("repository `quark-ide` (branch `feat/diff`)"));
        assert!(prompt.contains("### 1. `crates/quark-core/src/tree.rs` (line 42)"));
        assert!(prompt.contains("```diff\n- sort_by\n+ sort_by_key\n```"));
        assert!(prompt.contains("**Comment:** Keep case-insensitive tie-breaking."));
        assert!(prompt.contains("### 2. `crates/quark-git/src/diff.rs` (lines 10-14)"));
    }
}

#[cfg(test)]
mod pr_handoff_tests {
    use std::path::Path;

    use super::{HandoffContext, PrThreadComment, PrThreadHandoff, format_pr_threads_for_agent};

    #[test]
    fn format_pr_threads_includes_pr_metadata_and_comments() {
        let ctx = HandoffContext {
            repo_name: "quark-ide",
            branch: Some("feat/prs"),
            pr_number: Some(42),
            pr_url: Some("https://github.com/equationlabs/quark-ide/pull/42"),
        };
        let comments = [PrThreadComment {
            author: "coderabbitai",
            body: "Consider handling empty input.",
            url: Some("https://github.com/equationlabs/quark-ide/pull/42#r1"),
        }];
        let threads = [PrThreadHandoff {
            file_path: Path::new("src/lib.rs"),
            start_line: 10,
            end_line: 12,
            resolved: false,
            hunk_context: "@@ -10,2 +10,3 @@\n+foo()",
            comments: &comments,
        }];
        let md = format_pr_threads_for_agent(&ctx, &threads);
        assert!(md.contains("[PR #42]"));
        assert!(md.contains("@coderabbitai"));
        assert!(md.contains("lines 10-12, unresolved"));
        assert!(md.contains("Consider handling empty input."));
    }
}
