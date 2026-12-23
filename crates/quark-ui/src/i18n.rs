//! Compile-time-exhaustive internationalization (i18n) catalog for Quark UI.

mod de;
mod en;
mod es;
mod fr;
mod it;

use quark_core::Locale;

pub(crate) struct MenuStrings {
    pub app_settings: &'static str,
    pub install_cli_launcher: &'static str,
    pub quit_quark: &'static str,
    pub file_menu: &'static str,
    pub new_file: &'static str,
    pub new_folder: &'static str,
    pub rename_entry: &'static str,
    pub delete_entry: &'static str,
    pub copy_relative_path: &'static str,
    pub reveal_in_finder: &'static str,
    pub welcome_window: &'static str,
    pub open_repository: &'static str,
    pub open_remote: &'static str,
    pub open_recent: &'static str,
    pub clear_recent: &'static str,
    pub quick_open: &'static str,
    pub save: &'static str,
    pub close_tab: &'static str,
    pub close_window: &'static str,
    pub edit_menu: &'static str,
    pub undo: &'static str,
    pub redo: &'static str,
    pub cut: &'static str,
    pub copy: &'static str,
    pub paste: &'static str,
    pub find_in_file: &'static str,
    pub find_in_project: &'static str,
    pub selection_menu: &'static str,
    pub select_all: &'static str,
    pub view_menu: &'static str,
    pub toggle_sidebar: &'static str,
    pub toggle_terminal: &'static str,
    pub move_tab_left: &'static str,
    pub move_tab_right: &'static str,
    pub zoom_in: &'static str,
    pub zoom_out: &'static str,
    pub zoom_reset: &'static str,
}

pub(crate) struct WelcomeStrings {
    pub tagline: &'static str,
    pub open_local_repo: &'static str,
    pub open_btn: &'static str,
    pub remote_url_placeholder: &'static str,
    pub empty_target_error: &'static str,
    pub invalid_target_prefix: &'static str,
    pub recent_repositories: &'static str,
    pub clear: &'static str,
    pub no_recent_repos: &'static str,
    pub local_badge: &'static str,
    pub checking: &'static str,
    pub ready: &'static str,
    pub missing: &'static str,
    pub not_auth: &'static str,
    pub cli_tools_title: &'static str,
}

pub(crate) struct SettingsStrings {
    pub window_title: &'static str,
    pub header: &'static str,
    pub cat_appearance: &'static str,
    pub cat_appearance_sub: &'static str,
    pub cat_typography: &'static str,
    pub cat_typography_sub: &'static str,
    pub cat_editor: &'static str,
    pub cat_editor_sub: &'static str,
    pub reset_defaults: &'static str,
    pub defaults_restored: &'static str,
    pub group_theme_brand: &'static str,
    pub language_title: &'static str,
    pub language_desc: &'static str,
    pub color_theme_title: &'static str,
    pub color_theme_desc: &'static str,
    pub theme_dark: &'static str,
    pub theme_light: &'static str,
    pub accent_title: &'static str,
    pub accent_desc: &'static str,
    pub custom_hex_title: &'static str,
    pub custom_hex_desc: &'static str,
    pub apply: &'static str,
    pub invalid_hex_error: &'static str,
    pub group_layout: &'static str,
    pub sidebar_pos_title: &'static str,
    pub sidebar_pos_desc: &'static str,
    pub left: &'static str,
    pub right: &'static str,
    pub group_code_typography: &'static str,
    pub font_family_title: &'static str,
    pub font_family_desc: &'static str,
    pub font_size_title: &'static str,
    pub font_size_desc: &'static str,
    pub font_ligatures_title: &'static str,
    pub font_ligatures_desc: &'static str,
    pub line_height_title: &'static str,
    pub line_height_desc: &'static str,
    pub group_markdown_preview: &'static str,
    pub md_full_width_title: &'static str,
    pub md_full_width_desc: &'static str,
    pub md_max_width_title: &'static str,
    pub md_max_width_desc: &'static str,
    pub group_indent_wrap: &'static str,
    pub tab_size_title: &'static str,
    pub tab_size_desc: &'static str,
    pub indent_mode_title: &'static str,
    pub indent_mode_desc: &'static str,
    pub spaces: &'static str,
    pub tabs: &'static str,
    pub word_wrap_title: &'static str,
    pub word_wrap_desc: &'static str,
    pub group_display_overlays: &'static str,
    pub relative_lines_title: &'static str,
    pub relative_lines_desc: &'static str,
    pub indent_guides_title: &'static str,
    pub indent_guides_desc: &'static str,
    pub inline_comments_title: &'static str,
    pub inline_comments_desc: &'static str,
}

pub(crate) struct ShellStrings {
    pub files: &'static str,
    pub changes: &'static str,
    pub modified: &'static str,
    pub copy_for_agent: &'static str,
    pub hint_quick_open: &'static str,
    pub hint_search: &'static str,
    pub hint_sidebar: &'static str,
    pub hint_terminal: &'static str,
    pub hint_settings: &'static str,
    pub lsp_outside_repo: &'static str,
    pub lsp_no_diagnostics: &'static str,
    pub md_link_outside_repo: &'static str,
    pub md_link_not_found: &'static str,
    pub md_link_unsupported_scheme: &'static str,
    pub md_anchor_not_found: &'static str,
}

pub(crate) struct ChangesStrings {
    pub commit_placeholder: &'static str,
    pub comment_placeholder: &'static str,
}

pub(crate) struct PrStrings {
    pub refresh: &'static str,
    pub reply: &'static str,
    pub resolve: &'static str,
    pub unresolve: &'static str,
    pub copy_for_agent: &'static str,
    pub reply_placeholder: &'static str,
    pub review_placeholder: &'static str,
}

pub(crate) struct OverlayStrings {
    pub fuzzy_placeholder: &'static str,
    pub search_placeholder: &'static str,
    pub switcher_placeholder: &'static str,
}

pub(crate) struct TerminalStrings {
    pub title: &'static str,
    pub restart: &'static str,
}

pub(crate) struct FileOpsStrings {
    pub new_file: &'static str,
    pub new_folder: &'static str,
    pub create_file_title: &'static str,
    pub create_folder_title: &'static str,
    pub file_name_placeholder: &'static str,
    pub folder_name_placeholder: &'static str,
    pub target_location_label: &'static str,
    pub repo_root_label: &'static str,
    pub create_btn: &'static str,
    pub cancel_btn: &'static str,
    pub remote_disabled: &'static str,
    pub err_invalid_path: &'static str,
    pub err_already_exists: &'static str,
    pub err_escapes_repo: &'static str,
    pub err_cannot_move_into_self: &'static str,
    pub status_created_file: &'static str,
    pub status_created_folder: &'static str,
    pub status_moved: &'static str,
    pub drop_to_root_hint: &'static str,
    pub delete_entry: &'static str,
    pub delete_file_title: &'static str,
    pub delete_folder_title: &'static str,
    pub delete_file_warning: &'static str,
    pub delete_folder_warning: &'static str,
    pub delete_btn: &'static str,
    pub status_deleted: &'static str,
    pub no_entry_selected_to_delete: &'static str,
    pub rename_entry: &'static str,
    pub rename_file_title: &'static str,
    pub rename_folder_title: &'static str,
    pub rename_btn: &'static str,
    pub status_renamed: &'static str,
    pub no_entry_selected_to_rename: &'static str,
    pub cut_entry: &'static str,
    pub copy_entry: &'static str,
    pub paste_entry: &'static str,
    pub copy_relative_path: &'static str,
    pub reveal_in_finder: &'static str,
    pub status_copied_to_clipboard: &'static str,
    pub status_cut_to_clipboard: &'static str,
    pub status_pasted_copy: &'static str,
    pub status_copied_path: &'static str,
    pub status_revealed_in_finder: &'static str,
    pub err_reveal_failed: &'static str,
}

pub(crate) struct Strings {
    pub menu: MenuStrings,
    pub welcome: WelcomeStrings,
    pub settings: SettingsStrings,
    pub shell: ShellStrings,
    pub changes: ChangesStrings,
    pub pr: PrStrings,
    pub overlays: OverlayStrings,
    pub terminal: TerminalStrings,
    pub file_ops: FileOpsStrings,
}

/// Returns the static translation catalog for `locale`.
#[must_use]
pub(crate) const fn strings(locale: Locale) -> &'static Strings {
    match locale {
        Locale::En => &en::STRINGS,
        Locale::Es => &es::STRINGS,
        Locale::It => &it::STRINGS,
        Locale::De => &de::STRINGS,
        Locale::Fr => &fr::STRINGS,
    }
}

/// Formats `"Copy for Agent (N)"` in `locale`.
#[must_use]
pub(crate) fn copy_for_agent_count(locale: Locale, count: usize) -> String {
    format!("{} ({count})", strings(locale).shell.copy_for_agent)
}

/// Formats `"{viewed}/{total} reviewed"` in `locale`.
#[must_use]
pub(crate) fn reviewed_progress(locale: Locale, viewed: usize, total: usize) -> String {
    match locale {
        Locale::En => format!("{viewed}/{total} reviewed"),
        Locale::Es => format!("{viewed}/{total} revisados"),
        Locale::It => format!("{viewed}/{total} revisionati"),
        Locale::De => format!("{viewed}/{total} geprüft"),
        Locale::Fr => format!("{viewed}/{total} relus"),
    }
}

#[cfg(test)]
mod tests {
    use quark_core::Locale;

    use super::{copy_for_agent_count, reviewed_progress, strings};

    #[test]
    fn all_locales_have_non_empty_core_strings_and_formatters() {
        for locale in Locale::ALL {
            let s = strings(locale);
            assert!(!s.menu.app_settings.is_empty());
            assert!(!s.menu.new_file.is_empty());
            assert!(!s.menu.new_folder.is_empty());
            assert!(!s.menu.rename_entry.is_empty());
            assert!(!s.menu.delete_entry.is_empty());
            assert!(!s.menu.copy_relative_path.is_empty());
            assert!(!s.menu.reveal_in_finder.is_empty());
            assert!(!s.menu.move_tab_left.is_empty());
            assert!(!s.menu.move_tab_right.is_empty());
            assert!(!s.welcome.tagline.is_empty());
            assert!(!s.settings.window_title.is_empty());
            assert!(!s.settings.cat_appearance.is_empty());
            assert!(!s.settings.cat_typography.is_empty());
            assert!(!s.settings.cat_editor.is_empty());
            assert!(!s.shell.files.is_empty());
            assert!(!s.shell.md_link_outside_repo.is_empty());
            assert!(!s.shell.md_link_not_found.is_empty());
            assert!(!s.shell.md_link_unsupported_scheme.is_empty());
            assert!(!s.shell.md_anchor_not_found.is_empty());
            assert!(!s.changes.commit_placeholder.is_empty());
            assert!(!s.pr.refresh.is_empty());
            assert!(!s.overlays.fuzzy_placeholder.is_empty());
            assert!(!s.terminal.title.is_empty());
            assert!(!s.file_ops.new_file.is_empty());
            assert!(!s.file_ops.new_folder.is_empty());
            assert!(!s.file_ops.create_file_title.is_empty());
            assert!(!s.file_ops.create_folder_title.is_empty());
            assert!(!s.file_ops.file_name_placeholder.is_empty());
            assert!(!s.file_ops.folder_name_placeholder.is_empty());
            assert!(!s.file_ops.target_location_label.is_empty());
            assert!(!s.file_ops.repo_root_label.is_empty());
            assert!(!s.file_ops.create_btn.is_empty());
            assert!(!s.file_ops.cancel_btn.is_empty());
            assert!(!s.file_ops.remote_disabled.is_empty());
            assert!(!s.file_ops.err_invalid_path.is_empty());
            assert!(!s.file_ops.err_already_exists.is_empty());
            assert!(!s.file_ops.err_escapes_repo.is_empty());
            assert!(!s.file_ops.err_cannot_move_into_self.is_empty());
            assert!(!s.file_ops.status_created_file.is_empty());
            assert!(!s.file_ops.status_created_folder.is_empty());
            assert!(!s.file_ops.status_moved.is_empty());
            assert!(!s.file_ops.drop_to_root_hint.is_empty());
            assert!(!s.file_ops.delete_entry.is_empty());
            assert!(!s.file_ops.delete_file_title.is_empty());
            assert!(!s.file_ops.delete_folder_title.is_empty());
            assert!(!s.file_ops.delete_file_warning.is_empty());
            assert!(!s.file_ops.delete_folder_warning.is_empty());
            assert!(!s.file_ops.delete_btn.is_empty());
            assert!(!s.file_ops.status_deleted.is_empty());
            assert!(!s.file_ops.no_entry_selected_to_delete.is_empty());
            assert!(!s.file_ops.rename_entry.is_empty());
            assert!(!s.file_ops.rename_file_title.is_empty());
            assert!(!s.file_ops.rename_folder_title.is_empty());
            assert!(!s.file_ops.rename_btn.is_empty());
            assert!(!s.file_ops.status_renamed.is_empty());
            assert!(!s.file_ops.no_entry_selected_to_rename.is_empty());
            assert!(!s.file_ops.cut_entry.is_empty());
            assert!(!s.file_ops.copy_entry.is_empty());
            assert!(!s.file_ops.paste_entry.is_empty());
            assert!(!s.file_ops.copy_relative_path.is_empty());
            assert!(!s.file_ops.reveal_in_finder.is_empty());
            assert!(!s.file_ops.status_copied_to_clipboard.is_empty());
            assert!(!s.file_ops.status_cut_to_clipboard.is_empty());
            assert!(!s.file_ops.status_pasted_copy.is_empty());
            assert!(!s.file_ops.status_copied_path.is_empty());
            assert!(!s.file_ops.status_revealed_in_finder.is_empty());
            assert!(!s.file_ops.err_reveal_failed.is_empty());
            assert!(copy_for_agent_count(locale, 3).contains("(3)"));
            assert!(reviewed_progress(locale, 2, 5).contains("2/5"));
        }
    }
}
