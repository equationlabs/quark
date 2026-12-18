//! Optional macOS command-line launcher (`quark [path]` -> `Quark.app`).

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use thiserror::Error;

/// Marker comment embedded in generated launcher scripts so updates never clobber foreign binaries.
pub const LAUNCHER_MARKER: &str = "# Quark Command-Line Launcher";

/// File name of the installed command-line launcher.
pub const LAUNCHER_BINARY_NAME: &str = "quark";

/// Errors returned when generating or installing the command-line launcher.
#[derive(Debug, Error)]
pub enum LauncherError {
    /// The supplied `.app` bundle path is invalid or unsafe to embed in a shell script.
    #[error("invalid application bundle path: {0}")]
    InvalidAppBundle(String),

    /// A non-Quark file or symlink already exists at the destination path.
    #[error("refusing to overwrite existing non-Quark file at {}", .0.display())]
    ForeignBinaryExists(PathBuf),

    /// No candidate installation directory was provided or writable.
    #[error("no writable installation directory found for the command-line launcher")]
    NoWritableDirectory,

    /// Filesystem I/O failure during installation.
    #[error("failed to access {}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// Result of a successful command-line launcher installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherInstallOutcome {
    /// Final installed launcher path (e.g., `/usr/local/bin/quark` or `~/.local/bin/quark`).
    pub installed_path: PathBuf,
    /// The `Quark.app` bundle path targeted by the launcher.
    pub app_bundle: PathBuf,
    /// Whether an existing Quark launcher was updated in place.
    pub was_updated: bool,
}

/// Resolves the enclosing `*.app` bundle path from an executable at `<App>.app/Contents/MacOS/<bin>`.
#[must_use]
pub fn resolve_app_bundle_from_exe(current_exe: &Path) -> Option<PathBuf> {
    let macos_dir = current_exe.parent()?;
    if macos_dir.file_name() != Some(OsStr::new("MacOS")) {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name() != Some(OsStr::new("Contents")) {
        return None;
    }
    let app_bundle = contents_dir.parent()?;
    if app_bundle.extension() != Some(OsStr::new("app")) {
        return None;
    }
    Some(app_bundle.to_path_buf())
}

/// Returns default candidate directories for installing the `quark` launcher in priority order.
#[must_use]
pub fn default_launcher_target_dirs(home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("/usr/local/bin")];
    if let Some(home_dir) = home {
        dirs.push(home_dir.join(".local").join("bin"));
    }
    dirs
}

/// Generates a POSIX `/bin/sh` wrapper script that opens `app_bundle` via macOS `open -na`.
///
/// Relative path arguments (such as `quark .`) are resolved against the caller's working
/// directory before handing off to `Quark.app`.
pub fn launcher_script_for_app(app_bundle: &Path) -> Result<String, LauncherError> {
    let raw = app_bundle
        .to_str()
        .ok_or_else(|| LauncherError::InvalidAppBundle("path is not valid UTF-8".into()))?;
    if raw.is_empty() || !app_bundle.is_absolute() {
        return Err(LauncherError::InvalidAppBundle(
            "bundle path must be non-empty and absolute".into(),
        ));
    }
    if raw.contains('\0') || raw.contains('\n') || raw.contains('\r') {
        return Err(LauncherError::InvalidAppBundle(
            "bundle path contains control characters".into(),
        ));
    }

    let escaped = posix_single_quote(raw);
    Ok(format!(
        "#!/bin/sh\n\
{LAUNCHER_MARKER}\n\
set -eu\n\
APP_BUNDLE={escaped}\n\
if [ $# -eq 0 ]; then\n\
  exec open -na \"$APP_BUNDLE\"\n\
fi\n\
TARGET=\"$1\"\n\
case \"$TARGET\" in\n\
  /*) ABS_TARGET=\"$TARGET\" ;;\n\
  *)\n\
    if [ -d \"$TARGET\" ]; then\n\
      ABS_TARGET=\"$(cd \"$TARGET\" && pwd -P)\"\n\
    else\n\
      DIR_PART=\"$(dirname \"$TARGET\")\"\n\
      BASE_PART=\"$(basename \"$TARGET\")\"\n\
      if [ -d \"$DIR_PART\" ]; then\n\
        ABS_TARGET=\"$(cd \"$DIR_PART\" && pwd -P)/$BASE_PART\"\n\
      else\n\
        ABS_TARGET=\"$PWD/$TARGET\"\n\
      fi\n\
    fi\n\
    ;;\n\
esac\n\
exec open -na \"$APP_BUNDLE\" --args \"$ABS_TARGET\"\n"
    ))
}

/// Installs or updates the `quark` launcher script inside `target_dir`.
///
/// Refuses to overwrite an existing file or symlink that does not carry [`LAUNCHER_MARKER`].
pub fn install_cli_launcher(
    app_bundle: &Path,
    target_dir: &Path,
) -> Result<LauncherInstallOutcome, LauncherError> {
    let script = launcher_script_for_app(app_bundle)?;

    fs::create_dir_all(target_dir).map_err(|source| LauncherError::Io {
        path: target_dir.to_path_buf(),
        source,
    })?;

    let dest = target_dir.join(LAUNCHER_BINARY_NAME);
    let was_updated = match fs::symlink_metadata(&dest) {
        Ok(meta) => {
            if !meta.file_type().is_file() {
                return Err(LauncherError::ForeignBinaryExists(dest));
            }
            let existing = fs::read_to_string(&dest).map_err(|source| LauncherError::Io {
                path: dest.clone(),
                source,
            })?;
            if !existing.contains(LAUNCHER_MARKER) {
                return Err(LauncherError::ForeignBinaryExists(dest));
            }
            true
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(source) => {
            return Err(LauncherError::Io { path: dest, source });
        }
    };

    let tmp_path = target_dir.join(format!(".quark-launcher-{}.tmp", std::process::id()));
    fs::write(&tmp_path, script.as_bytes()).map_err(|source| LauncherError::Io {
        path: tmp_path.clone(),
        source,
    })?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(source) = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o755)) {
            let _ = fs::remove_file(&tmp_path);
            return Err(LauncherError::Io {
                path: tmp_path,
                source,
            });
        }
    }

    if let Err(source) = fs::rename(&tmp_path, &dest) {
        let _ = fs::remove_file(&tmp_path);
        return Err(LauncherError::Io { path: dest, source });
    }

    Ok(LauncherInstallOutcome {
        installed_path: dest,
        app_bundle: app_bundle.to_path_buf(),
        was_updated,
    })
}

/// Attempts installation across `candidate_dirs` in priority order, falling back on permission errors.
pub fn install_cli_launcher_in_candidates(
    app_bundle: &Path,
    candidate_dirs: &[PathBuf],
) -> Result<LauncherInstallOutcome, LauncherError> {
    let mut last_permission_err: Option<LauncherError> = None;

    for dir in candidate_dirs {
        match install_cli_launcher(app_bundle, dir) {
            Ok(outcome) => return Ok(outcome),
            Err(LauncherError::Io { path, source })
                if matches!(
                    source.kind(),
                    std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
                ) =>
            {
                last_permission_err = Some(LauncherError::Io { path, source });
            }
            Err(err) => return Err(err),
        }
    }

    Err(last_permission_err.unwrap_or(LauncherError::NoWritableDirectory))
}

fn posix_single_quote(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('\'');
    for ch in value.chars() {
        if ch == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(ch);
        }
    }
    quoted.push('\'');
    quoted
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use tempfile::TempDir;

    use super::{
        LAUNCHER_MARKER, LauncherError, default_launcher_target_dirs, install_cli_launcher,
        install_cli_launcher_in_candidates, launcher_script_for_app, resolve_app_bundle_from_exe,
    };

    #[test]
    fn resolves_app_bundle_from_macos_bundle_executable() {
        let exe = Path::new("/Applications/Quark.app/Contents/MacOS/quark");
        assert_eq!(
            resolve_app_bundle_from_exe(exe),
            Some(PathBuf::from("/Applications/Quark.app"))
        );

        let dev_bin = Path::new("/Users/dev/quark/target/release/quark");
        assert_eq!(resolve_app_bundle_from_exe(dev_bin), None);
    }

    #[test]
    fn generates_posix_safe_launcher_script_with_quoting() {
        let app = Path::new("/Applications/Quark's App/Quark.app");
        let script = launcher_script_for_app(app).expect("valid app bundle");
        assert!(script.starts_with("#!/bin/sh\n"));
        assert!(script.contains(LAUNCHER_MARKER));
        assert!(script.contains("APP_BUNDLE='/Applications/Quark'\\''s App/Quark.app'"));
        assert!(script.contains("exec open -na \"$APP_BUNDLE\" --args \"$ABS_TARGET\""));
    }

    #[test]
    fn rejects_invalid_or_control_char_bundle_paths() {
        assert!(matches!(
            launcher_script_for_app(Path::new("relative/Quark.app")),
            Err(LauncherError::InvalidAppBundle(_))
        ));
        assert!(matches!(
            launcher_script_for_app(Path::new("/Applications/Quark.app\nrm -rf /")),
            Err(LauncherError::InvalidAppBundle(_))
        ));
    }

    #[test]
    fn installs_updates_and_protects_foreign_binaries() {
        let tmp = TempDir::new().expect("tempdir");
        let bin_dir = tmp.path().join("bin");
        let app = Path::new("/Applications/Quark.app");

        let first = install_cli_launcher(app, &bin_dir).expect("fresh install");
        assert!(!first.was_updated);
        assert_eq!(first.installed_path, bin_dir.join("quark"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&first.installed_path)
                .expect("metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o755);
        }

        let second = install_cli_launcher(app, &bin_dir).expect("idempotent update");
        assert!(second.was_updated);

        // Foreign binary must never be overwritten.
        fs::write(&first.installed_path, "#!/bin/sh\necho unrelated\n").expect("write foreign");
        let err = install_cli_launcher(app, &bin_dir).expect_err("must refuse foreign binary");
        assert!(matches!(err, LauncherError::ForeignBinaryExists(_)));
    }

    #[test]
    fn candidates_stop_on_foreign_binary_and_include_default_dirs() {
        let tmp = TempDir::new().expect("tempdir");
        let first_dir = tmp.path().join("first");
        let second_dir = tmp.path().join("second");
        fs::create_dir_all(&first_dir).expect("mkdir");
        fs::write(first_dir.join("quark"), "foreign").expect("write");

        let err = install_cli_launcher_in_candidates(
            Path::new("/Applications/Quark.app"),
            &[first_dir, second_dir.clone()],
        )
        .expect_err("must not shadow foreign binary");
        assert!(matches!(err, LauncherError::ForeignBinaryExists(_)));
        assert!(!second_dir.join("quark").exists());

        let defaults = default_launcher_target_dirs(Some(Path::new("/Users/tester")));
        assert_eq!(
            defaults,
            vec![
                PathBuf::from("/usr/local/bin"),
                PathBuf::from("/Users/tester/.local/bin"),
            ]
        );
    }
}
