//! Quark desktop application entrypoint (`Quark.app` and optional `quark [path]` launcher).

use std::ffi::OsStr;
use std::path::PathBuf;

use quark_ui::{LaunchConfig, LaunchTarget};

/// Resolves the startup target from process arguments, ignoring `argv[0]` and macOS `-psn_*` flags.
fn resolve_launch_target<I, S>(args: I) -> LaunchTarget
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    for arg in args.into_iter().skip(1) {
        let os_str = arg.as_ref();
        if os_str.is_empty() {
            continue;
        }
        if let Some(text) = os_str.to_str()
            && text.starts_with("-psn_")
        {
            continue;
        }
        return LaunchTarget::Workspace(LaunchConfig::local(PathBuf::from(os_str)));
    }
    LaunchTarget::Welcome
}

fn main() {
    let target = resolve_launch_target(std::env::args_os());
    quark_ui::run(target);
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use quark_ui::{LaunchConfig, LaunchTarget};

    use super::resolve_launch_target;

    #[test]
    fn resolves_welcome_for_empty_or_macos_psn_args() {
        assert_eq!(resolve_launch_target(["quark"]), LaunchTarget::Welcome);
        assert_eq!(
            resolve_launch_target(["quark", "-psn_0_123456"]),
            LaunchTarget::Welcome
        );
        assert_eq!(resolve_launch_target(["quark", ""]), LaunchTarget::Welcome);
    }

    #[test]
    fn resolves_workspace_for_optional_path_arg() {
        assert_eq!(
            resolve_launch_target(["quark", "."]),
            LaunchTarget::Workspace(LaunchConfig::local(PathBuf::from(".")))
        );
        assert_eq!(
            resolve_launch_target(["quark", "-psn_0_999", "/tmp/demo-repo"]),
            LaunchTarget::Workspace(LaunchConfig::local(PathBuf::from("/tmp/demo-repo")))
        );
    }
}
