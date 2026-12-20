//! Native Welcome / Launcher window for Quark (`Quark.app`).

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, TestSupportExt as _, Window, div, px,
};
use quark_core::{
    RecentWorkspaceEntry, RecentWorkspaceTarget, RecentWorkspacesStore, Settings, ThemeMode,
    format_display_path,
};
use quark_forge::{CliAvailability, ForgeCliStatus, ForgeKind, RemoteTarget, parse_remote_target};
use quark_github::probe_gh_availability;
use quark_gitlab::probe_glab_availability;

use crate::assets::forge_logo_path;

use crate::chrome::{self, ButtonTone, CONTROL_RADIUS};
use crate::theme::{QuarkPalette, color, hsla_color, rgba_color, sync_gpui_theme, with_alpha};
use crate::{
    CloseActiveTab, CloseWindow, LaunchConfig, open_repository_picker,
    open_workspace_window_on_display, refresh_app_menus,
};

/// Native Welcome Window displayed when opening `Quark.app` without a target repository.
pub struct WelcomeView {
    settings: Settings,
    palette: QuarkPalette,
    data_dir: Option<PathBuf>,
    recent: RecentWorkspacesStore,
    pr_url_input: Entity<InputState>,
    cli_status: Option<ForgeCliStatus>,
    error_message: Option<String>,
}

impl WelcomeView {
    /// Initializes the Welcome Window, optionally focusing the GitHub PR URL input.
    pub fn new(focus_pr_input: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = crate::current_settings(cx);
        let palette = QuarkPalette::from_settings(&settings);
        sync_gpui_theme(&settings, Some(window), cx);

        let settings_entity = crate::app_settings_entity(cx);
        cx.observe_in(&settings_entity, window, |view, entity, window, cx| {
            let prev_locale = view.settings.locale;
            let next = entity.read(cx).clone();
            view.settings = next;
            if view.settings.locale != prev_locale {
                let ph = crate::i18n::strings(view.settings.locale)
                    .welcome
                    .remote_url_placeholder;
                view.pr_url_input.update(cx, |input, cx| {
                    input.set_placeholder(ph, window, cx);
                });
            }
            view.palette = QuarkPalette::from_settings(&view.settings);
            sync_gpui_theme(&view.settings, Some(window), cx);
            cx.notify();
        })
        .detach();

        let data_dir = crate::resolve_data_dir(cx);
        let recent = data_dir
            .as_deref()
            .map(RecentWorkspacesStore::load_or_default)
            .unwrap_or_default();

        let initial_ph = crate::i18n::strings(settings.locale)
            .welcome
            .remote_url_placeholder;
        let pr_url_input = cx.new(|cx| InputState::new(window, cx).placeholder(initial_ph));

        cx.subscribe_in(
            &pr_url_input,
            window,
            |view, _state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    if view.error_message.is_some() {
                        view.error_message = None;
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    view.submit_remote_target(window, cx);
                }
                _ => {}
            },
        )
        .detach();

        if focus_pr_input {
            pr_url_input.update(cx, |state, cx| state.focus(window, cx));
        }

        cx.observe_window_bounds(window, |_, window, cx| {
            crate::save_window_geometry(quark_core::WindowKind::Welcome, window, cx);
        })
        .detach();

        let gh_runner = crate::resolve_gh_runner(cx);
        let glab_runner = crate::resolve_glab_runner(cx);
        cx.spawn_in(window, async move |this, cx| {
            let status = cx
                .background_executor()
                .spawn(async move {
                    ForgeCliStatus {
                        gh: probe_gh_availability(&gh_runner),
                        glab: probe_glab_availability(&glab_runner),
                    }
                })
                .await;

            let _ = this.update_in(cx, |view, _, cx| {
                view.cli_status = Some(status);
                cx.notify();
            });
        })
        .detach();

        Self {
            settings,
            palette,
            data_dir,
            recent,
            pr_url_input,
            cli_status: None,
            error_message: None,
        }
    }

    fn persist_recent(&self) {
        if let Some(dir) = &self.data_dir {
            let _ = self.recent.save(dir);
        }
    }

    fn submit_remote_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.pr_url_input.read(cx).value().trim().to_owned();
        if raw.is_empty() {
            let msg = crate::i18n::strings(self.settings.locale)
                .welcome
                .empty_target_error;
            self.error_message = Some(String::from(msg));
            cx.notify();
            return;
        }

        match parse_remote_target(&raw, &self.settings.gitlab_hosts) {
            Ok(target) => {
                self.error_message = None;
                let config = match target {
                    RemoteTarget::GitHub(gh) => {
                        let slug = quark_github::RepoSlug {
                            owner: gh.slug.owner,
                            name: gh.slug.name,
                        };
                        LaunchConfig::remote_github(slug, gh.pr_number)
                    }
                    RemoteTarget::GitLab { slug, mr_iid } => {
                        LaunchConfig::remote_gitlab(slug, mr_iid)
                    }
                };
                let display_id = window.display(cx).map(|d| d.id());
                open_workspace_window_on_display(config, display_id, cx);
                window.remove_window();
            }
            Err(err) => {
                let prefix = crate::i18n::strings(self.settings.locale)
                    .welcome
                    .invalid_target_prefix;
                self.error_message = Some(format!("{prefix}: {err}"));
                cx.notify();
            }
        }
    }

    fn open_recent_entry(
        &mut self,
        target: RecentWorkspaceTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            RecentWorkspaceTarget::Local { path } => {
                if !path.is_dir() {
                    self.error_message = Some(format!(
                        "Repository folder no longer exists: {}",
                        format_display_path(&path)
                    ));
                    cx.notify();
                    return;
                }
                self.error_message = None;
                let display_id = window.display(cx).map(|d| d.id());
                open_workspace_window_on_display(LaunchConfig::local(path), display_id, cx);
                window.remove_window();
            }
            RecentWorkspaceTarget::RemoteGithub {
                owner,
                repo,
                pr_number,
            } => {
                self.error_message = None;
                let slug = quark_github::RepoSlug { owner, name: repo };
                let display_id = window.display(cx).map(|d| d.id());
                open_workspace_window_on_display(
                    LaunchConfig::remote_github(slug, pr_number),
                    display_id,
                    cx,
                );
                window.remove_window();
            }
            RecentWorkspaceTarget::RemoteGitlab {
                host,
                project_path,
                mr_iid,
            } => {
                self.error_message = None;
                let slug = quark_forge::GitlabProjectSlug { host, project_path };
                let display_id = window.display(cx).map(|d| d.id());
                open_workspace_window_on_display(
                    LaunchConfig::remote_gitlab(slug, mr_iid),
                    display_id,
                    cx,
                );
                window.remove_window();
            }
        }
    }

    fn remove_recent_entry(&mut self, target: RecentWorkspaceTarget, cx: &mut Context<Self>) {
        if self.recent.remove(&target) {
            self.persist_recent();
            refresh_app_menus(cx);
            cx.notify();
        }
    }

    fn clear_recent_entries(&mut self, cx: &mut Context<Self>) {
        if self.recent.entries.is_empty() {
            return;
        }
        self.recent.entries.clear();
        self.persist_recent();
        refresh_app_menus(cx);
        cx.notify();
    }

    fn render_recent_row(
        &self,
        idx: usize,
        entry: &RecentWorkspaceEntry,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette;
        let (kind_label, subtitle, forge_kind) = match &entry.target {
            RecentWorkspaceTarget::Local { path } => (
                crate::i18n::strings(self.settings.locale)
                    .welcome
                    .local_badge,
                format_display_path(path),
                None,
            ),
            RecentWorkspaceTarget::RemoteGithub {
                owner,
                repo,
                pr_number,
            } => {
                let url_hint = match pr_number {
                    Some(num) => format!("github.com/{owner}/{repo}/pull/{num}"),
                    None => format!("github.com/{owner}/{repo}"),
                };
                ("GitHub", url_hint, Some(ForgeKind::GitHub))
            }
            RecentWorkspaceTarget::RemoteGitlab {
                host,
                project_path,
                mr_iid,
            } => {
                let url_hint = match mr_iid {
                    Some(iid) => format!("{host}/{project_path}/-/merge_requests/{iid}"),
                    None => format!("{host}/{project_path}"),
                };
                ("GitLab", url_hint, Some(ForgeKind::GitLab))
            }
        };

        let is_remote = forge_kind.is_some();
        let (badge_fg, badge_bg, badge_border) = if is_remote {
            (p.accent_brand, p.accent_tint, p.accent_border)
        } else {
            (
                p.text_secondary,
                with_alpha(p.bg_elevated, 0xFF),
                with_alpha(p.border_subtle, 0xFF),
            )
        };

        let target_for_open = entry.target.clone();
        let target_for_remove = entry.target.clone();

        div()
            .id(("welcome-recent-row", idx))
            .test_support()
            .aria_label(SharedString::from(entry.label.clone()))
            .w_full()
            .px_3()
            .py_2()
            .rounded(px(CONTROL_RADIUS))
            .border_1()
            .border_color(color(p.border_subtle))
            .bg(color(p.bg_canvas))
            .hover(move |s| s.bg(color(p.bg_hover)).border_color(color(p.border_strong)))
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, _ev, window, cx| {
                    view.open_recent_entry(target_for_open.clone(), window, cx);
                }),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(color(p.text_primary))
                                    .truncate()
                                    .child(entry.label.clone()),
                            )
                            .child(
                                chrome::pill_badge(badge_fg, badge_bg, badge_border)
                                    .when_some(forge_kind, |badge, forge| {
                                        badge.child(
                                            gpui_kit::img(forge_logo_path(
                                                forge,
                                                self.settings.theme,
                                            ))
                                            .size(px(11.))
                                            .flex_shrink_0(),
                                        )
                                    })
                                    .child(kind_label),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .truncate()
                            .child(subtitle),
                    ),
            )
            .child(
                div()
                    .id(("welcome-recent-remove", idx))
                    .test_support()
                    .w(px(24.))
                    .h(px(24.))
                    .rounded(px(4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .hover(move |s| s.bg(color(p.bg_active)).text_color(color(p.text_primary)))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |view, _ev, _window, cx| {
                            cx.stop_propagation();
                            view.remove_recent_entry(target_for_remove.clone(), cx);
                        }),
                    )
                    .child(Icon::new(IconName::Close).size_3()),
            )
    }

    fn render_cli_status_strip(&self) -> impl IntoElement {
        let p = self.palette;
        let t_welcome = &crate::i18n::strings(self.settings.locale).welcome;

        let render_cli_item =
            |id: &'static str, forge: ForgeKind, avail: Option<CliAvailability>| {
                let aria_status = match avail {
                    None => t_welcome.checking,
                    Some(CliAvailability::Ready) => t_welcome.ready,
                    Some(CliAvailability::NotAuthenticated) => t_welcome.not_auth,
                    Some(CliAvailability::NotInstalled) => t_welcome.missing,
                };
                let aria = format!("{}: {aria_status}", forge.cli_name());

                let status_badge = match avail {
                    Some(avail) => {
                        let (icon_name, badge_color) = match avail {
                            CliAvailability::Ready => (IconName::Check, p.status_success),
                            CliAvailability::NotAuthenticated => {
                                (IconName::TriangleAlert, p.status_warning)
                            }
                            CliAvailability::NotInstalled => (IconName::Close, p.status_danger),
                        };
                        div()
                            .w(px(16.))
                            .h(px(16.))
                            .rounded_full()
                            .bg(rgba_color(with_alpha(badge_color, 0x22)))
                            .border_1()
                            .border_color(rgba_color(with_alpha(badge_color, 0x66)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(icon_name)
                                    .size(px(10.))
                                    .text_color(color(badge_color)),
                            )
                            .into_any_element()
                    }
                    None => div()
                        .w(px(16.))
                        .h(px(16.))
                        .rounded_full()
                        .bg(color(p.bg_elevated))
                        .border_1()
                        .border_color(color(p.border_subtle))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Spinner::new()
                                .with_size(Size::Size(px(10.)))
                                .color(color(p.text_muted).into()),
                        )
                        .into_any_element(),
                };

                div()
                    .id(id)
                    .test_support()
                    .aria_label(SharedString::from(aria))
                    .px_2()
                    .py_1()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(color(p.bg_canvas))
                    .border_1()
                    .border_color(color(p.border_subtle))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        gpui_kit::img(forge_logo_path(forge, self.settings.theme))
                            .size(px(18.))
                            .flex_shrink_0(),
                    )
                    .child(status_badge)
            };

        let missing_hint = self.cli_status.and_then(|status| match (status.gh, status.glab) {
            (CliAvailability::Ready, CliAvailability::Ready) => None,
            (CliAvailability::NotInstalled, CliAvailability::NotInstalled) => Some(
                "Install `gh` (GitHub) or `glab` (GitLab) to enable Pull/Merge Request review. Local Git review works without them.",
            ),
            (CliAvailability::NotAuthenticated, _) | (_, CliAvailability::NotAuthenticated) => {
                Some(
                    "Authenticate with `gh auth login` or `glab auth login` to enable Pull/Merge Request actions.",
                )
            }
            (CliAvailability::NotInstalled, _) => Some(
                "GitHub CLI (`gh`) is not installed; GitHub PR review will be unavailable. Local Git review still works.",
            ),
            (_, CliAvailability::NotInstalled) => Some(
                "GitLab CLI (`glab`) is not installed; GitLab MR review will be unavailable. Local Git review still works.",
            ),
        });

        chrome::island(p, p.bg_surface)
            .px_3p5()
            .py_2()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(color(p.text_secondary))
                            .child(
                                crate::i18n::strings(self.settings.locale)
                                    .welcome
                                    .cli_tools_title,
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(render_cli_item(
                                "welcome-cli-gh",
                                ForgeKind::GitHub,
                                self.cli_status.map(|s| s.gh),
                            ))
                            .child(render_cli_item(
                                "welcome-cli-glab",
                                ForgeKind::GitLab,
                                self.cli_status.map(|s| s.glab),
                            )),
                    ),
            )
            .when_some(missing_hint, |el, hint| {
                el.child(
                    div()
                        .id("welcome-cli-hint")
                        .test_support()
                        .text_xs()
                        .text_color(color(p.text_muted))
                        .child(hint),
                )
            })
    }
}

impl Render for WelcomeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let t = &crate::i18n::strings(self.settings.locale).welcome;
        let logo_path = match self.settings.theme {
            ThemeMode::QuarkDark => "brand/quark_logo.svg",
            ThemeMode::QuarkLight => "brand/quark_logo_light.svg",
        };
        let version_badge = SharedString::from(format!("v{}", env!("CARGO_PKG_VERSION")));
        let mut recent_rows = Vec::with_capacity(self.recent.entries.len());
        for (idx, entry) in self.recent.entries.iter().enumerate() {
            recent_rows.push(self.render_recent_row(idx, entry, cx));
        }

        div()
            .size_full()
            .bg(color(p.bg_shell))
            .text_color(color(p.text_primary))
            .flex()
            .flex_col()
            .p_5()
            .gap_4()
            .on_action(cx.listener(|_, _: &CloseActiveTab, window, _| {
                window.remove_window();
            }))
            .on_action(cx.listener(|_, _: &CloseWindow, window, _| {
                window.remove_window();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(gpui_kit::img(logo_path).size(px(38.)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_lg()
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .child("Quark"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(color(p.text_secondary))
                                            .child(t.tagline),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                chrome::pill_badge(
                                    p.text_secondary,
                                    with_alpha(p.bg_surface, 0xFF),
                                    with_alpha(p.border_subtle, 0xFF),
                                )
                                .child(version_badge),
                            )
                            .child(
                                chrome::icon_button("welcome-settings", p, false)
                                    .aria_label(
                                        crate::i18n::strings(self.settings.locale)
                                            .settings
                                            .window_title,
                                    )
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        crate::open_settings_window(cx);
                                    }))
                                    .child(Icon::new(IconName::Settings).size(px(15.))),
                            ),
                    ),
            )
            .child(self.render_cli_status_strip())
            .child(
                chrome::island(p, p.bg_surface)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                chrome::button("welcome-open-local-repo", p, ButtonTone::Primary)
                                    .px_3p5()
                                    .py_2()
                                    .text_sm()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|_view, _ev, window, cx| {
                                            open_repository_picker(
                                                Some(window.window_handle()),
                                                cx,
                                            );
                                        }),
                                    )
                                    .child(Icon::new(IconName::FolderOpen).size_4())
                                    .child(t.open_local_repo),
                            )
                            .child(
                                chrome::pill_badge(
                                    p.text_secondary,
                                    with_alpha(p.bg_elevated, 0xFF),
                                    with_alpha(p.border_subtle, 0xFF),
                                )
                                .child("Cmd+O"),
                            ),
                    )
                    .child(div().h(px(1.)).w_full().bg(color(p.border_subtle)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div().flex_1().child(
                                    Input::new(&self.pr_url_input)
                                        .id("welcome-pr-url-input")
                                        .aria_label("GitHub PR or GitLab MR URL"),
                                ),
                            )
                            .child(
                                chrome::button("welcome-open-pr-url", p, ButtonTone::Secondary)
                                    .px_3()
                                    .py_1p5()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|view, _ev, window, cx| {
                                            view.submit_remote_target(window, cx);
                                        }),
                                    )
                                    .child(t.open_btn),
                            ),
                    )
                    .when_some(self.error_message.as_ref(), |this, err| {
                        this.child(
                            div()
                                .id("welcome-error")
                                .test_support()
                                .aria_label(SharedString::from(err.clone()))
                                .px_2p5()
                                .py_1p5()
                                .rounded(px(CONTROL_RADIUS))
                                .bg(rgba_color(with_alpha(p.status_danger, 0x1A)))
                                .border_1()
                                .border_color(hsla_color(p.status_danger))
                                .text_xs()
                                .text_color(hsla_color(p.status_danger))
                                .child(err.clone()),
                        )
                    }),
            )
            .child(
                chrome::island(p, p.bg_surface)
                    .flex_1()
                    .min_h_0()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(color(p.text_secondary))
                                    .child(t.recent_repositories),
                            )
                            .when(!self.recent.entries.is_empty(), |this| {
                                this.child(
                                    chrome::button("welcome-clear-recent", p, ButtonTone::Ghost)
                                        .py(px(1.))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|view, _ev, _window, cx| {
                                                view.clear_recent_entries(cx);
                                            }),
                                        )
                                        .child(t.clear),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id("welcome-recent-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .when(self.recent.entries.is_empty(), |this| {
                                this.child(
                                    div()
                                        .p_4()
                                        .rounded(px(CONTROL_RADIUS))
                                        .bg(color(p.bg_canvas))
                                        .border_1()
                                        .border_color(color(p.border_subtle))
                                        .text_xs()
                                        .text_color(color(p.text_muted))
                                        .child(t.no_recent_repos),
                                )
                            })
                            .children(recent_rows),
                    ),
            )
    }
}
