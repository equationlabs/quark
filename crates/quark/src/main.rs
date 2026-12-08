//! Quark IDE CLI entrypoint (`quark .`, `quark diff`, `quark pr [number]`).

use std::path::PathBuf;

use clap::{Parser, Subcommand};
use quark_ui::{LaunchConfig, SidebarView};

#[derive(Debug, Parser)]
#[command(
    name = "quark",
    version,
    about = "Lightweight native IDE & review companion for AI coding CLIs."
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
        /// Optional Pull Request number.
        number: Option<u64>,
        /// Repository or directory path (defaults to current directory).
        #[arg(long, value_name = "PATH")]
        path: Option<PathBuf>,
    },
}

fn resolve_launch_config(cli: Cli) -> anyhow::Result<LaunchConfig> {
    let cwd = std::env::current_dir()?;
    let (raw_path, initial_view, pr_number) = match cli.command {
        None => (cli.path.unwrap_or(cwd), SidebarView::Files, None),
        Some(Command::Diff { path }) => (path.unwrap_or(cwd), SidebarView::Changes, None),
        Some(Command::Pr { number, path }) => {
            (path.unwrap_or(cwd), SidebarView::PullRequests, number)
        }
    };

    Ok(LaunchConfig {
        repo_root: raw_path,
        initial_view,
        pr_number,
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
    }
}
