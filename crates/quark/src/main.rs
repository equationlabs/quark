//! Quark CLI entrypoint (`quark .`, `quark diff`, `quark pr [number]`).

use std::path::PathBuf;

use clap::{Parser, Subcommand};
use quark_ui::{LaunchConfig, SidebarView};

#[derive(Debug, Parser)]
#[command(
    name = "quark",
    version,
    about = "The native code review surface for AI coding CLIs."
)]
struct Cli {
    /// Repository or directory path to open (defaults to current directory).
    #[arg(value_name = "PATH")]
    path: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Open directly in the Changes view.
    Diff {
        /// Repository or directory path (defaults to current directory).
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,
    },
    /// Open directly in the Pull Requests view.
    Pr {
        /// Optional Pull Request number, GitHub URL, or `owner/repo[#number]`.
        target: Option<String>,
        /// Repository or directory path (defaults to current directory).
        #[arg(long, value_name = "PATH")]
        path: Option<PathBuf>,
    },
}

fn resolve_launch_config(cli: Cli) -> anyhow::Result<LaunchConfig> {
    let cwd = std::env::current_dir()?;
    let (raw_path, initial_view, pr_number, remote_repo) = match cli.command {
        None => (cli.path.unwrap_or(cwd), SidebarView::Files, None, None),
        Some(Command::Diff { path }) => (path.unwrap_or(cwd), SidebarView::Changes, None, None),
        Some(Command::Pr { target, path }) => match target {
            None => (path.unwrap_or(cwd), SidebarView::PullRequests, None, None),
            Some(raw) => {
                if let Ok(num) = raw.parse::<u64>() {
                    (
                        path.unwrap_or(cwd),
                        SidebarView::PullRequests,
                        Some(num),
                        None,
                    )
                } else {
                    let parsed = quark_github::parse_github_target(&raw)?;
                    (
                        path.unwrap_or(cwd),
                        SidebarView::PullRequests,
                        parsed.pr_number,
                        Some(parsed.slug),
                    )
                }
            }
        },
    };

    Ok(LaunchConfig {
        repo_root: raw_path,
        initial_view,
        pr_number,
        remote_repo,
    })
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let config = resolve_launch_config(cli)?;
    quark_ui::run(config);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use clap::Parser;
    use quark_ui::SidebarView;

    use super::{Cli, resolve_launch_config};

    #[test]
    fn parses_default_and_subcommands() {
        let default_cli = Cli::parse_from(["quark", "."]);
        let cfg = resolve_launch_config(default_cli).expect("resolve default");
        assert_eq!(cfg.repo_root, PathBuf::from("."));
        assert_eq!(cfg.initial_view, SidebarView::Files);
        assert_eq!(cfg.pr_number, None);

        let diff_cli = Cli::parse_from(["quark", "diff"]);
        let diff_cfg = resolve_launch_config(diff_cli).expect("resolve diff");
        assert_eq!(diff_cfg.initial_view, SidebarView::Changes);

        let pr_cli = Cli::parse_from(["quark", "pr", "42"]);
        let pr_cfg = resolve_launch_config(pr_cli).expect("resolve pr");
        assert_eq!(pr_cfg.initial_view, SidebarView::PullRequests);
        assert_eq!(pr_cfg.pr_number, Some(42));
        assert_eq!(pr_cfg.remote_repo, None);

        let remote_repo_cli = Cli::parse_from(["quark", "pr", "https://github.com/php/web-php"]);
        let remote_repo_cfg = resolve_launch_config(remote_repo_cli).expect("resolve remote repo");
        assert_eq!(remote_repo_cfg.initial_view, SidebarView::PullRequests);
        assert_eq!(remote_repo_cfg.pr_number, None);
        assert_eq!(
            remote_repo_cfg
                .remote_repo
                .as_ref()
                .map(|s| s.owner.as_str()),
            Some("php")
        );

        let remote_pr_cli = Cli::parse_from([
            "quark",
            "pr",
            "https://github.com/php/web-php/pull/99/files",
        ]);
        let remote_pr_cfg = resolve_launch_config(remote_pr_cli).expect("resolve remote pr");
        assert_eq!(remote_pr_cfg.pr_number, Some(99));
        assert_eq!(
            remote_pr_cfg.remote_repo.as_ref().map(|s| s.name.as_str()),
            Some("web-php")
        );
    }
}
