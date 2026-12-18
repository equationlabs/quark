//! Unified diff parser converting `gh pr diff` / `glab mr diff` output into `quark_git::FileDiff`.

use std::borrow::Cow;
use std::path::PathBuf;

use quark_git::{
    DiffHunk, DiffLine, DiffLineKind, FileDiff, FileGitStatus, MAX_DIFF_LINES_PER_FILE,
};

/// Strips ANSI CSI escape sequences (such as color codes emitted by CLIs) from `input`.
#[must_use]
pub fn strip_ansi_codes(input: &str) -> Cow<'_, str> {
    if !input.contains('\x1b') {
        return Cow::Borrowed(input);
    }
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            if matches!(chars.peek(), Some('[')) {
                chars.next();
                for seq_ch in chars.by_ref() {
                    if ('@'..='~').contains(&seq_ch) {
                        break;
                    }
                }
            }
        } else {
            out.push(ch);
        }
    }
    Cow::Owned(out)
}

/// Parses a standard git unified diff (`gh pr diff` / `glab mr diff`) into structured [`FileDiff`] entries.
#[must_use]
pub fn parse_unified_diff(raw: &str) -> Vec<FileDiff> {
    const MAX_PR_DIFF_FILES: usize = 500;
    const MAX_PR_DIFF_LINE_BYTES: usize = 16 * 1024;
    const MAX_PR_TOTAL_DIFF_BYTES: usize = 32 * 1024 * 1024;

    let clean = strip_ansi_codes(raw);
    let mut files = Vec::new();
    let mut current: Option<FileDiff> = None;
    let mut current_hunk: Option<DiffHunk> = None;
    let mut old_line: u32 = 0;
    let mut new_line: u32 = 0;
    let mut total_lines: usize = 0;
    let mut total_bytes: usize = 0;

    let truncate_line = |s: &str| -> String {
        if s.len() <= MAX_PR_DIFF_LINE_BYTES {
            return s.to_owned();
        }
        let mut end = MAX_PR_DIFF_LINE_BYTES;
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        s[..end].to_owned()
    };

    let flush_hunk = |file: &mut Option<FileDiff>, hunk: &mut Option<DiffHunk>| {
        if let (Some(f), Some(h)) = (file.as_mut(), hunk.take()) {
            f.hunks.push(h);
        }
    };

    let flush_file =
        |files: &mut Vec<FileDiff>, file: &mut Option<FileDiff>, hunk: &mut Option<DiffHunk>| {
            flush_hunk(file, hunk);
            if let Some(f) = file.take() {
                files.push(f);
            }
        };

    for line in clean.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            flush_file(&mut files, &mut current, &mut current_hunk);
            if files.len() >= MAX_PR_DIFF_FILES || total_bytes >= MAX_PR_TOTAL_DIFF_BYTES {
                break;
            }
            total_lines = 0;
            let path = parse_diff_git_path(rest);
            current = Some(FileDiff {
                path,
                status: FileGitStatus::Modified,
                is_binary: false,
                truncated: false,
                additions: 0,
                deletions: 0,
                hunks: Vec::new(),
            });
            continue;
        }

        let Some(file) = current.as_mut() else {
            continue;
        };

        if line.starts_with("new file mode ") {
            file.status = FileGitStatus::Added;
            continue;
        }
        if line.starts_with("deleted file mode ") {
            file.status = FileGitStatus::Deleted;
            continue;
        }
        if line.starts_with("rename from ") {
            file.status = FileGitStatus::Renamed;
            continue;
        }
        if let Some(target) = line.strip_prefix("rename to ") {
            file.status = FileGitStatus::Renamed;
            file.path = PathBuf::from(target);
            continue;
        }
        if (line.starts_with("Binary files ") && line.ends_with(" differ"))
            || line == "GIT binary patch"
        {
            file.is_binary = true;
            continue;
        }
        if line.starts_with("index ")
            || line.starts_with("--- ")
            || line.starts_with("+++ ")
            || line.starts_with("similarity index ")
        {
            continue;
        }

        if line.starts_with("@@ ")
            && let Some(hunk) = parse_hunk_header(line)
        {
            if total_lines >= MAX_DIFF_LINES_PER_FILE || total_bytes >= MAX_PR_TOTAL_DIFF_BYTES {
                file.truncated = true;
                flush_hunk(&mut current, &mut current_hunk);
                continue;
            }
            flush_hunk(&mut current, &mut current_hunk);
            old_line = hunk.old_start;
            new_line = hunk.new_start;
            current_hunk = Some(hunk);
            continue;
        }

        if line == r"\ No newline at end of file" {
            continue;
        }

        let Some(hunk) = current_hunk.as_mut() else {
            continue;
        };

        if total_lines >= MAX_DIFF_LINES_PER_FILE || total_bytes >= MAX_PR_TOTAL_DIFF_BYTES {
            file.truncated = true;
            continue;
        }

        if let Some(content) = line.strip_prefix('+') {
            file.additions += 1;
            total_lines += 1;
            let bounded = truncate_line(content);
            total_bytes = total_bytes.saturating_add(bounded.len());
            hunk.lines.push(DiffLine {
                kind: DiffLineKind::Addition,
                old_lineno: None,
                new_lineno: Some(new_line),
                content: bounded,
            });
            new_line += 1;
        } else if let Some(content) = line.strip_prefix('-') {
            file.deletions += 1;
            total_lines += 1;
            let bounded = truncate_line(content);
            total_bytes = total_bytes.saturating_add(bounded.len());
            hunk.lines.push(DiffLine {
                kind: DiffLineKind::Deletion,
                old_lineno: Some(old_line),
                new_lineno: None,
                content: bounded,
            });
            old_line += 1;
        } else if let Some(content) = line.strip_prefix(' ') {
            total_lines += 1;
            let bounded = truncate_line(content);
            total_bytes = total_bytes.saturating_add(bounded.len());
            hunk.lines.push(DiffLine {
                kind: DiffLineKind::Context,
                old_lineno: Some(old_line),
                new_lineno: Some(new_line),
                content: bounded,
            });
            old_line += 1;
            new_line += 1;
        }
    }

    flush_file(&mut files, &mut current, &mut current_hunk);
    files
}

fn parse_diff_git_path(rest: &str) -> PathBuf {
    if let Some((_, b_part)) = rest.split_once(" b/") {
        return PathBuf::from(b_part.trim());
    }
    if let Some(first) = rest.split_whitespace().last() {
        return PathBuf::from(first.trim_start_matches("b/"));
    }
    PathBuf::from(rest)
}

fn parse_hunk_header(header: &str) -> Option<DiffHunk> {
    let after_at = header.strip_prefix("@@ ")?;
    let (ranges, _) = after_at.split_once(" @@")?;
    let (old_part, new_part) = ranges.split_once(' ')?;
    let (old_start, old_lines) = parse_range(old_part.strip_prefix('-')?)?;
    let (new_start, new_lines) = parse_range(new_part.strip_prefix('+')?)?;

    Some(DiffHunk {
        header: header.to_owned(),
        old_start,
        old_lines,
        new_start,
        new_lines,
        lines: Vec::new(),
    })
}

fn parse_range(spec: &str) -> Option<(u32, u32)> {
    match spec.split_once(',') {
        Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
        None => Some((spec.parse().ok()?, 1)),
    }
}

#[cfg(test)]
mod tests {
    use quark_git::{DiffLineKind, FileGitStatus};

    use super::{parse_unified_diff, strip_ansi_codes};

    #[test]
    fn parses_modified_added_deleted_renamed_and_binary_files() {
        let patch = "\
diff --git a/src/lib.rs b/src/lib.rs
index 1111111..2222222 100644
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1,3 +1,4 @@
 fn main() {
-    old();
+    new();
+    extra();
 }
diff --git a/new.txt b/new.txt
new file mode 100644
index 0000000..3333333
--- /dev/null
+++ b/new.txt
@@ -0,0 +1 @@
+hello
diff --git a/gone.txt b/gone.txt
deleted file mode 100644
index 4444444..0000000
--- a/gone.txt
+++ /dev/null
@@ -1 +0,0 @@
-bye
diff --git a/old_name.rs b/new_name.rs
similarity index 100%
rename from old_name.rs
rename to new_name.rs
diff --git a/logo.png b/logo.png
Binary files a/logo.png and b/logo.png differ
";

        let files = parse_unified_diff(patch);
        assert_eq!(files.len(), 5);

        assert_eq!(files[0].status, FileGitStatus::Modified);
        assert_eq!(files[0].additions, 2);
        assert_eq!(files[0].deletions, 1);
        assert_eq!(files[0].hunks[0].lines[1].kind, DiffLineKind::Deletion);
        assert_eq!(files[0].hunks[0].lines[2].new_lineno, Some(2));

        assert_eq!(files[1].status, FileGitStatus::Added);
        assert_eq!(files[1].additions, 1);

        assert_eq!(files[2].status, FileGitStatus::Deleted);
        assert_eq!(files[2].deletions, 1);

        assert_eq!(files[3].status, FileGitStatus::Renamed);
        assert_eq!(files[3].path.to_string_lossy(), "new_name.rs");

        assert!(files[4].is_binary);
    }

    #[test]
    fn strips_ansi_sequences_and_parses_glab_diff() {
        let colored = "\x1b[1mdiff --git a/app.rs b/app.rs\x1b[0m\n--- a/app.rs\n+++ b/app.rs\n@@ -1 +1 @@\n\x1b[31m-old\x1b[0m\n\x1b[32m+new\x1b[0m\n";
        assert_eq!(
            strip_ansi_codes(colored),
            "diff --git a/app.rs b/app.rs\n--- a/app.rs\n+++ b/app.rs\n@@ -1 +1 @@\n-old\n+new\n"
        );
        let files = parse_unified_diff(colored);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].additions, 1);
        assert_eq!(files[0].deletions, 1);
    }
}
