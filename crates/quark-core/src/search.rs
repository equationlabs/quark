//! Fast fuzzy file finding (`nucleo-matcher`) and project-wide text search (`grep-searcher`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use grep_regex::RegexMatcherBuilder;
use grep_searcher::sinks::UTF8;
use grep_searcher::{BinaryDetection, SearcherBuilder};
use ignore::WalkBuilder;
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use crate::error::CoreError;
use crate::tree::FileNode;

const MAX_LINE_CHARS: usize = 240;

/// A single fuzzy-matched file path from the workspace tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuzzyMatch {
    /// Repository-relative file path.
    pub rel_path: PathBuf,
    /// Match score (higher is better; `0` when query is empty).
    pub score: u32,
    /// Matched character indices within the normalized path string.
    pub matched_indices: Vec<u32>,
}

/// Fuzzy-searches non-directory [`FileNode`] entries by repository-relative path.
pub fn fuzzy_find_files(nodes: &[FileNode], query: &str, limit: usize) -> Vec<FuzzyMatch> {
    if limit == 0 {
        return Vec::new();
    }

    let trimmed = query.trim();
    if trimmed.is_empty() {
        return nodes
            .iter()
            .filter(|n| !n.is_dir)
            .take(limit)
            .map(|n| FuzzyMatch {
                rel_path: n.path.clone(),
                score: 0,
                matched_indices: Vec::new(),
            })
            .collect();
    }

    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    let pattern = Pattern::parse(trimmed, CaseMatching::Smart, Normalization::Smart);
    let mut buf = Vec::new();
    let mut matches = Vec::new();

    for node in nodes.iter().filter(|n| !n.is_dir) {
        let normalized = node.path.to_string_lossy().replace('\\', "/");
        buf.clear();
        let haystack = Utf32Str::new(&normalized, &mut buf);
        let mut indices = Vec::new();
        if let Some(score) = pattern.indices(haystack, &mut matcher, &mut indices) {
            indices.sort_unstable();
            indices.dedup();
            matches.push((
                FuzzyMatch {
                    rel_path: node.path.clone(),
                    score,
                    matched_indices: indices,
                },
                normalized.len(),
                normalized,
            ));
        }
    }

    matches.sort_by(|a, b| {
        b.0.score
            .cmp(&a.0.score)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });

    matches.into_iter().take(limit).map(|(m, _, _)| m).collect()
}

/// Options controlling project-wide full-text search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchOptions {
    /// Whether matching is case-sensitive.
    pub case_sensitive: bool,
    /// Whether `query` is interpreted as a regular expression.
    pub use_regex: bool,
    /// Maximum number of line matches returned before truncating.
    pub max_results: usize,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            case_sensitive: false,
            use_regex: false,
            max_results: 500,
        }
    }
}

/// A single matching line from project-wide search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchMatch {
    /// Repository-relative file path.
    pub rel_path: PathBuf,
    /// 1-based line number.
    pub line_number: u32,
    /// 1-based column number of the first match on the line.
    pub column: u32,
    /// Trimmed line text (capped for display).
    pub line_text: String,
}

/// Aggregated results from [`search_project`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchResults {
    /// Matching lines in walk order.
    pub matches: Vec<SearchMatch>,
    /// Number of distinct files with at least one match.
    pub files_matched: usize,
    /// True when results were capped at `SearchOptions::max_results`.
    pub truncated: bool,
}

/// Searches non-ignored, non-binary files under `root` using `grep-searcher`.
pub fn search_project(
    root: &Path,
    query: &str,
    options: &SearchOptions,
) -> Result<SearchResults, CoreError> {
    if query.is_empty() || options.max_results == 0 {
        return Ok(SearchResults::default());
    }

    let matcher = RegexMatcherBuilder::new()
        .case_insensitive(!options.case_sensitive)
        .fixed_strings(!options.use_regex)
        .build(query)
        .map_err(|err| CoreError::Search(err.to_string()))?;

    const MAX_SEARCH_FILE_BYTES: u64 = 5 * 1024 * 1024;
    const MAX_SEARCH_HEAP_BYTES: usize = 2 * 1024 * 1024;
    const MAX_SEARCH_FILES: usize = 10_000;

    let mut searcher = SearcherBuilder::new()
        .binary_detection(BinaryDetection::quit(b'\x00'))
        .heap_limit(Some(MAX_SEARCH_HEAP_BYTES))
        .line_number(true)
        .build();

    let walker = WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .max_filesize(Some(MAX_SEARCH_FILE_BYTES))
        .filter_entry(|entry| entry.file_name() != ".git")
        .build();

    let mut results = SearchResults::default();
    let mut matched_files = HashSet::new();
    let mut scanned_files = 0usize;

    for entry in walker {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        scanned_files += 1;
        if scanned_files > MAX_SEARCH_FILES {
            results.truncated = true;
            break;
        }

        let abs_path = entry.path();
        let rel_path = abs_path
            .strip_prefix(root)
            .unwrap_or(abs_path)
            .to_path_buf();

        let _ = searcher.search_path(
            &matcher,
            abs_path,
            UTF8(|line_num, line| {
                if results.matches.len() >= options.max_results {
                    results.truncated = true;
                    return Ok(false);
                }

                let trimmed = line.trim_end_matches(['\r', '\n']);
                let column = find_match_column(&matcher, trimmed);
                let line_text = truncate_chars(trimmed, MAX_LINE_CHARS);

                matched_files.insert(rel_path.clone());
                results.matches.push(SearchMatch {
                    rel_path: rel_path.clone(),
                    line_number: u32::try_from(line_num).unwrap_or(u32::MAX),
                    column,
                    line_text,
                });

                Ok(true)
            }),
        );

        if results.truncated {
            break;
        }
    }

    results.files_matched = matched_files.len();
    Ok(results)
}

fn find_match_column(matcher: &grep_regex::RegexMatcher, line: &str) -> u32 {
    use grep_matcher::Matcher as _;
    match matcher.find(line.as_bytes()) {
        Ok(Some(m)) => {
            let col = line[..m.start()].chars().count() + 1;
            u32::try_from(col).unwrap_or(1)
        }
        _ => 1,
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((idx, _)) => format!("{}...", &text[..idx]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use tempfile::TempDir;

    use super::*;

    fn node(rel: &str, is_dir: bool) -> FileNode {
        FileNode {
            path: PathBuf::from(rel),
            name: Path::new(rel)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(rel)
                .to_owned(),
            depth: rel.matches('/').count(),
            is_dir,
            git_status: None,
            is_ignored: false,
        }
    }

    #[test]
    fn fuzzy_find_excludes_dirs_and_ranks_matches() {
        let nodes = vec![
            node("crates", true),
            node("crates/quark-core/src/lib.rs", false),
            node("crates/quark-ui/src/workspace.rs", false),
            node("README.md", false),
        ];

        let empty = fuzzy_find_files(&nodes, "", 10);
        assert_eq!(empty.len(), 3);
        assert!(empty.iter().all(|m| m.score == 0));

        let hits = fuzzy_find_files(&nodes, "work", 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(
            hits[0].rel_path,
            PathBuf::from("crates/quark-ui/src/workspace.rs")
        );
        assert!(hits[0].score > 0);
        assert!(!hits[0].matched_indices.is_empty());
    }

    #[test]
    fn search_project_handles_case_regex_gitignore_binary_and_truncation() {
        let dir = TempDir::new().unwrap();
        let root = dir.path();

        fs::write(root.join(".gitignore"), "ignored.txt\n").unwrap();
        fs::write(root.join("ignored.txt"), "needle_in_ignored\n").unwrap();
        fs::write(root.join("binary.bin"), b"needle\x00binary").unwrap();
        fs::write(
            root.join("main.rs"),
            "fn main() {\n    let Needle = 1;\n    let needle_two = 2;\n}\n",
        )
        .unwrap();

        // Case-insensitive literal search
        let res = search_project(root, "needle", &SearchOptions::default()).unwrap();
        assert_eq!(res.files_matched, 1);
        assert_eq!(res.matches.len(), 2);
        assert!(!res.truncated);
        assert_eq!(res.matches[0].line_number, 2);
        assert_eq!(res.matches[0].column, 9);

        // Case-sensitive literal search
        let sensitive = search_project(
            root,
            "Needle",
            &SearchOptions {
                case_sensitive: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(sensitive.matches.len(), 1);
        assert_eq!(sensitive.matches[0].line_number, 2);

        // Regex search
        let regex_res = search_project(
            root,
            r"needle_\w+",
            &SearchOptions {
                use_regex: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(regex_res.matches.len(), 1);
        assert_eq!(regex_res.matches[0].line_number, 3);

        // Truncation at max_results = 1
        let truncated = search_project(
            root,
            "needle",
            &SearchOptions {
                max_results: 1,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(truncated.truncated);
        assert_eq!(truncated.matches.len(), 1);
    }
}
