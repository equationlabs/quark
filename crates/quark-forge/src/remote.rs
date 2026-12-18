//! Remote target parsers (GitHub PRs & GitLab MRs) and Git remote URL forge detection.

use crate::model::ForgeKind;

/// GitHub repository `owner/name` slug.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoSlug {
    pub owner: String,
    pub name: String,
}

/// Parsed remote GitHub target (`owner/repo` and optional PR number).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemotePrTarget {
    pub slug: RepoSlug,
    pub pr_number: Option<u64>,
}

/// GitLab repository slug supporting arbitrary nested subgroups and self-hosted domains.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitlabProjectSlug {
    pub host: String,
    pub project_path: String,
}

impl GitlabProjectSlug {
    /// Returns a concise display label (`project_path` on `gitlab.com`, `host/project_path` otherwise).
    #[must_use]
    pub fn display_name(&self) -> String {
        if self.host.eq_ignore_ascii_case("gitlab.com") {
            self.project_path.clone()
        } else {
            format!("{}/{}", self.host, self.project_path)
        }
    }

    /// Returns the `-R` repository argument expected by `glab` (`host/group/subgroup/project`).
    #[must_use]
    pub fn repo_flag(&self) -> String {
        format!("{}/{}", self.host, self.project_path)
    }
}

/// Parsed remote Forge target across GitHub and GitLab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteTarget {
    GitHub(RemotePrTarget),
    GitLab {
        slug: GitlabProjectSlug,
        mr_iid: Option<u64>,
    },
}

/// Parses a GitHub repository or Pull Request URL / shorthand (`https://github.com/owner/repo/pull/42`,
/// `https://github.com/owner/repo`, `owner/repo#42`, or `owner/repo`).
pub fn parse_github_target(input: &str) -> Result<RemotePrTarget, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("empty GitHub target".to_owned());
    }

    let is_url = trimmed.starts_with("https://")
        || trimmed.starts_with("http://")
        || trimmed.starts_with("github.com/");

    if is_url {
        let without_scheme = trimmed
            .strip_prefix("https://")
            .or_else(|| trimmed.strip_prefix("http://"))
            .unwrap_or(trimmed);
        let without_host = without_scheme
            .strip_prefix("github.com/")
            .ok_or_else(|| format!("unsupported host in `{trimmed}`"))?;
        let clean = without_host
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .trim_matches('/');
        let segments: Vec<&str> = clean.split('/').filter(|s| !s.is_empty()).collect();
        let (Some(raw_owner), Some(raw_name)) = (segments.first(), segments.get(1)) else {
            return Err(format!("expected owner/repo in `{trimmed}`"));
        };
        let owner = (*raw_owner).to_owned();
        let name = raw_name.trim_end_matches(".git").to_owned();
        if owner.is_empty() || name.is_empty() {
            return Err(format!("invalid owner/repo in `{trimmed}`"));
        }
        let pr_number = match (segments.get(2), segments.get(3)) {
            (Some(&"pull"), Some(raw_num)) => {
                let num = raw_num
                    .parse::<u64>()
                    .map_err(|_| format!("invalid PR number in `{trimmed}`"))?;
                Some(num)
            }
            _ => None,
        };
        return Ok(RemotePrTarget {
            slug: RepoSlug { owner, name },
            pr_number,
        });
    }

    let (slug_part, pr_part) = match trimmed.split_once('#') {
        Some((s, p)) => (s, Some(p)),
        None => (trimmed, None),
    };
    let (owner, name) = slug_part
        .split_once('/')
        .ok_or_else(|| format!("expected owner/repo in `{trimmed}`"))?;
    let owner = owner.trim();
    let name = name.trim().trim_end_matches(".git");
    if owner.is_empty() || name.is_empty() || name.contains('/') {
        return Err(format!("invalid owner/repo in `{trimmed}`"));
    }
    let pr_number = match pr_part {
        Some(p) => {
            let num = p
                .parse::<u64>()
                .map_err(|_| format!("invalid PR number in `{trimmed}`"))?;
            Some(num)
        }
        None => None,
    };

    Ok(RemotePrTarget {
        slug: RepoSlug {
            owner: owner.to_owned(),
            name: name.to_owned(),
        },
        pr_number,
    })
}

fn is_known_gitlab_host(host: &str, custom_gitlab_hosts: &[String]) -> bool {
    let lower = host.trim().to_ascii_lowercase();
    let bare = lower.split(':').next().unwrap_or(&lower);
    if bare == "gitlab.com" || bare.contains("gitlab") {
        return true;
    }
    custom_gitlab_hosts.iter().any(|configured| {
        let conf = configured.trim().to_ascii_lowercase();
        !conf.is_empty() && (conf == lower || conf == bare)
    })
}

/// Parses a GitLab repository or Merge Request URL / shorthand:
/// - `https://gitlab.com/group/subgroup/repo/-/merge_requests/42`
/// - `https://gitlab.com/group/subgroup/repo`
/// - `https://git.corp.com/group/repo/-/merge_requests/42`
/// - `group/subgroup/repo!42` or `git.corp.com/group/repo!42`
pub fn parse_gitlab_target(
    input: &str,
    custom_gitlab_hosts: &[String],
) -> Result<(GitlabProjectSlug, Option<u64>), String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("empty GitLab target".to_owned());
    }

    let has_scheme = trimmed.starts_with("https://") || trimmed.starts_with("http://");
    if has_scheme || trimmed.starts_with("gitlab.com/") {
        let without_scheme = trimmed
            .strip_prefix("https://")
            .or_else(|| trimmed.strip_prefix("http://"))
            .unwrap_or(trimmed);
        let clean = without_scheme
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .trim_matches('/');
        let Some((raw_host, raw_rest)) = clean.split_once('/') else {
            return Err(format!("expected host/group/project in `{trimmed}`"));
        };
        let host = raw_host.trim().to_ascii_lowercase();
        if host.is_empty() || host.contains("github.com") {
            return Err(format!("unsupported GitLab host in `{trimmed}`"));
        }

        let (project_raw, mr_iid) = if let Some((proj, after_marker)) = raw_rest.split_once("/-/") {
            let rest_segments: Vec<&str> =
                after_marker.split('/').filter(|s| !s.is_empty()).collect();
            let iid = match (rest_segments.first(), rest_segments.get(1)) {
                (Some(&"merge_requests"), Some(raw_num)) => {
                    let num = raw_num
                        .parse::<u64>()
                        .map_err(|_| format!("invalid MR IID in `{trimmed}`"))?;
                    Some(num)
                }
                _ => None,
            };
            (proj, iid)
        } else {
            if !is_known_gitlab_host(&host, custom_gitlab_hosts) {
                return Err(format!("host `{host}` is not recognized as GitLab"));
            }
            (raw_rest, None)
        };

        let project_path = validate_gitlab_project_path(project_raw, trimmed)?;
        return Ok((GitlabProjectSlug { host, project_path }, mr_iid));
    }

    let (path_part, iid_part) = trimmed
        .split_once('!')
        .ok_or_else(|| format!("expected group/project!iid or GitLab URL in `{trimmed}`"))?;
    let mr_iid = iid_part
        .trim()
        .parse::<u64>()
        .map_err(|_| format!("invalid MR IID in `{trimmed}`"))?;

    let clean_path = path_part.trim().trim_matches('/');
    let mut segments: Vec<&str> = clean_path.split('/').filter(|s| !s.is_empty()).collect();
    if segments.len() < 2 {
        return Err(format!("expected group/project in `{trimmed}`"));
    }

    let host = if segments[0].contains('.') && segments.len() >= 3 {
        segments.remove(0).to_ascii_lowercase()
    } else {
        "gitlab.com".to_owned()
    };

    let joined = segments.join("/");
    let project_path = validate_gitlab_project_path(&joined, trimmed)?;
    Ok((GitlabProjectSlug { host, project_path }, Some(mr_iid)))
}

fn validate_gitlab_project_path(raw: &str, full_input: &str) -> Result<String, String> {
    let cleaned = raw.trim().trim_matches('/').trim_end_matches(".git");
    let segments: Vec<&str> = cleaned.split('/').filter(|s| !s.is_empty()).collect();
    if segments.len() < 2 {
        return Err(format!("expected group/project path in `{full_input}`"));
    }
    Ok(segments.join("/"))
}

/// Parses either a GitHub PR/repo target or a GitLab MR/repo target.
pub fn parse_remote_target(
    input: &str,
    custom_gitlab_hosts: &[String],
) -> Result<RemoteTarget, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Enter a GitHub PR or GitLab MR URL / shorthand.".to_owned());
    }

    let looks_gitlab = trimmed.contains("/-/merge_requests/")
        || trimmed.contains("/-/")
        || trimmed.contains('!')
        || extract_host(trimmed)
            .is_some_and(|host| is_known_gitlab_host(host, custom_gitlab_hosts));

    if looks_gitlab {
        let (slug, mr_iid) = parse_gitlab_target(trimmed, custom_gitlab_hosts)?;
        return Ok(RemoteTarget::GitLab { slug, mr_iid });
    }

    let gh = parse_github_target(trimmed)?;
    Ok(RemoteTarget::GitHub(gh))
}

/// Detects the hosting forge from a Git remote URL (HTTPS, `ssh://`, or SCP-style `git@host:path`).
#[must_use]
pub fn detect_forge_from_remote_url(
    remote_url: &str,
    custom_gitlab_hosts: &[String],
) -> Option<ForgeKind> {
    let host = extract_host(remote_url)?;
    let lower = host.to_ascii_lowercase();
    let bare = lower.split(':').next().unwrap_or(&lower);
    if bare == "github.com" || bare.ends_with(".github.com") {
        return Some(ForgeKind::GitHub);
    }
    if is_known_gitlab_host(bare, custom_gitlab_hosts) {
        return Some(ForgeKind::GitLab);
    }
    None
}

fn extract_host(input: &str) -> Option<&str> {
    let trimmed = input.trim();
    if let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("ssh://"))
    {
        let authority = rest.split('/').next()?;
        let host = authority.rsplit('@').next()?;
        return (!host.is_empty()).then_some(host);
    }
    if let Some((_, after_at)) = trimmed.split_once('@')
        && let Some((host, _)) = after_at.split_once(':')
        && !host.is_empty()
    {
        return Some(host);
    }
    if trimmed.starts_with("github.com/") {
        return Some("github.com");
    }
    if trimmed.starts_with("gitlab.com/") {
        return Some("gitlab.com");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gitlab_urls_subgroups_self_hosted_and_shorthands() {
        let mr_url = parse_gitlab_target(
            "https://gitlab.com/acme/platform/backend/-/merge_requests/42/diffs#note_1",
            &[],
        )
        .unwrap();
        assert_eq!(mr_url.0.host, "gitlab.com");
        assert_eq!(mr_url.0.project_path, "acme/platform/backend");
        assert_eq!(mr_url.1, Some(42));
        assert_eq!(mr_url.0.display_name(), "acme/platform/backend");

        let self_hosted = parse_gitlab_target(
            "https://git.internal.example/team/service/-/merge_requests/9",
            &[],
        )
        .unwrap();
        assert_eq!(self_hosted.0.host, "git.internal.example");
        assert_eq!(self_hosted.0.project_path, "team/service");
        assert_eq!(self_hosted.1, Some(9));
        assert_eq!(
            self_hosted.0.display_name(),
            "git.internal.example/team/service"
        );

        let custom_hosts = vec!["git.internal.example".to_owned()];
        let self_hosted_repo = parse_gitlab_target(
            "https://git.internal.example/team/service.git",
            &custom_hosts,
        )
        .unwrap();
        assert_eq!(self_hosted_repo.0.host, "git.internal.example");
        assert_eq!(self_hosted_repo.0.project_path, "team/service");
        assert_eq!(self_hosted_repo.1, None);

        let shorthand = parse_gitlab_target("acme/platform/backend!17", &[]).unwrap();
        assert_eq!(shorthand.0.host, "gitlab.com");
        assert_eq!(shorthand.0.project_path, "acme/platform/backend");
        assert_eq!(shorthand.1, Some(17));

        let host_shorthand = parse_gitlab_target("gitlab.corp.io/team/app!5", &[]).unwrap();
        assert_eq!(host_shorthand.0.host, "gitlab.corp.io");
        assert_eq!(host_shorthand.0.project_path, "team/app");
        assert_eq!(host_shorthand.1, Some(5));
    }

    #[test]
    fn parses_remote_target_across_github_and_gitlab() {
        let gh = parse_remote_target("https://github.com/equationlabs/quark/pull/10", &[]).unwrap();
        assert!(matches!(
            gh,
            RemoteTarget::GitHub(RemotePrTarget {
                pr_number: Some(10),
                ..
            })
        ));

        let gl =
            parse_remote_target("https://gitlab.com/org/sub/repo/-/merge_requests/3", &[]).unwrap();
        assert!(matches!(
            gl,
            RemoteTarget::GitLab {
                mr_iid: Some(3),
                ..
            }
        ));

        let gl_short = parse_remote_target("org/sub/repo!3", &[]).unwrap();
        assert!(matches!(
            gl_short,
            RemoteTarget::GitLab {
                mr_iid: Some(3),
                ..
            }
        ));
    }

    #[test]
    fn detects_forge_from_https_and_ssh_remote_urls() {
        let custom = vec!["git.company.internal".to_owned()];
        assert_eq!(
            detect_forge_from_remote_url("git@github.com:equationlabs/quark.git", &custom),
            Some(ForgeKind::GitHub)
        );
        assert_eq!(
            detect_forge_from_remote_url("https://github.com/equationlabs/quark.git", &custom),
            Some(ForgeKind::GitHub)
        );
        assert_eq!(
            detect_forge_from_remote_url("git@gitlab.com:acme/sub/repo.git", &custom),
            Some(ForgeKind::GitLab)
        );
        assert_eq!(
            detect_forge_from_remote_url("ssh://git@gitlab.corp.com:2222/team/app.git", &custom),
            Some(ForgeKind::GitLab)
        );
        assert_eq!(
            detect_forge_from_remote_url("https://git.company.internal/team/app.git", &custom),
            Some(ForgeKind::GitLab)
        );
        assert_eq!(
            detect_forge_from_remote_url("https://bitbucket.org/team/app.git", &custom),
            None
        );
    }
}
