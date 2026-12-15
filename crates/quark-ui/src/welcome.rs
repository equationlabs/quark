//! Native Welcome / Launcher window for Quark (`Quark.app`).

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use quark_core::{
    RecentWorkspaceEntry, RecentWorkspaceTarget, RecentWorkspacesStore, Settings, ThemeMode,
    default_data_dir, format_display_path,
};
use quark_github::parse_github_target;

use crate::theme::{QuarkPalette, color, hsla_color, sync_gpui_theme};
use crate::{
    CloseActiveTab, CloseWindow, LaunchConfig, open_repository_picker, open_workspace_window,
    refresh_app_menus,
};

/// Native Welcome Window displayed when opening `Quark.app` without a target repository.
pub struct WelcomeView {
    settings: Settings,
    palette: QuarkPalette,
    data_dir: Option<PathBuf>,
    recent: RecentWorkspacesStore,
    pr_url_input: Entity<InputState>,
    error_message: Option<String>,
}

impl WelcomeView {
    /// Initializes the Welcome Window, optionally focusing the GitHub PR URL input.
    pub fn new(focus_pr_input: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings_path = Settings::default_path()
            .unwrap_or_else(|| PathBuf::from("Library/Application Support/Quark/settings.json"));
        let settings = Settings::load_from_path(&settings_path).unwrap_or_default();
        let palette = QuarkPalette::from_settings(&settings);
        sync_gpui_theme(&settings, Some(window), cx);

        let data_dir = default_data_dir();
        let recent = data_dir
            .as_deref()
            .map(RecentWorkspacesStore::load_or_default)
            .unwrap_or_default();

        let pr_url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://github.com/owner/repo/pull/42 or owner/repo#42")
        });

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
                    view.submit_github_pr(window, cx);
                }
                _ => {}
            },
        )
        .detach();

        if focus_pr_input {
            pr_url_input.update(cx, |state, cx| state.focus(window, cx));
        }

        Self {
            settings,
            palette,
            data_dir,
            recent,
            pr_url_input,
            error_message: None,
        }
    }

    fn persist_recent(&self) {
        if let Some(dir) = &self.data_dir {
            let _ = self.recent.save(dir);
        }
    }

    fn submit_github_pr(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.pr_url_input.read(cx).value().trim().to_owned();
        if raw.is_empty() {
            self.error_message = Some(String::from(
                "Enter a GitHub Pull Request URL or owner/repo[#number].",
            ));
            cx.notify();
            return;
        }

        match parse_github_target(&raw) {
            Ok(target) => {
                self.error_message = None;
                let config = LaunchConfig::remote_github(target.slug, target.pr_number);
                open_workspace_window(config, cx);
                window.remove_window();
            }
            Err(err) => {
                self.error_message = Some(format!("Invalid GitHub target: {err}"));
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
                open_workspace_window(LaunchConfig::local(path), cx);
                window.remove_window();
            }
            RecentWorkspaceTarget::RemoteGithub {
                owner,
                repo,
                pr_number,
            } => {
                self.error_message = None;
                let slug = quark_github::RepoSlug { owner, name: repo };
                open_workspace_window(LaunchConfig::remote_github(slug, pr_number), cx);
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
        let (kind_label, subtitle) = match &entry.target {
            RecentWorkspaceTarget::Local { path } => ("Local", format_display_path(path)),
            RecentWorkspaceTarget::RemoteGithub {
                owner,
                repo,
                pr_number,
            } => {
                let url_hint = match pr_number {
                    Some(num) => format!("github.com/{owner}/{repo}/pull/{num}"),
                    None => format!("github.com/{owner}/{repo}"),
                };
                ("GitHub", url_hint)
            }
        };

        let target_for_open = entry.target.clone();
        let target_for_remove = entry.target.clone();

        div()
            .id(("welcome-recent-row", idx))
            .w_full()
            .px_3()
            .py_2()
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_subtle))
            .bg(color(p.bg_surface))
            .hover(|s| s.border_color(color(p.accent_brand)))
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
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded(px(4.))
                                    .border_1()
                                    .border_color(color(p.border_subtle))
                                    .text_xs()
                                    .text_color(color(p.text_muted))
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
                    .px_1p5()
                    .py_1()
                    .rounded(px(4.))
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .hover(|s| s.bg(color(p.bg_elevated)).text_color(color(p.text_primary)))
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
}

impl Render for WelcomeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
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
            .bg(color(p.bg_canvas))
            .text_color(color(p.text_primary))
            .flex()
            .flex_col()
            .p_6()
            .gap_5()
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
                                            .text_color(color(p.text_muted))
                                            .child("The native code review surface for AI coding CLIs."),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded(px(4.))
                            .bg(color(p.bg_surface))
                            .border_1()
                            .border_color(color(p.border_subtle))
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .child(version_badge),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .rounded(px(8.))
                    .bg(color(p.bg_surface))
                    .border_1()
                    .border_color(color(p.border_subtle))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .id("welcome-open-local-repo")
                                    .px_3()
                                    .py_2()
                                    .rounded(px(6.))
                                    .bg(color(p.accent_brand))
                                    .text_color(color(p.bg_canvas))
                                    .text_sm()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|_view, _ev, window, cx| {
                                            open_repository_picker(Some(window.window_handle()), cx);
                                        }),
                                    )
                                    .child(Icon::new(IconName::FolderOpen).size_4())
                                    .child("Open Local Repository..."),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(color(p.text_muted))
                                    .child("Cmd+O"),
                            ),
                    )
                    .child(
                        div()
                            .h(px(1.))
                            .w_full()
                            .bg(color(p.border_subtle)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().child(Input::new(&self.pr_url_input)))
                            .child(
                                div()
                                    .id("welcome-open-pr-url")
                                    .px_3()
                                    .py_1p5()
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(color(p.border_subtle))
                                    .bg(color(p.bg_elevated))
                                    .hover(|s| s.border_color(color(p.accent_brand)))
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|view, _ev, window, cx| {
                                            view.submit_github_pr(window, cx);
                                        }),
                                    )
                                    .child("Open PR"),
                            ),
                    )
                    .when_some(self.error_message.as_ref(), |this, err| {
                        this.child(
                            div()
                                .px_2p5()
                                .py_1p5()
                                .rounded(px(4.))
                                .border_1()
                                .border_color(hsla_color(p.diff_del_fg))
                                .text_xs()
                                .text_color(hsla_color(p.diff_del_fg))
                                .child(err.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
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
                                    .text_color(color(p.text_muted))
                                    .child("RECENT"),
                            )
                            .when(!self.recent.entries.is_empty(), |this| {
                                this.child(
                                    div()
                                        .id("welcome-clear-recent")
                                        .text_xs()
                                        .text_color(color(p.text_muted))
                                        .hover(|s| s.text_color(color(p.text_primary)))
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|view, _ev, _window, cx| {
                                                view.clear_recent_entries(cx);
                                            }),
                                        )
                                        .child("Clear"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id("welcome-recent-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .when(self.recent.entries.is_empty(), |this| {
                                this.child(
                                    div()
                                        .p_4()
                                        .rounded(px(6.))
                                        .border_1()
                                        .border_color(color(p.border_subtle))
                                        .text_xs()
                                        .text_color(color(p.text_muted))
                                        .child("No recent repositories or Pull Requests yet. Open a local folder or paste a GitHub PR URL above."),
                                )
                            })
                            .children(recent_rows),
                    ),
            )
    }
}
