//! CLI availability status and shared executable path resolution for `gh` and `glab`.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Availability state of a Forge CLI binary (`gh` or `glab`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliAvailability {
    /// Installed and authenticated.
    Ready,
    /// Installed on disk, but not authenticated (or auth check failed).
    NotAuthenticated,
    /// Binary not found in `PATH` or standard installation directories.
    NotInstalled,
}

/// Combined availability of GitHub (`gh`) and GitLab (`glab`) CLIs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForgeCliStatus {
    pub gh: CliAvailability,
    pub glab: CliAvailability,
}

/// Standard fallback directories searched when a CLI binary is not on the inherited `PATH`
/// (for example when `Quark.app` is launched from macOS Finder or Dock).
pub const FALLBACK_CLI_DIRS: &[&str] = &["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"];

/// Resolves an executable binary across `PATH`, `fallback_dirs`, and `~/.local/bin` / `~/bin`.
#[must_use]
pub fn resolve_executable_in(
    unix_name: &str,
    path_env: Option<&OsStr>,
    home: Option<&Path>,
    fallback_dirs: &[&str],
) -> PathBuf {
    let win_name = format!("{unix_name}.exe");
    let binary_name = if cfg!(windows) {
        win_name.as_str()
    } else {
        unix_name
    };

    if let Some(paths) = path_env {
        for dir in std::env::split_paths(paths) {
            let candidate = dir.join(binary_name);
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    for dir in fallback_dirs {
        let candidate = Path::new(dir).join(binary_name);
        if candidate.is_file() {
            return candidate;
        }
    }

    if let Some(home_dir) = home {
        for rel in [".local/bin", "bin"] {
            let candidate = home_dir.join(rel).join(binary_name);
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    PathBuf::from(binary_name)
}

/// Returns `PATH` augmented with any existing `fallback_dirs` so child helpers can run reliably.
#[must_use]
pub fn augmented_path_env(path_env: Option<&OsStr>, fallback_dirs: &[&str]) -> Option<OsString> {
    let mut entries: Vec<PathBuf> = path_env
        .map(|p| std::env::split_paths(p).collect())
        .unwrap_or_default();
    for dir in fallback_dirs {
        let path = PathBuf::from(dir);
        if !entries.contains(&path) && path.is_dir() {
            entries.push(path);
        }
    }
    std::env::join_paths(entries).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_cli_from_fallback_dirs_when_path_is_minimal() {
        let base = std::env::temp_dir().join(format!("quark-cli-resolve-{}", std::process::id()));
        let empty_path_dir = base.join("empty_path");
        let brew_bin = base.join("homebrew_bin");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&empty_path_dir).unwrap();
        std::fs::create_dir_all(&brew_bin).unwrap();
        let fake_bin = brew_bin.join(if cfg!(windows) { "glab.exe" } else { "glab" });
        std::fs::write(&fake_bin, "#!/bin/sh\n").unwrap();

        let fallback = [brew_bin.to_str().unwrap()];
        let resolved =
            resolve_executable_in("glab", Some(empty_path_dir.as_os_str()), None, &fallback);
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(resolved, fake_bin);
    }
}
