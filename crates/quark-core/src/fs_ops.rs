//! Safe workspace filesystem operations (create and move entries).
//!
//! All paths are validated as repository-relative normal paths without `.git`
//! access, traversal segments, or symlink escapes outside `repo_root`.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::CoreError;

/// Kind of filesystem entry to create inside a workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateEntryKind {
    File,
    Directory,
}

/// Result of validating or executing a workspace move operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveOutcome {
    /// Destination path relative to the repository root.
    pub dest_rel: PathBuf,
    /// `true` if the entry actually changes location, `false` for a no-op move.
    pub moved: bool,
}

fn validate_normal_relative_path(path: &Path, allow_empty: bool) -> Result<PathBuf, CoreError> {
    if path.as_os_str().as_encoded_bytes().contains(&0) {
        return Err(CoreError::InvalidEntryPath(
            "path must not contain NUL bytes".to_owned(),
        ));
    }

    let mut normalized = PathBuf::new();
    let mut count = 0usize;

    for component in path.components() {
        match component {
            Component::Normal(seg) => {
                if seg == OsStr::new(".git") {
                    return Err(CoreError::InvalidEntryPath(".git is reserved".to_owned()));
                }
                if seg.to_str().is_some_and(|s| s.trim().is_empty()) {
                    return Err(CoreError::InvalidEntryPath(
                        "path segment cannot be whitespace-only".to_owned(),
                    ));
                }
                normalized.push(seg);
                count += 1;
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(CoreError::InvalidEntryPath(
                    "absolute paths are not allowed".to_owned(),
                ));
            }
            Component::ParentDir => {
                return Err(CoreError::InvalidEntryPath(
                    "parent directory traversal (..) is not allowed".to_owned(),
                ));
            }
            Component::CurDir => {
                return Err(CoreError::InvalidEntryPath(
                    "current directory segment (.) is not allowed".to_owned(),
                ));
            }
        }
    }

    if count == 0 && !allow_empty {
        return Err(CoreError::InvalidEntryPath(
            "path must not be empty".to_owned(),
        ));
    }

    Ok(normalized)
}

/// Validates `parent_rel` and user-provided relative `input`, returning the
/// joined repository-relative path.
pub fn validate_relative_entry_path(parent_rel: &Path, input: &str) -> Result<PathBuf, CoreError> {
    let mut rel = validate_normal_relative_path(parent_rel, true)?;

    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidEntryPath(
            "entry name must not be empty".to_owned(),
        ));
    }
    if trimmed.contains('\0') {
        return Err(CoreError::InvalidEntryPath(
            "path must not contain NUL bytes".to_owned(),
        ));
    }
    if trimmed.contains('\\') {
        return Err(CoreError::InvalidEntryPath(
            "backslashes are not allowed in entry paths".to_owned(),
        ));
    }
    if trimmed.starts_with('/') {
        return Err(CoreError::InvalidEntryPath(
            "absolute paths are not allowed".to_owned(),
        ));
    }

    // Check raw slash-delimited segments because `Path::components()` silently
    // drops interior `.` segments (e.g. `a/./b`).
    for raw in trimmed.split('/') {
        if raw.is_empty() {
            continue;
        }
        if raw == "." {
            return Err(CoreError::InvalidEntryPath(
                "current directory segment (.) is not allowed".to_owned(),
            ));
        }
        if raw == ".." {
            return Err(CoreError::InvalidEntryPath(
                "parent directory traversal (..) is not allowed".to_owned(),
            ));
        }
        if raw == ".git" {
            return Err(CoreError::InvalidEntryPath(".git is reserved".to_owned()));
        }
        if raw.trim().is_empty() {
            return Err(CoreError::InvalidEntryPath(
                "path segment cannot be whitespace-only".to_owned(),
            ));
        }
    }

    let suffix = validate_normal_relative_path(Path::new(trimmed), false)?;
    rel.push(suffix);
    Ok(rel)
}

/// Creates a new file or directory at `parent_rel/name` inside `repo_root`,
/// creating any missing intermediate directories.
pub fn create_workspace_entry(
    repo_root: &Path,
    parent_rel: &Path,
    name: &str,
    kind: CreateEntryKind,
) -> Result<PathBuf, CoreError> {
    let rel = validate_relative_entry_path(parent_rel, name)?;
    let canonical_root = fs::canonicalize(repo_root)?;
    let abs_target = canonical_root.join(&rel);

    if fs::symlink_metadata(&abs_target).is_ok() {
        return Err(CoreError::EntryAlreadyExists(rel));
    }

    let mut ancestor = abs_target.as_path();
    while fs::symlink_metadata(ancestor).is_err() {
        match ancestor.parent() {
            Some(parent) => ancestor = parent,
            None => return Err(CoreError::PathEscapesRepo),
        }
    }

    let canonical_ancestor = fs::canonicalize(ancestor)?;
    if !canonical_ancestor.starts_with(&canonical_root) {
        return Err(CoreError::PathEscapesRepo);
    }
    if ancestor != abs_target && !fs::metadata(ancestor)?.is_dir() {
        return Err(CoreError::InvalidEntryPath(
            "parent path is not a directory".to_owned(),
        ));
    }

    if let Some(parent) = abs_target.parent()
        && parent != canonical_root
    {
        fs::create_dir_all(parent)?;
        let canonical_parent = fs::canonicalize(parent)?;
        if !canonical_parent.starts_with(&canonical_root) {
            return Err(CoreError::PathEscapesRepo);
        }
    }

    let create_result = match kind {
        CreateEntryKind::File => fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&abs_target)
            .map(|_| ()),
        CreateEntryKind::Directory => fs::create_dir(&abs_target),
    };

    create_result.map_err(|err| {
        if err.kind() == io::ErrorKind::AlreadyExists {
            CoreError::EntryAlreadyExists(rel.clone())
        } else {
            CoreError::Io(err)
        }
    })?;

    Ok(rel)
}

/// Validates moving `source_rel` into `target_dir_rel` without touching disk.
pub fn validate_move_entry(
    source_rel: &Path,
    target_dir_rel: &Path,
) -> Result<MoveOutcome, CoreError> {
    let source = validate_normal_relative_path(source_rel, false)?;
    let target_dir = validate_normal_relative_path(target_dir_rel, true)?;

    if target_dir == source || target_dir.starts_with(&source) {
        return Err(CoreError::CannotMoveIntoSelf);
    }

    let file_name = source
        .file_name()
        .ok_or_else(|| CoreError::InvalidEntryPath("source path has no file name".to_owned()))?;

    let dest_rel = if target_dir.as_os_str().is_empty() {
        PathBuf::from(file_name)
    } else {
        target_dir.join(file_name)
    };

    let moved = dest_rel != source;
    Ok(MoveOutcome { dest_rel, moved })
}

/// Moves `source_rel` into `target_dir_rel` inside `repo_root`.
///
/// Refuses symlink sources/targets, paths escaping `repo_root`, self-moves,
/// and collisions with existing destination entries.
pub fn move_workspace_entry(
    repo_root: &Path,
    source_rel: &Path,
    target_dir_rel: &Path,
) -> Result<MoveOutcome, CoreError> {
    let outcome = validate_move_entry(source_rel, target_dir_rel)?;
    let canonical_root = fs::canonicalize(repo_root)?;

    let source_abs = canonical_root.join(source_rel);
    let source_meta = fs::symlink_metadata(&source_abs)?;
    if source_meta.file_type().is_symlink() {
        return Err(CoreError::PathEscapesRepo);
    }
    if !fs::canonicalize(&source_abs)?.starts_with(&canonical_root) {
        return Err(CoreError::PathEscapesRepo);
    }

    if !outcome.moved {
        return Ok(outcome);
    }

    let target_dir_abs = if target_dir_rel.as_os_str().is_empty() {
        canonical_root.clone()
    } else {
        canonical_root.join(target_dir_rel)
    };
    let target_meta = fs::symlink_metadata(&target_dir_abs)?;
    if target_meta.file_type().is_symlink() {
        return Err(CoreError::PathEscapesRepo);
    }
    if !target_meta.is_dir() {
        return Err(CoreError::InvalidEntryPath(
            "target path is not a directory".to_owned(),
        ));
    }
    if !fs::canonicalize(&target_dir_abs)?.starts_with(&canonical_root) {
        return Err(CoreError::PathEscapesRepo);
    }

    let dest_abs = canonical_root.join(&outcome.dest_rel);
    if fs::symlink_metadata(&dest_abs).is_ok() {
        return Err(CoreError::EntryAlreadyExists(outcome.dest_rel));
    }

    fs::rename(&source_abs, &dest_abs)?;
    Ok(outcome)
}

/// Validates deleting `target_rel` inside a workspace without touching disk.
pub fn validate_delete_entry(target_rel: &Path) -> Result<PathBuf, CoreError> {
    validate_normal_relative_path(target_rel, false)
}

/// Permanently deletes a file or directory at `target_rel` inside `repo_root`.
///
/// Refuses repository root, traversal paths, `.git`, symlinks, and any path
/// resolving outside `repo_root`.
pub fn delete_workspace_entry(repo_root: &Path, target_rel: &Path) -> Result<PathBuf, CoreError> {
    let rel = validate_delete_entry(target_rel)?;
    let canonical_root = fs::canonicalize(repo_root)?;
    let target_abs = canonical_root.join(&rel);
    let meta = fs::symlink_metadata(&target_abs)?;
    if meta.file_type().is_symlink() {
        return Err(CoreError::PathEscapesRepo);
    }
    if !fs::canonicalize(&target_abs)?.starts_with(&canonical_root) {
        return Err(CoreError::PathEscapesRepo);
    }
    if meta.is_dir() {
        fs::remove_dir_all(&target_abs)?;
    } else {
        fs::remove_file(&target_abs)?;
    }
    Ok(rel)
}

/// Validates renaming `source_rel` to a single new leaf name inside its current directory.
pub fn validate_rename_entry(source_rel: &Path, new_name: &str) -> Result<MoveOutcome, CoreError> {
    let source = validate_normal_relative_path(source_rel, false)?;

    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidEntryPath(
            "entry name must not be empty".to_owned(),
        ));
    }
    if trimmed.contains('\0') {
        return Err(CoreError::InvalidEntryPath(
            "path must not contain NUL bytes".to_owned(),
        ));
    }
    if trimmed.contains('/') || trimmed.contains('\\') {
        return Err(CoreError::InvalidEntryPath(
            "rename must be a single name without path separators".to_owned(),
        ));
    }
    if matches!(trimmed, "." | ".." | ".git") {
        return Err(CoreError::InvalidEntryPath(
            "entry name is reserved".to_owned(),
        ));
    }

    let validated = validate_normal_relative_path(Path::new(trimmed), false)?;
    if validated.components().count() != 1 {
        return Err(CoreError::InvalidEntryPath(
            "rename must be a single name".to_owned(),
        ));
    }

    let dest_rel = match source.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(validated),
        _ => validated,
    };
    let moved = dest_rel != source;
    Ok(MoveOutcome { dest_rel, moved })
}

/// Renames `source_rel` to `new_name` within its current directory inside `repo_root`.
///
/// Refuses symlinks, paths escaping `repo_root`, `.git`, path separators, and
/// collisions with different existing entries (while allowing case-only renames
/// on case-insensitive filesystems such as macOS APFS).
pub fn rename_workspace_entry(
    repo_root: &Path,
    source_rel: &Path,
    new_name: &str,
) -> Result<MoveOutcome, CoreError> {
    let outcome = validate_rename_entry(source_rel, new_name)?;
    let canonical_root = fs::canonicalize(repo_root)?;

    let source_abs = canonical_root.join(source_rel);
    let source_meta = fs::symlink_metadata(&source_abs)?;
    if source_meta.file_type().is_symlink() {
        return Err(CoreError::PathEscapesRepo);
    }
    if !fs::canonicalize(&source_abs)?.starts_with(&canonical_root) {
        return Err(CoreError::PathEscapesRepo);
    }

    if !outcome.moved {
        return Ok(outcome);
    }

    let dest_abs = canonical_root.join(&outcome.dest_rel);
    if let Ok(dest_meta) = fs::symlink_metadata(&dest_abs) {
        #[cfg(unix)]
        let same_entry = {
            use std::os::unix::fs::MetadataExt as _;
            source_meta.dev() == dest_meta.dev() && source_meta.ino() == dest_meta.ino()
        };
        #[cfg(not(unix))]
        let same_entry = {
            let _ = &dest_meta;
            false
        };
        if !same_entry {
            return Err(CoreError::EntryAlreadyExists(outcome.dest_rel));
        }
    }

    fs::rename(&source_abs, &dest_abs)?;
    Ok(outcome)
}

/// Formats a copy filename following macOS Finder conventions.
///
/// - `attempt == 0` returns `file_name` unchanged.
/// - `attempt == 1` appends `" copy"` before the extension (or at the end for directories/dotfiles).
/// - `attempt >= 2` appends `" copy {attempt}"`.
#[must_use]
pub fn format_copy_name(file_name: &str, is_dir: bool, attempt: usize) -> String {
    if attempt == 0 {
        return file_name.to_owned();
    }
    let suffix = if attempt == 1 {
        " copy".to_owned()
    } else {
        format!(" copy {attempt}")
    };
    if is_dir {
        return format!("{file_name}{suffix}");
    }
    match file_name.rfind('.') {
        Some(idx) if idx > 0 => {
            let (stem, ext) = file_name.split_at(idx);
            format!("{stem}{suffix}{ext}")
        }
        _ => format!("{file_name}{suffix}"),
    }
}

fn copy_file_atomic(src: &Path, dst: &Path) -> Result<(), CoreError> {
    let mut reader = fs::File::open(src)?;
    let mut writer = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dst)?;
    io::copy(&mut reader, &mut writer)?;
    Ok(())
}

fn copy_dir_recursive(
    canonical_root: &Path,
    src_dir: &Path,
    dst_dir: &Path,
) -> Result<(), CoreError> {
    fs::create_dir(dst_dir)?;
    for entry in fs::read_dir(src_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == OsStr::new(".git") {
            continue;
        }
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let src_child = entry.path();
        if !fs::canonicalize(&src_child)?.starts_with(canonical_root) {
            continue;
        }
        let dst_child = dst_dir.join(&name);
        if file_type.is_dir() {
            copy_dir_recursive(canonical_root, &src_child, &dst_child)?;
        } else if file_type.is_file() {
            copy_file_atomic(&src_child, &dst_child)?;
        }
    }
    Ok(())
}

/// Copies a file or directory from `source_rel` into `target_dir_rel` inside `repo_root`.
///
/// Auto-generates macOS-style copy names (`"foo copy.rs"`, `"foo copy 2.rs"`) on collision
/// or when pasting into the same parent directory. Refuses symlinks, `.git`, paths escaping
/// `repo_root`, and copying a directory into itself or a descendant.
pub fn copy_workspace_entry(
    repo_root: &Path,
    source_rel: &Path,
    target_dir_rel: &Path,
) -> Result<PathBuf, CoreError> {
    let source = validate_normal_relative_path(source_rel, false)?;
    let target_dir = validate_normal_relative_path(target_dir_rel, true)?;
    let canonical_root = fs::canonicalize(repo_root)?;

    let source_abs = canonical_root.join(&source);
    let source_meta = fs::symlink_metadata(&source_abs)?;
    if source_meta.file_type().is_symlink() {
        return Err(CoreError::PathEscapesRepo);
    }
    if !fs::canonicalize(&source_abs)?.starts_with(&canonical_root) {
        return Err(CoreError::PathEscapesRepo);
    }

    let is_dir = source_meta.is_dir();
    if is_dir && (target_dir == source || target_dir.starts_with(&source)) {
        return Err(CoreError::CannotMoveIntoSelf);
    }

    let target_dir_abs = if target_dir.as_os_str().is_empty() {
        canonical_root.clone()
    } else {
        canonical_root.join(&target_dir)
    };
    let target_meta = fs::symlink_metadata(&target_dir_abs)?;
    if target_meta.file_type().is_symlink() {
        return Err(CoreError::PathEscapesRepo);
    }
    if !target_meta.is_dir() {
        return Err(CoreError::InvalidEntryPath(
            "target path is not a directory".to_owned(),
        ));
    }
    if !fs::canonicalize(&target_dir_abs)?.starts_with(&canonical_root) {
        return Err(CoreError::PathEscapesRepo);
    }

    let source_name = source
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(|| CoreError::InvalidEntryPath("source path has no valid name".to_owned()))?;
    let source_parent = source.parent().unwrap_or_else(|| Path::new(""));
    let start_attempt = usize::from(source_parent == target_dir.as_path());

    let mut chosen_rel = None;
    for attempt in start_attempt..(start_attempt + 1000) {
        let candidate_name = format_copy_name(source_name, is_dir, attempt);
        let candidate_rel = if target_dir.as_os_str().is_empty() {
            PathBuf::from(candidate_name)
        } else {
            target_dir.join(candidate_name)
        };
        if fs::symlink_metadata(canonical_root.join(&candidate_rel)).is_err() {
            chosen_rel = Some(candidate_rel);
            break;
        }
    }

    let dest_rel = chosen_rel.ok_or_else(|| {
        CoreError::EntryAlreadyExists(target_dir.join(format_copy_name(
            source_name,
            is_dir,
            start_attempt,
        )))
    })?;
    let dest_abs = canonical_root.join(&dest_rel);

    if is_dir {
        copy_dir_recursive(&canonical_root, &source_abs, &dest_abs)?;
    } else {
        copy_file_atomic(&source_abs, &dest_abs)?;
    }
    Ok(dest_rel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn create_file_and_dir_at_root_and_subfolder() {
        let dir = tempdir().expect("tempdir");
        let root = dir.path();

        let file_rel =
            create_workspace_entry(root, Path::new(""), "notes.md", CreateEntryKind::File)
                .expect("create root file");
        assert_eq!(file_rel, PathBuf::from("notes.md"));
        assert!(root.join("notes.md").is_file());

        let dir_rel =
            create_workspace_entry(root, Path::new(""), "src", CreateEntryKind::Directory)
                .expect("create root dir");
        assert_eq!(dir_rel, PathBuf::from("src"));
        assert!(root.join("src").is_dir());

        let nested_file =
            create_workspace_entry(root, Path::new("src"), "lib.rs", CreateEntryKind::File)
                .expect("create nested file");
        assert_eq!(nested_file, PathBuf::from("src/lib.rs"));
        assert!(root.join("src/lib.rs").is_file());

        let nested_dir =
            create_workspace_entry(root, Path::new("src"), "models", CreateEntryKind::Directory)
                .expect("create nested dir");
        assert_eq!(nested_dir, PathBuf::from("src/models"));
        assert!(root.join("src/models").is_dir());
    }

    #[test]
    fn create_nested_relative_paths() {
        let dir = tempdir().expect("tempdir");
        let root = dir.path();

        let file_rel =
            create_workspace_entry(root, Path::new(""), "a/b/c.rs", CreateEntryKind::File)
                .expect("create nested relative file");
        assert_eq!(file_rel, PathBuf::from("a/b/c.rs"));
        assert!(root.join("a/b/c.rs").is_file());

        let dir_rel =
            create_workspace_entry(root, Path::new(""), "x/y/z", CreateEntryKind::Directory)
                .expect("create nested relative dir");
        assert_eq!(dir_rel, PathBuf::from("x/y/z"));
        assert!(root.join("x/y/z").is_dir());
    }

    #[test]
    fn reject_invalid_create_paths() {
        let dir = tempdir().expect("tempdir");
        let root = dir.path();

        for bad in [
            "",
            "   ",
            ".",
            "..",
            "a/./b",
            "a/../b",
            "/etc/passwd",
            ".git",
            ".git/hooks/x",
            "src/.git/config",
            "foo\0bar",
            "a\\b.rs",
            "src/   /file.rs",
        ] {
            let err = create_workspace_entry(root, Path::new(""), bad, CreateEntryKind::File)
                .expect_err(&format!("expected error for {bad:?}"));
            assert!(
                matches!(err, CoreError::InvalidEntryPath(_)),
                "unexpected error for {bad:?}: {err:?}"
            );
        }

        let err = create_workspace_entry(root, Path::new(".git"), "config", CreateEntryKind::File)
            .expect_err("expected .git parent error");
        assert!(matches!(err, CoreError::InvalidEntryPath(_)));
    }

    #[test]
    fn reject_existing_entry_and_non_directory_parent() {
        let dir = tempdir().expect("tempdir");
        let root = dir.path();

        fs::write(root.join("README.md"), "original").expect("write readme");
        fs::create_dir(root.join("docs")).expect("create docs");

        let err = create_workspace_entry(root, Path::new(""), "README.md", CreateEntryKind::File)
            .expect_err("expected EntryAlreadyExists");
        assert!(matches!(err, CoreError::EntryAlreadyExists(ref p) if p == Path::new("README.md")));
        assert_eq!(
            fs::read_to_string(root.join("README.md")).expect("read readme"),
            "original"
        );

        let err = create_workspace_entry(root, Path::new(""), "docs", CreateEntryKind::Directory)
            .expect_err("expected EntryAlreadyExists");
        assert!(matches!(err, CoreError::EntryAlreadyExists(ref p) if p == Path::new("docs")));

        let err = create_workspace_entry(
            root,
            Path::new(""),
            "README.md/sub.rs",
            CreateEntryKind::File,
        )
        .expect_err("expected error creating under file");
        assert!(matches!(err, CoreError::InvalidEntryPath(_)));
    }

    #[test]
    fn move_file_folder_and_root_and_noop() {
        let dir = tempdir().expect("tempdir");
        let root = dir.path();

        fs::write(root.join("a.txt"), "hello").expect("write a.txt");
        fs::create_dir_all(root.join("pkg/sub")).expect("create pkg/sub");
        fs::write(root.join("pkg/sub/item.rs"), "fn main() {}").expect("write item.rs");
        fs::create_dir(root.join("dest")).expect("create dest");

        // Move file into folder.
        let outcome =
            move_workspace_entry(root, Path::new("a.txt"), Path::new("dest")).expect("move file");
        assert_eq!(
            outcome,
            MoveOutcome {
                dest_rel: PathBuf::from("dest/a.txt"),
                moved: true,
            }
        );
        assert!(!root.join("a.txt").exists());
        assert_eq!(
            fs::read_to_string(root.join("dest/a.txt")).expect("read moved file"),
            "hello"
        );

        // Move folder with nested files into another folder.
        let outcome =
            move_workspace_entry(root, Path::new("pkg"), Path::new("dest")).expect("move folder");
        assert_eq!(
            outcome,
            MoveOutcome {
                dest_rel: PathBuf::from("dest/pkg"),
                moved: true,
            }
        );
        assert!(!root.join("pkg").exists());
        assert!(root.join("dest/pkg/sub/item.rs").is_file());

        // Same-parent no-op.
        let outcome = move_workspace_entry(root, Path::new("dest/a.txt"), Path::new("dest"))
            .expect("noop move");
        assert_eq!(
            outcome,
            MoveOutcome {
                dest_rel: PathBuf::from("dest/a.txt"),
                moved: false,
            }
        );

        // Move nested item back to repo root.
        let outcome = move_workspace_entry(root, Path::new("dest/a.txt"), Path::new(""))
            .expect("move to root");
        assert_eq!(
            outcome,
            MoveOutcome {
                dest_rel: PathBuf::from("a.txt"),
                moved: true,
            }
        );
        assert!(root.join("a.txt").is_file());
    }

    #[test]
    fn reject_self_move_collision_and_git_paths() {
        let dir = tempdir().expect("tempdir");
        let root = dir.path();

        fs::create_dir_all(root.join("src/nested")).expect("create src/nested");
        fs::create_dir(root.join("out")).expect("create out");
        fs::write(root.join("a.txt"), "new").expect("write a.txt");
        fs::write(root.join("out/a.txt"), "existing").expect("write out/a.txt");

        let err = move_workspace_entry(root, Path::new("src"), Path::new("src"))
            .expect_err("expected CannotMoveIntoSelf");
        assert!(matches!(err, CoreError::CannotMoveIntoSelf));

        let err = move_workspace_entry(root, Path::new("src"), Path::new("src/nested"))
            .expect_err("expected CannotMoveIntoSelf");
        assert!(matches!(err, CoreError::CannotMoveIntoSelf));

        let err = move_workspace_entry(root, Path::new("a.txt"), Path::new("out"))
            .expect_err("expected EntryAlreadyExists");
        assert!(matches!(err, CoreError::EntryAlreadyExists(ref p) if p == Path::new("out/a.txt")));
        assert_eq!(
            fs::read_to_string(root.join("out/a.txt")).expect("read existing"),
            "existing"
        );
        assert_eq!(
            fs::read_to_string(root.join("a.txt")).expect("read source"),
            "new"
        );

        let err = move_workspace_entry(root, Path::new(".git"), Path::new("out"))
            .expect_err("expected InvalidEntryPath for .git source");
        assert!(matches!(err, CoreError::InvalidEntryPath(_)));

        let err = move_workspace_entry(root, Path::new("a.txt"), Path::new(".git"))
            .expect_err("expected InvalidEntryPath for .git target");
        assert!(matches!(err, CoreError::InvalidEntryPath(_)));
    }

    #[cfg(unix)]
    #[test]
    fn reject_symlink_escape_on_create_and_move() {
        use std::os::unix::fs::symlink;

        let repo_dir = tempdir().expect("repo tempdir");
        let outside_dir = tempdir().expect("outside tempdir");
        let root = repo_dir.path();

        symlink(outside_dir.path(), root.join("escape")).expect("create escape symlink");
        fs::write(root.join("file.txt"), "inside").expect("write file.txt");

        let err = create_workspace_entry(
            root,
            Path::new("escape"),
            "pwned.txt",
            CreateEntryKind::File,
        )
        .expect_err("expected PathEscapesRepo on create");
        assert!(matches!(err, CoreError::PathEscapesRepo));
        assert!(!outside_dir.path().join("pwned.txt").exists());

        let err = move_workspace_entry(root, Path::new("file.txt"), Path::new("escape"))
            .expect_err("expected PathEscapesRepo on move target");
        assert!(matches!(err, CoreError::PathEscapesRepo));
        assert!(root.join("file.txt").is_file());

        let err = move_workspace_entry(root, Path::new("escape"), Path::new(""))
            .expect_err("expected PathEscapesRepo on move symlink source");
        assert!(matches!(err, CoreError::PathEscapesRepo));
    }

    #[test]
    fn delete_file_and_nested_dir_and_reject_invalid_targets() {
        let dir = tempdir().expect("tempdir");
        let root = dir.path();

        fs::write(root.join("note.txt"), "hello").expect("write note");
        fs::create_dir_all(root.join("pkg/sub")).expect("create pkg/sub");
        fs::write(root.join("pkg/sub/mod.rs"), "// mod").expect("write mod.rs");
        fs::create_dir_all(root.join(".git")).expect("create .git");
        fs::write(root.join(".git/config"), "cfg").expect("write .git/config");

        let deleted_file = delete_workspace_entry(root, Path::new("note.txt")).expect("del file");
        assert_eq!(deleted_file, PathBuf::from("note.txt"));
        assert!(!root.join("note.txt").exists());

        let deleted_dir = delete_workspace_entry(root, Path::new("pkg")).expect("del dir");
        assert_eq!(deleted_dir, PathBuf::from("pkg"));
        assert!(!root.join("pkg").exists());

        for bad in ["", ".", "..", ".git", ".git/config"] {
            let err = delete_workspace_entry(root, Path::new(bad))
                .expect_err("expected InvalidEntryPath");
            assert!(matches!(err, CoreError::InvalidEntryPath(_)));
        }
        assert!(root.join(".git/config").is_file());

        let err = delete_workspace_entry(root, Path::new("missing.txt"))
            .expect_err("expected Io NotFound");
        assert!(matches!(err, CoreError::Io(_)));
    }

    #[cfg(unix)]
    #[test]
    fn reject_symlink_escape_on_delete() {
        use std::os::unix::fs::symlink;

        let repo_dir = tempdir().expect("repo tempdir");
        let outside_dir = tempdir().expect("outside tempdir");
        let root = repo_dir.path();
        let outside_file = outside_dir.path().join("keep.txt");
        fs::write(&outside_file, "safe").expect("write outside file");
        symlink(&outside_file, root.join("link.txt")).expect("create symlink");

        let err = delete_workspace_entry(root, Path::new("link.txt"))
            .expect_err("expected PathEscapesRepo on delete symlink");
        assert!(matches!(err, CoreError::PathEscapesRepo));
        assert!(outside_file.is_file());
        assert_eq!(
            fs::read_to_string(&outside_file).expect("read outside file"),
            "safe"
        );
    }

    #[test]
    fn rename_file_folder_case_only_and_reject_invalid_or_colliding() {
        let dir = tempdir().expect("tempdir");
        let root = dir.path();

        fs::write(root.join("notes.txt"), "hello").expect("write notes");
        fs::write(root.join("other.txt"), "keep").expect("write other");
        fs::create_dir_all(root.join("pkg/sub")).expect("create pkg/sub");
        fs::write(root.join("pkg/sub/lib.rs"), "// lib").expect("write lib.rs");
        fs::create_dir_all(root.join(".git")).expect("create .git");

        // Same-name no-op.
        let noop = rename_workspace_entry(root, Path::new("notes.txt"), "notes.txt")
            .expect("same-name noop");
        assert!(!noop.moved);
        assert_eq!(noop.dest_rel, PathBuf::from("notes.txt"));

        // Case-only rename (allowed on case-insensitive filesystems like APFS).
        let case_renamed = rename_workspace_entry(root, Path::new("notes.txt"), "Notes.txt")
            .expect("case-only rename");
        assert!(case_renamed.moved);
        assert_eq!(case_renamed.dest_rel, PathBuf::from("Notes.txt"));
        assert_eq!(
            fs::read_to_string(root.join("Notes.txt")).expect("read renamed"),
            "hello"
        );

        // Rename root file to a different name.
        let renamed_file =
            rename_workspace_entry(root, Path::new("Notes.txt"), "guide.md").expect("rename file");
        assert!(renamed_file.moved);
        assert!(root.join("guide.md").is_file());

        // Rename nested file inside subfolder.
        let nested = rename_workspace_entry(root, Path::new("pkg/sub/lib.rs"), "mod.rs")
            .expect("rename nested file");
        assert_eq!(nested.dest_rel, PathBuf::from("pkg/sub/mod.rs"));
        assert!(root.join("pkg/sub/mod.rs").is_file());

        // Rename folder containing nested files.
        let renamed_dir =
            rename_workspace_entry(root, Path::new("pkg"), "core_pkg").expect("rename folder");
        assert_eq!(renamed_dir.dest_rel, PathBuf::from("core_pkg"));
        assert!(root.join("core_pkg/sub/mod.rs").is_file());
        assert!(!root.join("pkg").exists());

        // Reject collision with another existing file.
        let err = rename_workspace_entry(root, Path::new("guide.md"), "other.txt")
            .expect_err("expected EntryAlreadyExists");
        assert!(matches!(err, CoreError::EntryAlreadyExists(_)));
        assert_eq!(
            fs::read_to_string(root.join("guide.md")).expect("read guide"),
            "hello"
        );
        assert_eq!(
            fs::read_to_string(root.join("other.txt")).expect("read other"),
            "keep"
        );

        // Reject invalid leaf names.
        for bad in ["", "   ", ".", "..", ".git", "a/b.rs", "a\\b.rs", "x\0y"] {
            let err = rename_workspace_entry(root, Path::new("guide.md"), bad)
                .expect_err("expected InvalidEntryPath");
            assert!(matches!(err, CoreError::InvalidEntryPath(_)));
        }

        // Reject renaming .git itself.
        let err = rename_workspace_entry(root, Path::new(".git"), "git_bak")
            .expect_err("expected InvalidEntryPath for .git");
        assert!(matches!(err, CoreError::InvalidEntryPath(_)));
    }

    #[cfg(unix)]
    #[test]
    fn reject_symlink_source_on_rename() {
        use std::os::unix::fs::symlink;

        let repo_dir = tempdir().expect("repo tempdir");
        let outside_dir = tempdir().expect("outside tempdir");
        let root = repo_dir.path();
        let outside_file = outside_dir.path().join("target.txt");
        fs::write(&outside_file, "safe").expect("write outside file");
        symlink(&outside_file, root.join("link.txt")).expect("create symlink");

        let err = rename_workspace_entry(root, Path::new("link.txt"), "renamed.txt")
            .expect_err("expected PathEscapesRepo on rename symlink");
        assert!(matches!(err, CoreError::PathEscapesRepo));
        assert!(outside_file.is_file());
    }

    #[test]
    fn format_copy_name_handles_extensions_dotfiles_and_dirs() {
        assert_eq!(format_copy_name("lib.rs", false, 0), "lib.rs");
        assert_eq!(format_copy_name("lib.rs", false, 1), "lib copy.rs");
        assert_eq!(format_copy_name("lib.rs", false, 2), "lib copy 2.rs");
        assert_eq!(format_copy_name(".gitignore", false, 1), ".gitignore copy");
        assert_eq!(
            format_copy_name("app.test.ts", false, 1),
            "app.test copy.ts"
        );
        assert_eq!(format_copy_name("Makefile", false, 1), "Makefile copy");
        assert_eq!(format_copy_name("v1.5.0", true, 1), "v1.5.0 copy");
        assert_eq!(format_copy_name("v1.5.0", true, 2), "v1.5.0 copy 2");
    }

    #[test]
    fn copy_file_and_dir_recursively_with_collision_suffixes() {
        let dir = tempdir().expect("tempdir");
        let root = dir.path();

        fs::write(root.join("a.rs"), "fn a() {}").expect("write a.rs");
        fs::create_dir_all(root.join("src/nested")).expect("create src/nested");
        fs::create_dir_all(root.join("src/.git")).expect("create inner .git");
        fs::write(root.join("src/nested/b.rs"), "fn b() {}").expect("write b.rs");
        fs::write(root.join("src/.git/ignored"), "skip").expect("write inner .git");
        fs::create_dir_all(root.join("dest")).expect("create dest");

        // Copy into same folder appends ` copy` and ` copy 2`.
        let c1 = copy_workspace_entry(root, Path::new("a.rs"), Path::new("")).expect("copy 1");
        let c2 = copy_workspace_entry(root, Path::new("a.rs"), Path::new("")).expect("copy 2");
        assert_eq!(c1, PathBuf::from("a copy.rs"));
        assert_eq!(c2, PathBuf::from("a copy 2.rs"));
        assert_eq!(
            fs::read_to_string(root.join(&c1)).expect("read c1"),
            "fn a() {}"
        );

        // Copy into different folder preserves name first, then appends ` copy`.
        let d1 = copy_workspace_entry(root, Path::new("a.rs"), Path::new("dest")).expect("dest 1");
        let d2 = copy_workspace_entry(root, Path::new("a.rs"), Path::new("dest")).expect("dest 2");
        assert_eq!(d1, PathBuf::from("dest/a.rs"));
        assert_eq!(d2, PathBuf::from("dest/a copy.rs"));

        // Recursive directory copy skips `.git`.
        let dir_copy =
            copy_workspace_entry(root, Path::new("src"), Path::new("")).expect("copy dir");
        assert_eq!(dir_copy, PathBuf::from("src copy"));
        assert_eq!(
            fs::read_to_string(root.join("src copy/nested/b.rs")).expect("read copied b.rs"),
            "fn b() {}"
        );
        assert!(!root.join("src copy/.git").exists());

        // Reject copying a directory into itself or a descendant.
        let err = copy_workspace_entry(root, Path::new("src"), Path::new("src"))
            .expect_err("expected CannotMoveIntoSelf");
        assert!(matches!(err, CoreError::CannotMoveIntoSelf));
        let err = copy_workspace_entry(root, Path::new("src"), Path::new("src/nested"))
            .expect_err("expected CannotMoveIntoSelf");
        assert!(matches!(err, CoreError::CannotMoveIntoSelf));
    }

    #[cfg(unix)]
    #[test]
    fn copy_rejects_symlink_source_target_and_skips_nested_symlinks() {
        use std::os::unix::fs::symlink;

        let repo_dir = tempdir().expect("repo tempdir");
        let outside_dir = tempdir().expect("outside tempdir");
        let root = repo_dir.path();
        let outside_file = outside_dir.path().join("secret.txt");
        fs::write(&outside_file, "secret").expect("write secret");
        fs::create_dir_all(root.join("src")).expect("create src");
        fs::write(root.join("src/ok.txt"), "ok").expect("write ok");
        symlink(&outside_file, root.join("src/leak.txt")).expect("create nested symlink");
        symlink(outside_dir.path(), root.join("escape")).expect("create escape dir");

        let err = copy_workspace_entry(root, Path::new("src/leak.txt"), Path::new(""))
            .expect_err("expected PathEscapesRepo");
        assert!(matches!(err, CoreError::PathEscapesRepo));

        let err = copy_workspace_entry(root, Path::new("src/ok.txt"), Path::new("escape"))
            .expect_err("expected PathEscapesRepo");
        assert!(matches!(err, CoreError::PathEscapesRepo));

        let copied = copy_workspace_entry(root, Path::new("src"), Path::new("")).expect("copy src");
        assert!(root.join(&copied).join("ok.txt").is_file());
        assert!(!root.join(&copied).join("leak.txt").exists());
    }
}
