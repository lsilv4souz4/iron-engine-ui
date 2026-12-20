//! # Fixed widget texts per locale
//!
//! Each widget that draws or announces a text the application does not provide
//! (internal button labels, accessible names, state messages) looks it up
//! in [`UiStrings`], chosen by the theme locale
//! ([`ThemeManager::locale_tag`](crate::core::theme::ThemeManager::locale_tag))
//! or by the [`CssContext`](crate::css::values::CssContext::strings). pt-BR is the
//! default and reproduces the texts the widgets already used.
//!
//! Texts with parameters use `{0}`, `{1}`... placeholders filled by
//! [`fill`].
//!
//! ```
//! use iron_engine_core::locale::{fill, Locale, UiStrings};
//!
//! let pt = UiStrings::of(Locale::PtBr);
//! assert_eq!(pt.dialog, "Diálogo");
//! let en = UiStrings::of(Locale::EnUs);
//! assert_eq!(en.dialog, "Dialog");
//! assert_eq!(fill("{0} de {1}", &["1", "3"]), "1 de 3");
//! ```

mod de_de;
mod en_us;
mod es_es;
mod fr_fr;
mod ja_jp;
mod pt_br;

use super::Locale;

// The tables are `static`: as `const`, every crate that asks for a text got a
// copy of all of them (1.4 MB in a program).

/// `table` with ISO 8601 dates (see [`UiStrings::of_export`]).
const fn exported(table: &UiStrings) -> UiStrings {
    UiStrings {
        chart_date_time: "{2}-{1}-{0} {3}:{4}",
        chart_date_day: "{2}-{1}-{0}",
        chart_date_month: "{2}-{1}",
        ..*table
    }
}

static PT_BR_EXPORT: UiStrings = exported(&PT_BR);
static EN_US_EXPORT: UiStrings = exported(&EN_US);
static ES_ES_EXPORT: UiStrings = exported(&ES_ES);
static DE_DE_EXPORT: UiStrings = exported(&DE_DE);
static FR_FR_EXPORT: UiStrings = exported(&FR_FR);
static JA_JP_EXPORT: UiStrings = exported(&JA_JP);
use de_de::DE_DE;
use en_us::EN_US;
use es_es::ES_ES;
use fr_fr::FR_FR;
use ja_jp::JA_JP;
use pt_br::PT_BR;

/// Fixed text table of a locale. The fields are public for reading;
/// each locale's table is static.
#[derive(Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct UiStrings {
    /// Default accessible name of a modal dialog.
    pub dialog: &'static str,
    /// Accessible name of a `FullscreenView` presenting its child over the whole window.
    pub fullscreen_view: &'static str,
    /// Highlight text of a window-wide file drop target ("drop here").
    pub file_drop_here: &'static str,
    /// Highlight text when the dragged files have no accepted extension.
    pub file_drop_rejected: &'static str,

    // DataGrid: states, labels and announcements
    /// Used in data_grid.rs:1529 (painting).
    pub grid_no_rows: &'static str,
    /// Used in data_grid.rs:1530 (accessibility).
    pub grid_select_all_page: &'static str,
    /// Used in data_grid.rs:3801 (accessibility).
    pub grid_select_row: &'static str,

    // DataGrid: column header menu
    /// Used in data_grid.rs:1271 (painting).
    pub grid_filter_menu_item: &'static str,
    /// Used in data_grid.rs:1273 (painting).
    pub grid_clear_filter_item: &'static str,
    /// Used in data_grid.rs:1277 (painting).
    pub grid_pin_left: &'static str,
    /// Used in data_grid.rs:1280 (painting).
    pub grid_pin_right: &'static str,
    /// Used in data_grid.rs:1283 (painting).
    pub grid_unpin: &'static str,
    /// Used in data_grid.rs:1286 (painting).
    pub grid_ungroup: &'static str,
    /// Used in data_grid.rs:1288 (painting).
    pub grid_group_column: &'static str,
    /// Used in data_grid.rs:1290 (painting).
    pub grid_hide_column: &'static str,
    /// Used in data_grid.rs:1291 (painting).
    pub grid_show_all_columns: &'static str,
    /// Used in data_grid.rs:1292 (painting).
    pub grid_export_csv_item: &'static str,
    /// Column menu item that exports the grid as XLSX.
    pub grid_export_xlsx_item: &'static str,
    /// Title of the XLSX save dialog.
    pub grid_export_xlsx_dialog_title: &'static str,
    /// Name of the XLSX file filter (and of a nameless sheet).
    pub grid_xlsx_filter_name: &'static str,
    /// Used in data_grid/cards.rs (bar: table view).
    pub grid_view_table: &'static str,
    /// Used in data_grid/cards.rs (bar: card view).
    pub grid_view_cards: &'static str,
    /// Used in data_grid/cards.rs (card sort menu).
    pub grid_sort_menu: &'static str,

    // DataGrid: CSV export
    /// Used in data_grid.rs:5032 (painting).
    pub grid_export_dialog_title: &'static str,
    /// Used in data_grid.rs:5034 (painting).
    pub grid_csv_filter_name: &'static str,

    // DataGrid: status messages
    /// Used in data_grid.rs:2800 (state announcement).
    pub grid_export_failed: &'static str,
    /// A menu export wrote its file (announced politely); `{0}` is the
    /// file name.
    pub grid_export_saved_template: &'static str,
    /// Used in data_grid.rs:2819 (state announcement).
    pub grid_all_columns_visible: &'static str,
    /// Used in data_grid.rs:2904 (state announcement).
    pub grid_column_visibility_template: &'static str,
    /// Used in data_grid.rs:2902 (state announcement).
    pub grid_verb_hidden: &'static str,
    /// Used in data_grid.rs:2902 (state announcement).
    pub grid_verb_visible: &'static str,
    /// Used in data_grid.rs:2952 (state announcement).
    pub grid_column_moved_template: &'static str,
    /// Used in data_grid.rs:2875 (state announcement).
    pub grid_pinned_left_template: &'static str,
    /// Used in data_grid.rs:2876 (state announcement).
    pub grid_pinned_right_template: &'static str,
    /// Used in data_grid.rs:2877 (state announcement).
    pub grid_unpinned_template: &'static str,
    /// Used in data_grid.rs:3321 (state announcement).
    pub grid_column_width_template: &'static str,
    /// Used in data_grid.rs:3577 (state announcement).
    pub grid_cells_selected_template: &'static str,
    /// Used in data_grid.rs:4170 (state announcement).
    pub grid_edit_cancelled: &'static str,
    /// Used in data_grid.rs:4246 (state announcement).
    pub grid_undo_template: &'static str,
    /// Used in data_grid.rs:4262 (state announcement).
    pub grid_redo_template: &'static str,
    /// Used in data_grid.rs:4387 (state announcement).
    pub grid_copied_template: &'static str,
    /// Used in data_grid.rs:4505 (state announcement).
    pub grid_pasted_template: &'static str,
    /// Used in data_grid.rs:4507 (state announcement).
    pub grid_paste_rejected_template: &'static str,
    /// Used in data_grid.rs:4577 (state announcement).
    pub grid_filled_template: &'static str,
    /// Used in data_grid.rs:4067 (state announcement).
    pub grid_editing_template: &'static str,
    /// Used in data_grid.rs:4141 (state announcement).
    pub grid_error_in_column_template: &'static str,
    /// Used in data_grid.rs:4157 (state announcement).
    pub grid_value_changed_template: &'static str,
    /// Used in data_grid.rs:4288 (state announcement).
    pub grid_cell_announce_template: &'static str,
    /// Used in data_grid.rs:4720 (state announcement).
    pub grid_group_count_template: &'static str,
    /// Used in data_grid.rs:4718 (state announcement).
    pub grid_no_grouping: &'static str,
    /// Used in data_grid.rs:4800 (state announcement).
    pub grid_group_expanded: &'static str,
    /// Used in data_grid.rs:4802 (state announcement).
    pub grid_group_collapsed: &'static str,
    /// Used in data_grid.rs:4932 (painting).
    pub grid_total_label: &'static str,
    /// Used in data_grid.rs:4963 (accessibility).
    pub grid_footer_summary_template: &'static str,
    /// Used in data_grid.rs:6111 (accessibility).
    pub grid_footer_label_template: &'static str,
    /// Used in data_grid.rs:6096 (accessibility).
    pub grid_filtered_description: &'static str,
    /// Used in data_grid.rs:5107,5241 (painting).
    pub grid_empty_cell_marker: &'static str,
    /// Used in data_grid.rs:5107 (accessibility).
    pub grid_cell_label_template: &'static str,
    /// Used in data_grid.rs:287 (state announcement).
    pub grid_row_missing: &'static str,
    /// Used in data_grid.rs:216 (state announcement).
    pub grid_read_only: &'static str,
    /// Used in data_grid.rs:283,3920 (state announcement).
    pub grid_unknown_column_template: &'static str,

    // DataGrid: sorting and column options
    /// Used in data_grid.rs:2456,tree_grid.rs:614 (accessibility).
    pub grid_sort_none: &'static str,
    /// Used in data_grid.rs:2451,tree_grid.rs:610 (accessibility).
    pub grid_sort_asc_template: &'static str,
    /// Used in data_grid.rs:2454,tree_grid.rs:611 (accessibility).
    pub grid_sort_desc_template: &'static str,
    /// Announced after a node is dragged or moved by keyboard
    /// (`{0}` node, `{1}` target).
    pub tree_node_moved_template: &'static str,
    /// Announced after a grid row is moved (`{0}` 1-based position).
    pub grid_row_moved_template: &'static str,
    /// Used in data_grid.rs:2084 (accessibility).
    pub grid_filter_label_template: &'static str,
    /// Used in data_grid.rs:2101 (accessibility).
    pub grid_column_options_template: &'static str,
    /// Used in data_grid.rs:2141,2142 (default field label).
    pub grid_filter_field_template: &'static str,

    // DataGrid: filter panel
    /// Used in data_grid.rs:5219 (painting).
    pub grid_filter_value: &'static str,
    /// Used in data_grid.rs:5226 (painting).
    pub grid_filter_from: &'static str,
    /// Used in data_grid.rs:5227 (painting).
    pub grid_filter_to: &'static str,
    /// Used in data_grid.rs:5209 (painting).
    pub grid_filter_compare_label: &'static str,
    /// Used in data_grid.rs:5209 (painting).
    pub contains: &'static str,
    /// Used in data_grid.rs:5209 (painting).
    pub equals: &'static str,
    /// Used in data_grid.rs:5272 (painting).
    pub grid_filter_apply: &'static str,
    /// Used in data_grid.rs:5268,search.rs:1690 (painting).
    pub clear: &'static str,

    // Value ranges (DataGrid and RangeSlider)
    /// Used in data_grid.rs:5222,data_grid_model.rs:768,range_slider.rs:123 (painting).
    pub min_label: &'static str,
    /// Used in data_grid.rs:5223,data_grid_model.rs:769,range_slider.rs:123 (painting).
    pub max_label: &'static str,

    // DataGrid: boolean values
    /// Used in data_grid.rs:799,data_grid_model.rs:590 (painting).
    pub grid_bool_yes: &'static str,
    /// Used in data_grid.rs:800,data_grid_model.rs:591 (painting).
    pub grid_bool_no: &'static str,

    // DataGrid: footer aggregates
    /// Used in data_grid_model.rs:765 (painting).
    pub aggregate_sum: &'static str,
    /// Used in data_grid_model.rs:766 (painting).
    pub aggregate_avg: &'static str,
    /// Used in data_grid_model.rs:767 (painting).
    pub aggregate_count: &'static str,

    // DataGrid: cell validation
    /// Used in data_grid_model.rs:548,number_field.rs:28 (state announcement).
    pub cell_invalid_number: &'static str,
    /// Used in data_grid_model.rs:552 (state announcement).
    pub cell_invalid_integer: &'static str,
    /// Used in data_grid_model.rs:565 (state announcement).
    pub cell_invalid_date: &'static str,
    /// Used in data_grid_model.rs:560 (state announcement).
    pub cell_value_outside_list: &'static str,
    /// Used in data_grid_model.rs:571 (state announcement).
    pub cell_bool_hint: &'static str,

    // Pager
    /// Used in paginator.rs:48 (painting).
    pub paginator_rows_per_page: &'static str,
    /// Used in paginator.rs:49,data_grid.rs:2623 (painting).
    pub of_word: &'static str,
    /// Used in paginator.rs:50,data_grid.rs:2619,3669 (painting).
    pub row_one: &'static str,
    /// Used in paginator.rs:51,data_grid.rs:2620,3670 (painting).
    pub row_other: &'static str,
    /// Used in paginator.rs:52 (accessibility).
    pub paginator_first_page: &'static str,
    /// Used in paginator.rs:53 (accessibility).
    pub paginator_previous_page: &'static str,
    /// Used in paginator.rs:54 (accessibility).
    pub paginator_next_page: &'static str,
    /// Used in paginator.rs:55 (accessibility).
    pub paginator_last_page: &'static str,
    /// Used in paginator.rs:56 (accessibility).
    pub paginator_navigation: &'static str,
    /// Used in paginator.rs:225 (painting).
    pub paginator_range_template: &'static str,
    /// Used in paginator.rs:222 (painting).
    pub paginator_zero_template: &'static str,

    // DataGrid: row count
    /// Used in data_grid.rs:2623 (painting).
    pub grid_count_filtered_template: &'static str,
    /// Used in data_grid.rs:3673 (painting).
    pub grid_row_count_template: &'static str,

    // Chips
    /// Used in chips_field.rs:981 (accessibility).
    pub chip_removable_template: &'static str,

    // Carousel
    /// Used in carousel.rs:724 (accessibility).
    pub carousel_label: &'static str,
    /// Used in carousel.rs:744 (accessibility).
    pub carousel_prev_item: &'static str,
    /// Used in carousel.rs:746 (accessibility).
    pub carousel_next_item: &'static str,

    // Avatar
    /// Used in avatar.rs:694 (accessibility).
    pub avatar_more_hidden_template: &'static str,

    // Badge
    /// Used in avatar.rs:518,badge.rs:162,navigation_support.rs:498 (painting).
    pub badge_new: &'static str,

    // Command palette
    /// Used in command_palette.rs:377 (state announcement).
    pub command_overlap_template: &'static str,
    /// Used in command_palette.rs:1210 (default field label).
    pub palette_placeholder: &'static str,
    /// Used in command_palette.rs:1482 (state announcement).
    pub palette_empty: &'static str,
    /// Used in command_palette.rs:1237 (accessibility).
    pub palette_title: &'static str,
    /// Used in command_palette.rs:1224 (accessibility).
    pub palette_label: &'static str,
    /// Used in command_palette.rs:1208 (default field label).
    pub command_field_label: &'static str,

    // Command palette: sections
    /// Used in command_palette.rs:55 (painting).
    pub default_section: &'static str,
    /// Used in command_palette.rs:57 (painting).
    pub recents_section: &'static str,

    // Autocomplete and search
    /// Used in autocomplete.rs:505 (accessibility).
    pub loading_suggestions: &'static str,
    /// Used in autocomplete.rs:785 (state announcement).
    pub autocomplete_no_results: &'static str,
    /// Used in search.rs:254 (accessibility).
    pub suggestions_list: &'static str,
    /// Used in search.rs:1676 (accessibility).
    pub back: &'static str,

    // Input fields
    /// Used in inputs.rs:499 (accessibility).
    pub clear_text: &'static str,
    /// Used in inputs.rs:500 (accessibility).
    pub hide_password: &'static str,
    /// Used in inputs.rs:501 (accessibility).
    pub show_password: &'static str,
    /// Used in inputs.rs:741 (state announcement).
    pub field_required: &'static str,
    /// Error shown under a field validated as an e-mail address.
    pub field_invalid_email: &'static str,
    /// Used in inputs.rs:2109 (default field label).
    pub select_placeholder: &'static str,
    /// Used in inputs.rs:2448 (accessibility).
    pub no_selection: &'static str,
    /// Summary of a multiple select whose labels do not fit ({0} = count).
    pub select_selected_template: &'static str,
    /// Placeholder of the filter field of a select.
    pub select_filter_placeholder: &'static str,

    // In-place editing
    /// Used in inplace.rs:103 (accessibility).
    pub edit_template: &'static str,
    /// Used in inplace.rs:110 (default field label).
    pub edit_text_field: &'static str,

    // Password field
    /// Used in password_field.rs:52 (accessibility).
    pub strength_empty: &'static str,
    /// Used in password_field.rs:53 (accessibility).
    pub strength_weak: &'static str,
    /// Used in password_field.rs:54 (accessibility).
    pub strength_medium: &'static str,
    /// Used in password_field.rs:55 (accessibility).
    pub strength_strong: &'static str,
    /// Used in password_field.rs:416 (accessibility).
    pub password_strength_label: &'static str,

    // OTP code
    /// Used in otp_field.rs:38 (default field label).
    pub otp_default_label: &'static str,
    /// Used in otp_field.rs:484 (accessibility).
    pub otp_digit_template: &'static str,

    // Number field
    /// Used in number_field.rs:269,number_field.rs:588 (accessibility).
    pub increase: &'static str,
    /// Used in number_field.rs:581 (accessibility).
    pub decrease: &'static str,

    // Image
    /// Used in image.rs:1233 (accessibility).
    pub image_enter_hint: &'static str,
    /// Used in image.rs:1236 (accessibility).
    pub image_unavailable_template: &'static str,
    /// A vector animation that could not be read; `{0}` is the reason.
    pub animation_unavailable_template: &'static str,
    /// Used in image.rs:1246 (accessibility).
    pub image_preview_template: &'static str,
    /// Used in image.rs:1247 (accessibility).
    pub image_preview_default: &'static str,
    /// Used in image.rs:1257 (accessibility).
    pub image_keys_help: &'static str,
    /// Used in image.rs:1255 (accessibility).
    pub image_zoom_template: &'static str,

    // Inline alert
    /// Used in inline_alert.rs:50 (accessibility).
    pub close_alert: &'static str,
    // Copy button, keyboard keys and status bar
    /// Name of the copy button.
    pub copy_action: &'static str,
    /// Select all the text of a view.
    pub select_all_action: &'static str,
    /// Announcement after a copy.
    pub copied_notice: &'static str,
    /// Spoken joiner between the keys of a chord: " plus ".
    pub kbd_plus: &'static str,
    /// Spoken name of the Control key.
    pub kbd_control: &'static str,
    /// Spoken name of the Shift key.
    pub kbd_shift: &'static str,
    /// Spoken name of the macOS Command key.
    pub kbd_command: &'static str,
    /// Spoken name of the macOS Option key.
    pub kbd_option: &'static str,
    /// Accessible name of the status bar.
    pub status_bar_label: &'static str,
    /// Placeholder of the settings search field.
    pub settings_search: &'static str,
    /// Shown when the settings search finds nothing.
    pub settings_no_results: &'static str,
    /// Button that restores every setting.
    pub settings_reset_all: &'static str,
    /// Per-item action that restores one setting.
    pub settings_reset_one: &'static str,
    /// Accessible name of the settings page.
    pub settings_label: &'static str,
    /// Button that goes to the next question.
    pub quiz_next: &'static str,
    /// Button that ends the questionnaire.
    pub quiz_finish: &'static str,
    /// Progress: question {0} of {1}.
    pub quiz_step_template: &'static str,
    /// Title of the answers summary.
    pub quiz_summary: &'static str,
    /// Too few options chosen: at least {0}.
    pub quiz_min_choices_template: &'static str,
    /// Too many options chosen: at most {0}.
    pub quiz_max_choices_template: &'static str,
    /// Accessible name of the custom title bar.
    pub title_bar_label: &'static str,
    /// Accessible name of the diff view.
    pub diff_label: &'static str,
    /// Spoken role of an added line.
    pub diff_added_line: &'static str,
    /// Spoken role of a removed line.
    pub diff_removed_line: &'static str,
    /// Spoken text of a line with no characters.
    pub diff_blank_line: &'static str,
    /// Accessible name of the docking divider between two panes.
    pub dock_splitter: &'static str,
    /// Collapsed run of equal lines: {0} lines.
    pub diff_unchanged_template: &'static str,
    /// Go to the next change.
    pub diff_next_change: &'static str,
    /// Go to the previous change.
    pub diff_previous_change: &'static str,
    /// Side-by-side diff mode.
    pub diff_side_by_side: &'static str,
    /// Single-column diff mode.
    pub diff_inline: &'static str,
    /// Accessible name of the message list.
    pub chat_messages_label: &'static str,
    /// Jump-to-latest button: {0} new messages.
    pub chat_new_messages_template: &'static str,
    /// Unread separator.
    pub chat_unread: &'static str,
    /// Typing indicator: {0} is typing.
    pub chat_typing_template: &'static str,
    /// Date separator for today.
    pub chat_today: &'static str,
    /// Date separator for yesterday.
    pub chat_yesterday: &'static str,
    /// Message state: sending.
    pub chat_sending: &'static str,
    /// Message state: sent.
    pub chat_sent: &'static str,
    /// Message state: read.
    pub chat_read: &'static str,
    /// Message state: failed.
    pub chat_failed: &'static str,
    /// Action that resends a failed message.
    pub chat_retry: &'static str,
    /// Action that replies to a message.
    pub chat_reply: &'static str,
    /// Reaction chip: {0} emoji, {1} count.
    pub chat_reaction_template: &'static str,
    /// Opens an attachment.
    pub attachment_open: &'static str,
    /// Downloads an attachment.
    pub attachment_download: &'static str,
    /// Cancels an attachment upload.
    pub attachment_cancel: &'static str,
    /// Removes an attachment from a draft.
    pub attachment_remove: &'static str,
    /// File size unit for bytes.
    pub size_unit_b: &'static str,
    /// File size unit for kilobytes.
    pub size_unit_kb: &'static str,
    /// File size unit for megabytes.
    pub size_unit_mb: &'static str,
    /// File size unit for gigabytes.
    pub size_unit_gb: &'static str,
    /// File size unit for terabytes.
    pub size_unit_tb: &'static str,
    /// Starts dictation.
    pub dictation_start: &'static str,
    /// Stops dictation.
    pub dictation_stop: &'static str,
    /// Shown while listening.
    pub dictation_listening: &'static str,
    /// Microphone permission denied.
    pub dictation_denied: &'static str,
    /// No recognizer on this platform.
    pub dictation_unsupported: &'static str,
    /// Recognition failed.
    pub dictation_error: &'static str,
    /// Title of the card a failure boundary shows in place of a failed panel.
    pub failure_title: &'static str,
    /// Label of the button that rebuilds a failed panel.
    pub reload: &'static str,

    // Confirmation and period dialogs
    /// Used in confirm.rs:109 (painting).
    pub confirm: &'static str,
    /// Used in confirm.rs:110 (painting).
    pub cancel: &'static str,
    /// Used in date_range_picker.rs:137 (accessibility).
    pub select_period: &'static str,
    /// Used in date_range_picker.rs:138 (default field label).
    pub date_range_placeholder: &'static str,

    // File drop area
    /// Used in extras.rs:252 (painting).
    pub drop_zone_text: &'static str,

    // Windows and containers
    /// Used in containers.rs:479,notifications.rs:1759,snackbar.rs:840,sheet.rs:768 (accessibility).
    pub close: &'static str,
    /// Used in containers.rs:480,482 (accessibility).
    pub restore: &'static str,
    /// Used in containers.rs:481 (accessibility).
    pub maximize: &'static str,
    /// Used in containers.rs:483 (accessibility).
    pub minimize: &'static str,

    // Sheet
    /// Used in sheet.rs:760 (accessibility).
    pub sheet_handle: &'static str,
    /// Used in sheet.rs:207 (accessibility).
    pub sheet_side_panel: &'static str,
    /// Used in sheet.rs:209 (accessibility).
    pub sheet_bottom_panel: &'static str,

    // Breadcrumb and toolbar
    /// Used in breadcrumb.rs:51 (accessibility).
    pub breadcrumb_nav: &'static str,
    /// Used in breadcrumb.rs:52 (accessibility).
    pub show_hidden_items: &'static str,
    /// Used in toolbar.rs:196 (accessibility).
    pub more_options: &'static str,

    // Scrolling
    /// Used in scroll_top.rs:49 (accessibility).
    pub back_to_top: &'static str,
    /// Used in scroll.rs (accessibility): name of a focusable scroll view.
    pub scroll_area: &'static str,

    // Navigation and menus
    /// Used in navigation.rs:261,navigation.rs:520 (accessibility).
    pub navigation: &'static str,
    /// Used in navigation.rs:524 (accessibility).
    pub none_value: &'static str,
    /// Used in navigation_rail.rs:562,tiered_menu.rs:732 (accessibility).
    pub menu: &'static str,
    /// Used in tiered_menu.rs:914 (accessibility).
    pub navigation_menu: &'static str,
    /// Used in tiered_menu.rs:1843 (accessibility).
    pub mega_menu: &'static str,
    /// Used in menubar.rs:974 (accessibility).
    pub menubar_label: &'static str,

    // Tree, timeline, gauge and editor
    /// Used in tree_view.rs:1136 (accessibility).
    pub tree_default_label: &'static str,
    /// Used in timeline.rs:277 (accessibility).
    pub timeline_label: &'static str,
    /// Used in meter_group.rs:197 (accessibility).
    pub meter_group_label: &'static str,
    /// Used in editor.rs:442 (accessibility).
    pub editor_label: &'static str,

    // Progress and loading
    /// Used in block_ui.rs:75,block_ui.rs:349,skeleton.rs:340,loading_indicator.rs:430 (accessibility).
    pub loading: &'static str,
    /// Used in progress.rs:356 (accessibility).
    pub progress_label: &'static str,
    /// Used in progress.rs:359 (accessibility).
    pub percent_template: &'static str,
    /// Used in progress.rs:359,progress_indicator.rs:253 (accessibility).
    pub indeterminate: &'static str,

    // Progress status
    /// Used in progress.rs:412,motion.rs:294,306 (state announcement).
    pub running: &'static str,
    /// Used in progress.rs:414,stepper.rs:76 (state announcement).
    pub done: &'static str,
    /// Used in progress.rs:416,motion.rs:294,306 (state announcement).
    pub paused: &'static str,

    // Stepper
    /// Used in stepper.rs:74 (state announcement).
    pub stepper_pending: &'static str,
    /// Used in stepper.rs:75 (state announcement).
    pub stepper_current: &'static str,
    /// Used in stepper.rs:77 (state announcement).
    pub stepper_error: &'static str,

    // Selection
    /// Used in selection.rs:1206 (accessibility).
    pub remove_template: &'static str,

    // Split pane
    /// Used in split_pane.rs:472 (accessibility).
    pub splitter_template: &'static str,
    /// Screen reader text when a panel is docked into a group ({0} = panel title).
    pub panel_docked_template: &'static str,

    // HCT color picker
    /// Used in color_picker.rs:444 (accessibility).
    pub color_picker_label: &'static str,
    /// Used in color_picker.rs:50 (painting).
    pub color_picker_title: &'static str,

    // Time picker
    /// Used in pickers.rs:848 (painting).
    pub time_picker_title: &'static str,
    /// Used in pickers.rs:925 (accessibility).
    pub time_label: &'static str,
    /// Letters for the day in the date input hint ("dd" in
    /// `dd/mm/aaaa`); the date fields put them in the locale's order.
    pub date_hint_day: &'static str,
    /// Letters for the month in the date input hint ("mm").
    pub date_hint_month: &'static str,
    /// Letters for the year in the date input hint ("aaaa" in pt-BR).
    pub date_hint_year: &'static str,
    /// The typed date is before the earliest date the field allows.
    pub date_before_min: &'static str,
    /// The typed date is after the latest date the field allows.
    pub date_after_max: &'static str,
    /// The typed date is one the field does not allow (an unavailable day, or a range across one).
    pub date_unavailable: &'static str,
    /// The typed time is before the earliest time the field allows.
    pub time_before_min: &'static str,
    /// The typed time is after the latest time the field allows.
    pub time_after_max: &'static str,
    /// The typed minutes are not on the field's minute step.
    pub time_off_step: &'static str,
    /// The typed text is not a date in the locale's short format.
    pub date_format_invalid: &'static str,
    /// A segmented button got a segment count outside the allowed range; `{0}` and `{1}` are the bounds, `{2}` the count given.
    pub segmented_count_template: &'static str,
    /// A selection index has no item; `{0}` is the index, `{1}` the item count.
    pub select_index_template: &'static str,
    /// Accessible label of the date picker button that switches to typing the date.
    pub date_input_mode: &'static str,
    /// Accessible label of the date picker button that switches back to the calendar.
    pub date_calendar_mode: &'static str,

    // Texts that used to be fixed in pt-BR (progress, motion, counts)
    /// Progress status: `{0}` value, `{1}` state.
    pub progress_status_template: &'static str,
    /// Indeterminate progress value inside the status.
    pub progress_indeterminate_value: &'static str,
    /// Ripple motion status: `{0}` state, `{1}` reduced-motion suffix.
    pub motion_ripple_status_template: &'static str,
    /// Motion status: value, target, state, speed, duration and suffix.
    pub motion_status_template: &'static str,
    /// Motion status suffix when reduced motion is active.
    pub motion_reduced_motion: &'static str,
    /// Palette announcement with one command.
    pub palette_count_one: &'static str,
    /// Palette announcement with `{0}` commands.
    pub palette_count_other: &'static str,
    /// Autocomplete announcement with one result.
    pub autocomplete_results_one: &'static str,
    /// Autocomplete announcement with `{0}` results.
    pub autocomplete_results_other: &'static str,

    // Picker and export texts that used to be fixed in pt-BR
    /// Used in pickers.rs (accessibility).
    pub time_picker_select_hours: &'static str,
    /// Used in pickers.rs (accessibility).
    pub time_picker_select_minutes: &'static str,
    /// Used in pickers.rs (accessibility).
    pub time_picker_hour: &'static str,
    /// Used in pickers.rs (accessibility).
    pub time_picker_minute: &'static str,
    /// Used in pickers.rs (accessibility).
    pub time_picker_period: &'static str,
    /// Used in color_picker.rs (accessibility).
    pub color_picker_hue: &'static str,
    /// Used in color_picker.rs (accessibility).
    pub color_picker_chroma: &'static str,
    /// Used in color_picker.rs (accessibility).
    pub color_picker_hex: &'static str,
    /// Used in color_picker.rs (accessibility).
    pub color_picker_tone: &'static str,
    /// Accessible name of the button that opens a color picker.
    pub color_picker_open: &'static str,
    /// Spectrum color picker (accessibility and titles).
    pub color_picker_saturation: &'static str,
    /// Spectrum color picker (accessibility and titles).
    pub color_picker_brightness: &'static str,
    /// Spectrum color picker (accessibility and titles).
    pub color_picker_opacity: &'static str,
    /// Spectrum color picker (accessibility and titles).
    pub color_picker_presets: &'static str,
    /// Spectrum color picker (accessibility and titles).
    pub color_picker_recent: &'static str,
    /// Used in data_grid.rs (clipboard announcement).
    pub grid_clipboard_failed: &'static str,
    /// Used in data_grid.rs (accessibility).
    pub grid_filter_search: &'static str,

    // Localizable error keys.
    /// ServiceError::Clipboard (service).
    pub service_clipboard_template: &'static str,
    /// ServiceError::FileDialog (service).
    pub service_file_dialog_template: &'static str,
    /// ServiceError::OpenUrl (service).
    pub service_open_url_template: &'static str,
    /// ServiceError::Unsupported (service).
    pub service_unsupported_template: &'static str,
    /// ServiceError::Io (service).
    pub service_io_template: &'static str,
    /// ColumnStateCodecError frame: {0} = line, {1} = message.
    pub codec_line_template: &'static str,
    /// ColumnStateCodecError::UnknownHeader.
    pub codec_unknown_header: &'static str,
    /// ColumnStateCodecError message (missing field).
    pub codec_missing_field: &'static str,
    /// ColumnStateCodecError message (invalid escape).
    pub codec_invalid_escape: &'static str,
    /// ColumnStateCodecError message (invalid number).
    pub codec_invalid_number: &'static str,
    /// ColumnStateCodecError message (invalid date).
    pub codec_invalid_date: &'static str,
    /// ColumnStateCodecError message (invalid width).
    pub codec_invalid_width: &'static str,
    /// ColumnStateCodecError message (invalid pinning).
    pub codec_invalid_pin: &'static str,
    /// ColumnStateCodecError message (invalid hidden).
    pub codec_invalid_hidden: &'static str,
    /// ColumnStateCodecError message (invalid direction).
    pub codec_invalid_direction: &'static str,
    /// ColumnStateCodecError message (invalid comparison).
    pub codec_invalid_comparison: &'static str,
    /// ColumnStateCodecError message (unknown filter).
    pub codec_unknown_filter: &'static str,
    /// ColumnStateCodecError message (unknown row).
    pub codec_unknown_line: &'static str,
    /// CommandError::DuplicateId.
    pub command_duplicate_template: &'static str,
    /// CommandError::ShortcutConflict ({0} = shortcut, {1} = existing command).
    pub command_conflict_template: &'static str,
    /// PersistenceStatus::Idle.
    pub persistence_idle: &'static str,
    /// PersistenceStatus::Queued.
    pub persistence_queued: &'static str,
    /// PersistenceStatus::Working(Save).
    pub persistence_saving: &'static str,
    /// PersistenceStatus::Working(Load).
    pub persistence_loading: &'static str,
    /// PersistenceStatus::Saved.
    pub persistence_saved: &'static str,
    /// PersistenceStatus::Restored.
    pub persistence_restored: &'static str,
    /// PersistenceStatus::Cancelled.
    pub persistence_cancelled: &'static str,
    /// PersistenceStatus::Error ({0} = error).
    pub persistence_error_template: &'static str,
    /// Button that repeats the failed save or restore.
    pub persistence_retry: &'static str,
    /// Button that goes back to the layout the app started with.
    pub persistence_factory_layout: &'static str,
    /// Status after the factory layout was applied.
    pub persistence_factory_restored: &'static str,
    /// The layouts folder could not be created ({0} = folder).
    pub persistence_problem_folder_template: &'static str,
    /// No permission to write the layout ({0} = file).
    pub persistence_problem_permission_template: &'static str,
    /// Any other disk failure ({0} = file).
    pub persistence_problem_disk_template: &'static str,
    /// Restore asked before any layout was saved.
    pub persistence_problem_no_saved: &'static str,
    /// The saved layout comes from a newer app version.
    pub persistence_problem_version: &'static str,
    /// The saved layout cannot be read.
    pub persistence_problem_corrupted: &'static str,
    /// What to do after a failed layout operation.
    pub persistence_problem_hint: &'static str,
    /// RestoreLayoutError::Factory ({0} = error).
    pub restore_factory_template: &'static str,
    /// RestoreLayoutError::RemovesLivePanel ({0} = id).
    pub restore_removes_live_template: &'static str,
    /// RestoreLayoutError::InteractionInProgress.
    pub restore_interaction: &'static str,
    /// RestoreLayoutError::InvalidModel ({0} = error in Debug).
    pub restore_invalid_template: &'static str,
    /// RestoreLayoutError::UnavailablePanel ({0} = id).
    pub restore_unavailable_template: &'static str,
    /// DockMoveError::WorkspaceMissing ({0} = workspace id).
    pub dock_move_workspace_missing_template: &'static str,
    /// DockMoveError::TargetInsideSource.
    pub dock_move_target_inside_source: &'static str,
    /// DockMoveError::AlreadyInTarget ({0} = panel id).
    pub dock_move_already_in_target_template: &'static str,
    /// DockMoveError::MetadataMissing ({0} = panel id).
    pub dock_move_metadata_missing_template: &'static str,
    /// DockMoveError::NotInSource ({0} = panel id).
    pub dock_move_not_in_source_template: &'static str,
    /// DockMoveError::Source ({0} = model error).
    pub dock_move_source_template: &'static str,
    /// DockMoveError::Destination ({0} = model error).
    pub dock_move_destination_template: &'static str,
    /// DockPersistenceError::InvalidName.
    pub dock_persistence_invalid_name: &'static str,
    /// DockPersistenceError::DataDirUnavailable.
    pub dock_persistence_data_dir_unavailable: &'static str,
    /// DockPersistenceError::Storage ({0} = platform error).
    pub dock_persistence_storage_template: &'static str,
    /// DockPersistenceError::AlreadyAttached.
    pub dock_persistence_already_attached: &'static str,
    /// DockPersistenceError::ControllerInUse.
    pub dock_persistence_controller_in_use: &'static str,
    /// DockPersistenceError::WorkerShuttingDown.
    pub dock_persistence_worker_shutting_down: &'static str,
    /// DockHistoryError::AlreadyAttached.
    pub dock_history_already_attached: &'static str,
    /// DockHistoryError::ControllerInUse.
    pub dock_history_controller_in_use: &'static str,
    /// PanelFactoryError::AlreadyRegistered ({0} = panel id).
    pub panel_factory_registered_template: &'static str,
    /// PanelFactoryError::FactoryMissing ({0} = panel id).
    pub panel_factory_missing_template: &'static str,
    /// PanelFactoryError::IdentityMismatch ({0} = requested id, {1} = returned id).
    pub panel_factory_identity_template: &'static str,
    /// GridExportError::Dialog ({0} = format, {1} = dialog error).
    pub grid_export_dialog_template: &'static str,
    /// GridExportError::Io ({0} = format, {1} = file, {2} = write error).
    pub grid_export_write_template: &'static str,
    /// Accessible value of Md3Rating ({0} = value, {1} = maximum).
    pub rating_value_template: &'static str,
    /// Used in rich_text (rich text accessibility).
    pub rich_text_label: &'static str,
    /// Used in rich_text (hint of a focused link).
    pub link_open_hint: &'static str,
    /// Tab context menu, close this tab.
    pub tab_menu_close: &'static str,
    /// Tab context menu, close the other tabs.
    pub tab_menu_close_others: &'static str,
    /// Tab context menu, close the tabs to the right.
    pub tab_menu_close_right: &'static str,
    /// Accessible name of the tab bar.
    pub tab_bar_label: &'static str,
    /// Text of the native drag handle ({0} = panel title).
    pub drag_handle_template: &'static str,
    /// Accessible name of the native drag handle ({0} = panel title).
    pub drag_handle_label_template: &'static str,
    /// Label of the Markdown content.
    pub markdown_label: &'static str,
    /// Label of the Markdown editor.
    pub markdown_editor_label: &'static str,
    /// Label of the Markdown preview.
    pub markdown_preview_label: &'static str,
    /// Bold action.
    pub md_bold: &'static str,
    /// Italic action.
    pub md_italic: &'static str,
    /// Heading action.
    pub md_heading: &'static str,
    /// Bulleted list action.
    pub md_bullet_list: &'static str,
    /// Numbered list action.
    pub md_numbered_list: &'static str,
    /// Insert link action.
    pub md_link: &'static str,
    /// Code action.
    pub md_code: &'static str,
    /// Quote action.
    pub md_quote: &'static str,
    /// Strikethrough action.
    pub md_strikethrough: &'static str,
    /// Task list action.
    pub md_task_list: &'static str,
    /// Horizontal rule action.
    pub md_horizontal_rule: &'static str,
    /// Insert table action.
    pub md_table: &'static str,
    /// Undo action.
    pub md_undo: &'static str,
    /// Redo action.
    pub md_redo: &'static str,
    /// Show preview action.
    pub md_show_preview: &'static str,
    /// Show source code action.
    pub md_show_source: &'static str,
    /// L1: title of the Markdown alert `[!NOTE]`.
    pub md_alert_note: &'static str,
    /// L1: title of the Markdown alert `[!TIP]`.
    pub md_alert_tip: &'static str,
    /// L1: title of the Markdown alert `[!IMPORTANT]`.
    pub md_alert_important: &'static str,
    /// L1: title of the Markdown alert `[!WARNING]`.
    pub md_alert_warning: &'static str,
    /// L1: title of the Markdown alert `[!CAUTION]`.
    pub md_alert_caution: &'static str,
    /// L2: button that copies a Markdown code block.
    pub md_copy_code: &'static str,
    /// Copy button of a code block when the document has more than one:
    /// `{0}` is the block's position, `{1}` how many there are.
    pub md_copy_code_nth_template: &'static str,
    /// L2: confirmation announced after copying a code block.
    pub md_code_copied: &'static str,
    /// L3: name of a tab's close button; `{0}` is the tab label.
    pub tab_close_template: &'static str,
    /// L3: description of a tab with unsaved changes.
    pub tab_modified: &'static str,
    /// Label of the document editor.
    pub document_editor_label: &'static str,
    /// L9.4: accessible name of a raw block (Markdown that the visual editor
    /// shows as source text and does not edit).
    pub doc_raw_block: &'static str,
    /// L9.2: accessible name of a code block without a language.
    pub doc_code_block: &'static str,
    /// L9.2: accessible name of a code block; `{0}` is the language.
    pub doc_code_block_template: &'static str,
    /// L9.2: code block description: Tab indents; Esc and Tab leave.
    pub doc_code_tab_hint: &'static str,
    /// L9.3: accessible name of a table in the document editor.
    pub doc_table: &'static str,
    /// L9.3: table description: how to move between cells and leave.
    pub doc_table_hint: &'static str,
    /// Underline action.
    pub doc_underline: &'static str,
    /// Label of the search field.
    pub find_label: &'static str,
    /// Label of the replace field.
    pub replace_label: &'static str,
    /// Replace current result action.
    pub replace_one: &'static str,
    /// Replace all results action.
    pub replace_all_label: &'static str,
    /// Go to next result action.
    pub find_next: &'static str,
    /// Go to previous result action.
    pub find_previous: &'static str,
    /// Case-sensitive search option.
    pub match_case: &'static str,
    /// Whole-word search option.
    pub whole_word: &'static str,
    /// Result counter ({current} = current, {total} = total).
    pub find_matches: &'static str,
    /// No search results notice.
    pub find_no_matches: &'static str,
    /// Close search action.
    pub find_close: &'static str,
    /// Title of the security settings page.
    pub security_settings_title: &'static str,
    /// Label of the security profile selector.
    pub security_profile_label: &'static str,
    /// Security profile off option.
    pub security_profile_off: &'static str,
    /// Default security profile option.
    pub security_profile_standard: &'static str,
    /// Strict security profile option.
    pub security_profile_strict: &'static str,
    /// Custom security profile option.
    pub security_profile_custom: &'static str,
    /// Notice that the setting was set by the administrator.
    pub security_locked_by_admin: &'static str,
    /// Label of the brute-force protection.
    pub security_attempts_label: &'static str,
    /// Label of the number of attempts before lockout.
    pub security_max_attempts: &'static str,
    /// Temporary lockout message ({0} = seconds remaining).
    pub security_locked_out: &'static str,
    /// Incorrect attempt message ({0} = attempts remaining).
    pub security_attempts_left: &'static str,
    /// Label of the inactivity lock.
    pub security_idle_lock_label: &'static str,
    /// Label of the inactivity minutes.
    pub security_idle_minutes: &'static str,
    /// Title of the locked session screen.
    pub security_unlock_title: &'static str,
    /// Unlock button action.
    pub security_unlock_action: &'static str,
    /// Label of the clipboard clearing ({0} = seconds).
    pub security_clipboard_clear: &'static str,
    /// Label of the screen capture protection.
    pub security_capture_protection: &'static str,
    /// Label of the audit log.
    pub security_audit_label: &'static str,
    /// Label of the MCP integration permission.
    pub security_mcp_allowed: &'static str,
    /// Action rate-limit message ({0} = seconds).
    pub security_rate_limited: &'static str,
    /// Notice of copy disabled in a sensitive field.
    pub security_copy_blocked: &'static str,
    /// Label of the web page (WebView).
    pub webview_label: &'static str,
    /// Text shown while the WebView loads.
    pub webview_loading: &'static str,
    /// Notice of WebView unavailable on the platform.
    pub webview_unavailable: &'static str,
    /// Notice of missing WebView2 runtime.
    pub webview_runtime_missing: &'static str,
    /// Blocked navigation message ({0} = reason).
    pub webview_blocked: &'static str,
    /// Title of the permission confirmation for an agent.
    pub mcp_confirm_title: &'static str,
    /// Confirmation body ({0} = action name).
    pub mcp_confirm_body: &'static str,
    /// Button to allow the agent action.
    pub mcp_allow: &'static str,
    /// Button to deny the agent action.
    pub mcp_deny: &'static str,
    /// Name of a curve editor handle (`{0}` = 1 or 2).
    pub bezier_handle_template: &'static str,
    /// Value of a curve editor handle (`{0}` time, `{1}` progress).
    pub bezier_value_template: &'static str,
    /// Title of the error screen shown when the GPU cannot be recovered.
    pub gpu_failure_title: &'static str,
    /// The one-sentence explanation under that title.
    pub gpu_failure_body: &'static str,
    /// The button that tries to start the GPU again.
    pub gpu_failure_retry: &'static str,
    /// Web host notice when the browser has no WebGPU.
    pub web_no_webgpu: &'static str,
    /// Web host notice when the GPU cannot be started or recovered.
    pub web_gpu_failed: &'static str,
    /// Web host notice after a panic stopped the app.
    pub web_panic: &'static str,
    /// The button of those notices that reloads the page.
    pub web_notice_reload: &'static str,
    /// Title of the page the router shows when the address of the
    /// page matches no route.
    pub route_not_found_title: &'static str,
    /// The sentence under that title; `{0}` is the address.
    pub route_not_found_body: &'static str,
    /// The button of that page that goes back to the app's start.
    pub route_not_found_action: &'static str,

    // Charts
    /// Accessible name of a line chart.
    pub chart_line: &'static str,
    /// Accessible name of an area chart.
    pub chart_area: &'static str,
    /// Accessible name of a bar chart.
    pub chart_bar: &'static str,
    /// Accessible name of a scatter chart.
    pub chart_scatter: &'static str,
    /// Accessible name of a pie chart.
    pub chart_pie: &'static str,
    /// Accessible name of a donut chart.
    pub chart_donut: &'static str,
    /// Default title of a combined bar and line chart.
    pub chart_combo: &'static str,
    /// Accessible name of a combined bar and line chart.
    pub chart_combo_full: &'static str,
    /// Accessible name of a horizontal bar chart.
    pub chart_bar_h: &'static str,
    /// Accessible name of a stacked horizontal bar chart.
    pub chart_bar_h_stacked: &'static str,
    /// Accessible name of a 100 % stacked horizontal bar chart.
    pub chart_bar_h_percent: &'static str,
    /// Accessible name of a stacked bar chart.
    pub chart_bar_stacked: &'static str,
    /// Accessible name of a 100 % stacked bar chart.
    pub chart_bar_percent: &'static str,
    /// Accessible name of a stacked area chart.
    pub chart_area_stacked: &'static str,
    /// Accessible name of a 100 % stacked area chart.
    pub chart_area_percent: &'static str,
    /// Accessible name of a bubble chart.
    pub chart_bubble: &'static str,
    /// Accessible name of a step line chart.
    pub chart_line_step: &'static str,
    /// Accessible name of a smooth line chart.
    pub chart_line_smooth: &'static str,
    /// Pie summary: {0} kind, {1} slices, {2} total.
    pub chart_summary_pie: &'static str,
    /// One slice of the pie summary: {0} label, {1} share in %.
    pub chart_summary_slice: &'static str,
    /// Chart summary: {0} kind, {1} series count, {2} series word, {3} points.
    pub chart_summary: &'static str,
    /// One series (chart summary).
    pub chart_series_one: &'static str,
    /// Several series (chart summary).
    pub chart_series_many: &'static str,
    /// Range of a series in the summary: {0} name, {1} lowest, {2} highest.
    pub chart_series_range: &'static str,
    /// Last value of a series in the summary: {0}.
    pub chart_series_last: &'static str,
    /// What the summary leaves out: {0} more items.
    pub chart_more: &'static str,
    /// Zoom window in the chart description: from {0} to {1}.
    pub chart_zoom: &'static str,
    /// Name of the hidden data table of a chart: {0} chart title.
    pub chart_data_table: &'static str,
    /// Accessible name of a chart legend.
    pub chart_legend: &'static str,
    /// CSV header of a bubble size column: {0} series name.
    pub chart_bubble_size: &'static str,
    /// Default series name of a pie or donut chart.
    pub chart_value: &'static str,

    // Chart kinds of Md3Plot
    /// Text of a missing value in an Md3Plot chart kind.
    pub plot_no_data: &'static str,
    /// Row header "item" of a treemap or gauge table.
    pub plot_item: &'static str,
    /// Column header "group" of a treemap or box plot table.
    pub plot_group: &'static str,
    /// Accessible name of a treemap.
    pub treemap_name: &'static str,
    /// Treemap summary: {0} items, {1} the groups part (or empty), {2} total.
    pub treemap_summary: &'static str,
    /// Groups part of the treemap summary: {0} groups.
    pub treemap_in_groups: &'static str,
    /// Largest items of the treemap summary: {0} item list.
    pub treemap_largest: &'static str,
    /// Accessible name of a Sankey diagram.
    pub sankey_name: &'static str,
    /// Suffix of a Sankey link that is not drawn.
    pub sankey_ignored: &'static str,
    /// Row header of a Sankey table.
    pub sankey_node_or_link: &'static str,
    /// Column header of a Sankey node's inflow.
    pub sankey_inflow: &'static str,
    /// Column header of a Sankey node's outflow.
    pub sankey_outflow: &'static str,
    /// Text of a Sankey node: {0} name, {1} inflow, {2} outflow.
    pub sankey_node: &'static str,
    /// Sankey summary: {0} nodes, {1} columns, {2} drawn links.
    pub sankey_summary: &'static str,
    /// Ignored links in the Sankey summary: {0} count.
    pub sankey_ignored_links: &'static str,
    /// Largest flows of the Sankey summary: {0} link list.
    pub sankey_largest: &'static str,
    /// Accessible name of a Gantt chart.
    pub gantt_name: &'static str,
    /// Row header of a Gantt table.
    pub gantt_task: &'static str,
    /// Column header of a Gantt task's start.
    pub gantt_start: &'static str,
    /// Column header of a Gantt task's end.
    pub gantt_end: &'static str,
    /// Column header of a Gantt task's duration in days.
    pub gantt_days: &'static str,
    /// Column header of a Gantt task's completion.
    pub gantt_done: &'static str,
    /// Column header of a Gantt task's dependencies.
    pub gantt_depends: &'static str,
    /// Text of a Gantt task without dates: {0} name.
    pub gantt_no_date: &'static str,
    /// Text of a Gantt milestone: {0} name, {1} date.
    pub gantt_milestone: &'static str,
    /// Text of a Gantt task: {0} name, {1} start, {2} end, {3} days.
    pub gantt_span: &'static str,
    /// Completion part of a Gantt task's text: {0} percent.
    pub gantt_done_part: &'static str,
    /// Dependencies part of a Gantt task's text: {0} task list.
    pub gantt_depends_part: &'static str,
    /// Gantt summary: {0} tasks, {1} milestones, {2} first date, {3} last date, {4} dependencies.
    pub gantt_summary: &'static str,
    /// Accessible name of a candlestick chart.
    pub candlestick_name: &'static str,
    /// Legend entry of the rising candles.
    pub candlestick_up: &'static str,
    /// Legend entry of the falling candles.
    pub candlestick_down: &'static str,
    /// Row header of a candlestick table.
    pub candlestick_period: &'static str,
    /// Column header of a candle's open.
    pub candlestick_open: &'static str,
    /// Column header of a candle's high.
    pub candlestick_high: &'static str,
    /// Column header of a candle's low.
    pub candlestick_low: &'static str,
    /// Column header of a candle's close.
    pub candlestick_close: &'static str,
    /// Text of a candle: {0} period, {1} open, {2} high, {3} low, {4} close.
    pub candlestick_item: &'static str,
    /// Summary of a candlestick chart without candles: {0} series name.
    pub candlestick_empty: &'static str,
    /// Candlestick summary: {0} name, {1} periods, {2} first, {3} last, {4} open, {5} close, {6} sign, {7} change in %, {8} high, {9} low, {10} rising, {11} falling.
    pub candlestick_summary: &'static str,
    /// Accessible name of a box plot.
    pub boxplot_name: &'static str,
    /// Column header of a box plot group's minimum.
    pub boxplot_min: &'static str,
    /// Column header of a box plot group's lower whisker.
    pub boxplot_low_whisker: &'static str,
    /// Column header of a box plot group's first quartile.
    pub boxplot_q1: &'static str,
    /// Column header of a box plot group's median.
    pub boxplot_median: &'static str,
    /// Column header of a box plot group's third quartile.
    pub boxplot_q3: &'static str,
    /// Column header of a box plot group's upper whisker.
    pub boxplot_high_whisker: &'static str,
    /// Column header of a box plot group's maximum.
    pub boxplot_max: &'static str,
    /// Column header of a box plot group's outlier count.
    pub boxplot_outliers: &'static str,
    /// Text of a box plot group: {0} name, {1} median, {2} Q1, {3} Q3, {4} lower whisker, {5} upper whisker, {6} outliers.
    pub boxplot_item: &'static str,
    /// Box plot summary: {0} groups.
    pub boxplot_summary: &'static str,
    /// Groups the box plot summary leaves out: {0} count.
    pub boxplot_more: &'static str,
    /// Accessible name of a radar chart.
    pub radar_name: &'static str,
    /// Row header of a radar table.
    pub radar_axis: &'static str,
    /// Radar summary: {0} axes, {1} axis list, {2} series.
    pub radar_summary: &'static str,
    /// Highest axis of a radar series: {0} series, {1} axis, {2} value.
    pub radar_best: &'static str,
    /// Accessible name of a histogram.
    pub histogram_name: &'static str,
    /// Row header of a histogram table.
    pub histogram_interval: &'static str,
    /// Count column header of a histogram table: {0} series name.
    pub histogram_count: &'static str,
    /// Histogram summary: {0} name, {1} values, {2} bins.
    pub histogram_summary: &'static str,
    /// Range of the histogram summary: from {0} to {1}.
    pub histogram_span: &'static str,
    /// Most frequent bin of the histogram summary: {0} interval, {1} count.
    pub histogram_mode: &'static str,
    /// Accessible name of a heatmap.
    pub heatmap_name: &'static str,
    /// Row header of a heatmap table (the map's columns).
    pub heatmap_column: &'static str,
    /// Heatmap summary: {0} rows, {1} columns, {2} lowest, {3} highest.
    pub heatmap_summary: &'static str,
    /// Highest cell of the heatmap summary: {0} cell text.
    pub heatmap_largest: &'static str,
    /// Accessible name of a funnel chart.
    pub funnel_name: &'static str,
    /// Row header of a funnel table.
    pub funnel_stage: &'static str,
    /// Column header of a stage's share of the first stage.
    pub funnel_of_first: &'static str,
    /// Column header of a stage's share of the previous stage.
    pub funnel_of_previous: &'static str,
    /// Text of a funnel stage: {0} name, {1} value, {2} % of the first, {3} % of the previous.
    pub funnel_item: &'static str,
    /// Funnel summary: {0} stages.
    pub funnel_summary: &'static str,
    /// Stages the funnel summary leaves out: {0} count.
    pub funnel_more: &'static str,
    /// Accessible name of a gauge.
    pub gauge_name: &'static str,
    /// Column header of a gauge table (the value, or a range's start).
    pub gauge_value_or_start: &'static str,
    /// Column header of a gauge table (the maximum, or a range's end).
    pub gauge_max_or_end: &'static str,
    /// Text of a gauge's value: {0} label, {1} value, {2} percent, {3} minimum, {4} maximum.
    pub gauge_item: &'static str,
    /// Text of a gauge range: {0} label, {1} start, {2} end.
    pub gauge_range: &'static str,
    /// Gauge summary: {0} label, {1} value, {2} minimum, {3} maximum.
    pub gauge_summary: &'static str,
    /// Range holding the value, in the gauge summary: {0} label.
    pub gauge_band: &'static str,
    /// Thresholds of the gauge summary: {0} value list.
    pub gauge_thresholds: &'static str,
    /// Accessible name of a sparkline.
    pub sparkline_name: &'static str,
    /// Row header of a sparkline table.
    pub sparkline_index: &'static str,
    /// Summary of a sparkline without finite values: {0} name.
    pub sparkline_empty: &'static str,
    /// Trend of a flat sparkline.
    pub sparkline_steady: &'static str,
    /// Trend of a rising sparkline.
    pub sparkline_rising: &'static str,
    /// Trend of a falling sparkline.
    pub sparkline_falling: &'static str,
    /// Sparkline summary: {0} name, {1} points, {2} trend, {3} lowest, {4} highest, {5} first, {6} last.
    pub sparkline_summary: &'static str,
    /// Last legend entry of a chart, for the {0} items that did not fit.
    pub chart_legend_more: &'static str,
    /// Date and time in a chart: {0} day, {1} month, {2} year, {3} hour, {4} minute, all zero-padded.
    pub chart_date_time: &'static str,
    /// Day label of a chart time axis: {0} day, {1} month.
    pub chart_date_day: &'static str,
    /// Month label of a chart time axis: {1} month, {2} year ({0} is the day, unused).
    pub chart_date_month: &'static str,
    /// Singular form of `chart_summary_pie` (count 1).
    pub chart_summary_pie_one: &'static str,
    /// Singular form of `chart_summary` (count 1).
    pub chart_summary_one: &'static str,
    /// Singular form of `chart_more` (count 1).
    pub chart_more_one: &'static str,
    /// Singular form of `chart_legend_more` (count 1).
    pub chart_legend_more_one: &'static str,
    /// Singular form of `treemap_summary` (count 1).
    pub treemap_summary_one: &'static str,
    /// Singular form of `treemap_in_groups` (count 1).
    pub treemap_in_groups_one: &'static str,
    /// Singular form of `sankey_ignored_links` (count 1).
    pub sankey_ignored_links_one: &'static str,
    /// Singular form of `gantt_span` (count 1).
    pub gantt_span_one: &'static str,
    /// Singular form of `boxplot_item` (count 1).
    pub boxplot_item_one: &'static str,
    /// Singular form of `boxplot_summary` (count 1).
    pub boxplot_summary_one: &'static str,
    /// Singular form of `boxplot_more` (count 1).
    pub boxplot_more_one: &'static str,
    /// Singular form of `funnel_summary` (count 1).
    pub funnel_summary_one: &'static str,
    /// Singular form of `funnel_more` (count 1).
    pub funnel_more_one: &'static str,
    /// Singular form of `sparkline_summary` (count 1).
    pub sparkline_summary_one: &'static str,
    /// Template of `sankey_summary` with each count as a phrase from its `_one`/`_other` pair ({0} nodes, {1} columns, {2} links).
    pub sankey_summary_parts: &'static str,
    /// Singular form of `sankey_nodes_other` (count 1).
    pub sankey_nodes_one: &'static str,
    /// Count phrase of `sankey_summary_parts` for a count other than 1: {0} nodes.
    pub sankey_nodes_other: &'static str,
    /// Singular form of `sankey_columns_other` (count 1).
    pub sankey_columns_one: &'static str,
    /// Count phrase of `sankey_summary_parts` for a count other than 1: {0} columns.
    pub sankey_columns_other: &'static str,
    /// Singular form of `sankey_links_other` (count 1).
    pub sankey_links_one: &'static str,
    /// Count phrase of `sankey_summary_parts` for a count other than 1: {0} drawn links.
    pub sankey_links_other: &'static str,
    /// Template of `gantt_summary` with each count as a phrase from its `_one`/`_other` pair ({0} tasks, {1} milestones, {2} start, {3} end, {4} dependencies).
    pub gantt_summary_parts: &'static str,
    /// Singular form of `gantt_tasks_other` (count 1).
    pub gantt_tasks_one: &'static str,
    /// Count phrase of `gantt_summary_parts` for a count other than 1: {0} tasks.
    pub gantt_tasks_other: &'static str,
    /// Singular form of `gantt_milestones_other` (count 1).
    pub gantt_milestones_one: &'static str,
    /// Count phrase of `gantt_summary_parts` for a count other than 1: {0} milestones.
    pub gantt_milestones_other: &'static str,
    /// Singular form of `gantt_dependencies_other` (count 1).
    pub gantt_dependencies_one: &'static str,
    /// Count phrase of `gantt_summary_parts` for a count other than 1: {0} dependencies.
    pub gantt_dependencies_other: &'static str,
    /// Template of `candlestick_summary` with each count as a phrase from its `_one`/`_other` pair (as `candlestick_summary`, with {1} periods, {10} rising and {11} falling periods as phrases).
    pub candlestick_summary_parts: &'static str,
    /// Singular form of `candlestick_periods_other` (count 1).
    pub candlestick_periods_one: &'static str,
    /// Count phrase of `candlestick_summary_parts` for a count other than 1: {0} periods.
    pub candlestick_periods_other: &'static str,
    /// Singular form of `candlestick_rising_other` (count 1).
    pub candlestick_rising_one: &'static str,
    /// Count phrase of `candlestick_summary_parts` for a count other than 1: {0} rising periods.
    pub candlestick_rising_other: &'static str,
    /// Singular form of `candlestick_falling_other` (count 1).
    pub candlestick_falling_one: &'static str,
    /// Count phrase of `candlestick_summary_parts` for a count other than 1: {0} falling periods.
    pub candlestick_falling_other: &'static str,
    /// Template of `radar_summary` with each count as a phrase from its `_one`/`_other` pair ({0} axes, {1} axis names, {2} series).
    pub radar_summary_parts: &'static str,
    /// Singular form of `radar_axes_other` (count 1).
    pub radar_axes_one: &'static str,
    /// Count phrase of `radar_summary_parts` for a count other than 1: {0} axes.
    pub radar_axes_other: &'static str,
    /// Singular form of `radar_series_other` (count 1).
    pub radar_series_one: &'static str,
    /// Count phrase of `radar_summary_parts` for a count other than 1: {0} series.
    pub radar_series_other: &'static str,
    /// Template of `histogram_summary` with each count as a phrase from its `_one`/`_other` pair ({0} name, {1} values, {2} bins).
    pub histogram_summary_parts: &'static str,
    /// Singular form of `histogram_values_other` (count 1).
    pub histogram_values_one: &'static str,
    /// Count phrase of `histogram_summary_parts` for a count other than 1: {0} values.
    pub histogram_values_other: &'static str,
    /// Singular form of `histogram_bins_other` (count 1).
    pub histogram_bins_one: &'static str,
    /// Count phrase of `histogram_summary_parts` for a count other than 1: {0} bins.
    pub histogram_bins_other: &'static str,
    /// Template of `heatmap_summary` with each count as a phrase from its `_one`/`_other` pair ({0} rows, {1} columns, {2} lowest, {3} highest).
    pub heatmap_summary_parts: &'static str,
    /// Singular form of `heatmap_rows_other` (count 1).
    pub heatmap_rows_one: &'static str,
    /// Count phrase of `heatmap_summary_parts` for a count other than 1: {0} rows.
    pub heatmap_rows_other: &'static str,
    /// Singular form of `heatmap_columns_other` (count 1).
    pub heatmap_columns_one: &'static str,
    /// Count phrase of `heatmap_summary_parts` for a count other than 1: {0} columns.
    pub heatmap_columns_other: &'static str,
    /// Hint of a drag source: how to pick it up with the keyboard.
    pub drag_source_hint: &'static str,
    /// Announced when a payload is picked up with the keyboard; `{0}` is its label.
    pub drag_picked_up_template: &'static str,
    /// Announced when the keyboard walk lands on a drop target; `{0}` is its label.
    pub drag_over_target_template: &'static str,
    /// Announced when a keyboard drag drops; `{0}` is the payload label.
    pub drag_dropped_template: &'static str,
    /// Announced when a keyboard drag is cancelled; `{0}` is the payload label.
    pub drag_cancelled_template: &'static str,
    /// Name of a dragged payload or a drop target that has no label.
    pub drag_item: &'static str,
    /// Which counts take the singular forms (`*_one`): `"one"`,
    /// only 1; `"zero-one"`, 0 and 1 (French, the CLDR rule `i = 0,1`, so
    /// also 1.5). Read it through [`UiStrings::is_singular`].
    pub plural_rule: &'static str,
    /// Tab context menu item that starts moving the panel with the keyboard.
    pub tab_menu_move: &'static str,
    /// Keyboard move of a panel: the place that adds it as a tab of a group; `{0}` is the panel shown there.
    pub dock_place_tab_template: &'static str,
    /// Keyboard move of a panel: the place left of a group; `{0}` is the panel shown there.
    pub dock_place_left_template: &'static str,
    /// Keyboard move of a panel: the place right of a group; `{0}` is the panel shown there.
    pub dock_place_right_template: &'static str,
    /// Keyboard move of a panel: the place above a group; `{0}` is the panel shown there.
    pub dock_place_above_template: &'static str,
    /// Keyboard move of a panel: the place below a group; `{0}` is the panel shown there.
    pub dock_place_below_template: &'static str,
    /// Keyboard move of a panel: the left edge of the workspace.
    pub dock_place_outer_left: &'static str,
    /// Keyboard move of a panel: the right edge of the workspace.
    pub dock_place_outer_right: &'static str,
    /// Keyboard move of a panel: the top edge of the workspace.
    pub dock_place_outer_top: &'static str,
    /// Keyboard move of a panel: the bottom edge of the workspace.
    pub dock_place_outer_bottom: &'static str,
    /// Keyboard move of a panel: a workspace with no panels.
    pub dock_place_empty: &'static str,
    /// Keyboard move of a panel: a floating window in the workspace.
    pub dock_place_float: &'static str,
    /// Keyboard move of a panel: a window of its own.
    pub dock_place_new_window: &'static str,
    /// Announced when a panel moves into a floating window; `{0}` is its title.
    pub panel_floated_template: &'static str,
    /// Announced when a panel moves into a window of its own; `{0}` is its title.
    pub panel_torn_off_template: &'static str,
}

/// One text is enough to tell which table it is. Printing every field took
/// 15 KB of code in each crate that prints something holding a table.
impl std::fmt::Debug for UiStrings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiStrings")
            .field("dialog", &self.dialog)
            .finish_non_exhaustive()
    }
}

impl UiStrings {
    /// Locale table.
    pub fn of(locale: Locale) -> &'static UiStrings {
        match locale {
            Locale::PtBr => &PT_BR,
            Locale::EnUs => &EN_US,
            Locale::EsEs => &ES_ES,
            Locale::DeDe => &DE_DE,
            Locale::FrFr => &FR_FR,
            Locale::JaJp => &JA_JP,
        }
    }

    /// Whether a count of `n` takes the singular forms (`*_one`)
    /// in this locale ([`UiStrings::plural_rule`]). The integer part
    /// decides, so 1.5 days is singular in French and plural elsewhere.
    pub fn is_singular(&self, n: f64) -> bool {
        if !n.is_finite() {
            return false;
        }
        match self.plural_rule {
            "zero-one" => (0.0..2.0).contains(&n.abs().trunc()),
            _ => n == 1.0,
        }
    }

    /// The table of `locale` for data exports (a chart's CSV): the
    /// same texts, with machine-readable dates, ISO 8601
    /// (`yyyy-mm-dd hh:mm`), the same in every locale. They were dd/mm/yyyy
    /// whatever the locale.
    pub fn of_export(locale: Locale) -> &'static UiStrings {
        match locale {
            Locale::PtBr => &PT_BR_EXPORT,
            Locale::EnUs => &EN_US_EXPORT,
            Locale::EsEs => &ES_ES_EXPORT,
            Locale::DeDe => &DE_DE_EXPORT,
            Locale::FrFr => &FR_FR_EXPORT,
            Locale::JaJp => &JA_JP_EXPORT,
        }
    }

    /// Theme locale table.
    pub fn of_theme(theme: &crate::core::theme::ThemeManager) -> &'static UiStrings {
        Self::of(Locale::of_theme(theme))
    }

    /// All fields as (name, text). Destructuring without `..` makes the
    /// compiler require that a new field also enter this list.
    #[cfg(test)]
    fn all(&self) -> Vec<(&'static str, &'static str)> {
        let Self {
            dialog,
            fullscreen_view,
            file_drop_here,
            file_drop_rejected,
            grid_no_rows,
            grid_select_all_page,
            grid_select_row,
            grid_filter_menu_item,
            grid_clear_filter_item,
            grid_pin_left,
            grid_pin_right,
            grid_unpin,
            grid_ungroup,
            grid_group_column,
            grid_hide_column,
            grid_show_all_columns,
            grid_export_csv_item,
            grid_export_xlsx_item,
            grid_export_xlsx_dialog_title,
            grid_xlsx_filter_name,
            grid_view_table,
            grid_view_cards,
            grid_sort_menu,
            grid_export_dialog_title,
            grid_csv_filter_name,
            grid_export_failed,
            grid_export_saved_template,
            grid_all_columns_visible,
            grid_column_visibility_template,
            grid_verb_hidden,
            grid_verb_visible,
            grid_column_moved_template,
            grid_pinned_left_template,
            grid_pinned_right_template,
            grid_unpinned_template,
            grid_column_width_template,
            grid_cells_selected_template,
            grid_edit_cancelled,
            grid_undo_template,
            grid_redo_template,
            grid_copied_template,
            grid_pasted_template,
            grid_paste_rejected_template,
            grid_filled_template,
            grid_editing_template,
            grid_error_in_column_template,
            grid_value_changed_template,
            grid_cell_announce_template,
            grid_group_count_template,
            grid_no_grouping,
            grid_group_expanded,
            grid_group_collapsed,
            grid_total_label,
            grid_footer_summary_template,
            grid_footer_label_template,
            grid_filtered_description,
            grid_empty_cell_marker,
            grid_cell_label_template,
            grid_row_missing,
            grid_read_only,
            grid_unknown_column_template,
            grid_sort_none,
            grid_sort_asc_template,
            grid_sort_desc_template,
            tree_node_moved_template,
            grid_row_moved_template,
            grid_filter_label_template,
            grid_column_options_template,
            grid_filter_field_template,
            grid_filter_value,
            grid_filter_from,
            grid_filter_to,
            grid_filter_compare_label,
            contains,
            equals,
            grid_filter_apply,
            clear,
            min_label,
            max_label,
            grid_bool_yes,
            grid_bool_no,
            aggregate_sum,
            aggregate_avg,
            aggregate_count,
            cell_invalid_number,
            cell_invalid_integer,
            cell_invalid_date,
            cell_value_outside_list,
            cell_bool_hint,
            paginator_rows_per_page,
            of_word,
            row_one,
            row_other,
            paginator_first_page,
            paginator_previous_page,
            paginator_next_page,
            paginator_last_page,
            paginator_navigation,
            paginator_range_template,
            paginator_zero_template,
            grid_count_filtered_template,
            grid_row_count_template,
            chip_removable_template,
            carousel_label,
            carousel_prev_item,
            carousel_next_item,
            avatar_more_hidden_template,
            badge_new,
            command_overlap_template,
            palette_placeholder,
            palette_empty,
            palette_title,
            palette_label,
            command_field_label,
            default_section,
            recents_section,
            loading_suggestions,
            autocomplete_no_results,
            suggestions_list,
            back,
            clear_text,
            hide_password,
            show_password,
            field_required,
            field_invalid_email,
            select_placeholder,
            no_selection,
            select_selected_template,
            select_filter_placeholder,
            edit_template,
            edit_text_field,
            strength_empty,
            strength_weak,
            strength_medium,
            strength_strong,
            password_strength_label,
            otp_default_label,
            otp_digit_template,
            increase,
            decrease,
            image_enter_hint,
            image_unavailable_template,
            animation_unavailable_template,
            image_preview_template,
            image_preview_default,
            image_keys_help,
            image_zoom_template,
            close_alert,
            copy_action,
            select_all_action,
            copied_notice,
            kbd_plus,
            kbd_control,
            kbd_shift,
            kbd_command,
            kbd_option,
            status_bar_label,
            settings_search,
            settings_no_results,
            settings_reset_all,
            settings_reset_one,
            settings_label,
            quiz_next,
            quiz_finish,
            quiz_step_template,
            quiz_summary,
            quiz_min_choices_template,
            quiz_max_choices_template,
            title_bar_label,
            diff_label,
            diff_added_line,
            diff_removed_line,
            diff_blank_line,
            dock_splitter,
            diff_unchanged_template,
            diff_next_change,
            diff_previous_change,
            diff_side_by_side,
            diff_inline,
            chat_messages_label,
            chat_new_messages_template,
            chat_unread,
            chat_typing_template,
            chat_today,
            chat_yesterday,
            chat_sending,
            chat_sent,
            chat_read,
            chat_failed,
            chat_retry,
            chat_reply,
            chat_reaction_template,
            attachment_open,
            attachment_download,
            attachment_cancel,
            attachment_remove,
            size_unit_b,
            size_unit_kb,
            size_unit_mb,
            size_unit_gb,
            size_unit_tb,
            dictation_start,
            dictation_stop,
            dictation_listening,
            dictation_denied,
            dictation_unsupported,
            dictation_error,
            failure_title,
            reload,
            confirm,
            cancel,
            select_period,
            date_range_placeholder,
            drop_zone_text,
            close,
            restore,
            maximize,
            minimize,
            sheet_handle,
            sheet_side_panel,
            sheet_bottom_panel,
            breadcrumb_nav,
            show_hidden_items,
            more_options,
            back_to_top,
            scroll_area,
            navigation,
            none_value,
            menu,
            navigation_menu,
            mega_menu,
            menubar_label,
            tree_default_label,
            timeline_label,
            meter_group_label,
            editor_label,
            loading,
            progress_label,
            percent_template,
            indeterminate,
            running,
            done,
            paused,
            stepper_pending,
            stepper_current,
            stepper_error,
            remove_template,
            splitter_template,
            panel_docked_template,
            color_picker_label,
            color_picker_title,
            time_picker_title,
            time_label,
            date_hint_day,
            date_hint_month,
            date_hint_year,
            date_before_min,
            date_after_max,
            date_unavailable,
            time_before_min,
            time_after_max,
            time_off_step,
            date_format_invalid,
            segmented_count_template,
            select_index_template,
            date_input_mode,
            date_calendar_mode,
            progress_status_template,
            progress_indeterminate_value,
            motion_ripple_status_template,
            motion_status_template,
            motion_reduced_motion,
            palette_count_one,
            palette_count_other,
            autocomplete_results_one,
            autocomplete_results_other,
            time_picker_select_hours,
            time_picker_select_minutes,
            time_picker_hour,
            time_picker_minute,
            time_picker_period,
            color_picker_hue,
            color_picker_chroma,
            color_picker_hex,
            color_picker_tone,
            color_picker_open,
            color_picker_saturation,
            color_picker_brightness,
            color_picker_opacity,
            color_picker_presets,
            color_picker_recent,
            grid_clipboard_failed,
            grid_filter_search,
            service_clipboard_template,
            service_file_dialog_template,
            service_open_url_template,
            service_unsupported_template,
            service_io_template,
            codec_line_template,
            codec_unknown_header,
            codec_missing_field,
            codec_invalid_escape,
            codec_invalid_number,
            codec_invalid_date,
            codec_invalid_width,
            codec_invalid_pin,
            codec_invalid_hidden,
            codec_invalid_direction,
            codec_invalid_comparison,
            codec_unknown_filter,
            codec_unknown_line,
            command_duplicate_template,
            command_conflict_template,
            persistence_idle,
            persistence_queued,
            persistence_saving,
            persistence_loading,
            persistence_saved,
            persistence_restored,
            persistence_cancelled,
            persistence_error_template,
            persistence_retry,
            persistence_factory_layout,
            persistence_factory_restored,
            persistence_problem_folder_template,
            persistence_problem_permission_template,
            persistence_problem_disk_template,
            persistence_problem_no_saved,
            persistence_problem_version,
            persistence_problem_corrupted,
            persistence_problem_hint,
            restore_factory_template,
            restore_removes_live_template,
            restore_interaction,
            restore_invalid_template,
            restore_unavailable_template,
            dock_move_workspace_missing_template,
            dock_move_target_inside_source,
            dock_move_already_in_target_template,
            dock_move_metadata_missing_template,
            dock_move_not_in_source_template,
            dock_move_source_template,
            dock_move_destination_template,
            dock_persistence_invalid_name,
            dock_persistence_data_dir_unavailable,
            dock_persistence_storage_template,
            dock_persistence_already_attached,
            dock_persistence_controller_in_use,
            dock_persistence_worker_shutting_down,
            dock_history_already_attached,
            dock_history_controller_in_use,
            panel_factory_registered_template,
            panel_factory_missing_template,
            panel_factory_identity_template,
            grid_export_dialog_template,
            grid_export_write_template,
            rating_value_template,
            rich_text_label,
            link_open_hint,
            tab_menu_close,
            tab_menu_close_others,
            tab_menu_close_right,
            tab_bar_label,
            drag_handle_template,
            drag_handle_label_template,
            markdown_label,
            markdown_editor_label,
            markdown_preview_label,
            md_bold,
            md_italic,
            md_heading,
            md_bullet_list,
            md_numbered_list,
            md_link,
            md_code,
            md_quote,
            md_strikethrough,
            md_task_list,
            md_horizontal_rule,
            md_table,
            md_undo,
            md_redo,
            md_show_preview,
            md_show_source,
            md_alert_note,
            md_alert_tip,
            md_alert_important,
            md_alert_warning,
            md_alert_caution,
            md_copy_code,
            md_copy_code_nth_template,
            md_code_copied,
            tab_close_template,
            tab_modified,
            document_editor_label,
            doc_raw_block,
            doc_code_block,
            doc_code_block_template,
            doc_code_tab_hint,
            doc_table,
            doc_table_hint,
            doc_underline,
            find_label,
            replace_label,
            replace_one,
            replace_all_label,
            find_next,
            find_previous,
            match_case,
            whole_word,
            find_matches,
            find_no_matches,
            find_close,
            security_settings_title,
            security_profile_label,
            security_profile_off,
            security_profile_standard,
            security_profile_strict,
            security_profile_custom,
            security_locked_by_admin,
            security_attempts_label,
            security_max_attempts,
            security_locked_out,
            security_attempts_left,
            security_idle_lock_label,
            security_idle_minutes,
            security_unlock_title,
            security_unlock_action,
            security_clipboard_clear,
            security_capture_protection,
            security_audit_label,
            security_mcp_allowed,
            security_rate_limited,
            security_copy_blocked,
            webview_label,
            webview_loading,
            webview_unavailable,
            webview_runtime_missing,
            webview_blocked,
            mcp_confirm_title,
            mcp_confirm_body,
            mcp_allow,
            mcp_deny,
            bezier_handle_template,
            bezier_value_template,
            gpu_failure_title,
            gpu_failure_body,
            gpu_failure_retry,
            web_no_webgpu,
            web_gpu_failed,
            web_panic,
            web_notice_reload,
            route_not_found_title,
            route_not_found_body,
            route_not_found_action,
            chart_line,
            chart_area,
            chart_bar,
            chart_scatter,
            chart_pie,
            chart_donut,
            chart_combo,
            chart_combo_full,
            chart_bar_h,
            chart_bar_h_stacked,
            chart_bar_h_percent,
            chart_bar_stacked,
            chart_bar_percent,
            chart_area_stacked,
            chart_area_percent,
            chart_bubble,
            chart_line_step,
            chart_line_smooth,
            chart_summary_pie,
            chart_summary_slice,
            chart_summary,
            chart_series_one,
            chart_series_many,
            chart_series_range,
            chart_series_last,
            chart_more,
            chart_zoom,
            chart_data_table,
            chart_legend,
            chart_bubble_size,
            chart_value,
            plot_no_data,
            plot_item,
            plot_group,
            treemap_name,
            treemap_summary,
            treemap_in_groups,
            treemap_largest,
            sankey_name,
            sankey_ignored,
            sankey_node_or_link,
            sankey_inflow,
            sankey_outflow,
            sankey_node,
            sankey_summary,
            sankey_ignored_links,
            sankey_largest,
            gantt_name,
            gantt_task,
            gantt_start,
            gantt_end,
            gantt_days,
            gantt_done,
            gantt_depends,
            gantt_no_date,
            gantt_milestone,
            gantt_span,
            gantt_done_part,
            gantt_depends_part,
            gantt_summary,
            candlestick_name,
            candlestick_up,
            candlestick_down,
            candlestick_period,
            candlestick_open,
            candlestick_high,
            candlestick_low,
            candlestick_close,
            candlestick_item,
            candlestick_empty,
            candlestick_summary,
            boxplot_name,
            boxplot_min,
            boxplot_low_whisker,
            boxplot_q1,
            boxplot_median,
            boxplot_q3,
            boxplot_high_whisker,
            boxplot_max,
            boxplot_outliers,
            boxplot_item,
            boxplot_summary,
            boxplot_more,
            radar_name,
            radar_axis,
            radar_summary,
            radar_best,
            histogram_name,
            histogram_interval,
            histogram_count,
            histogram_summary,
            histogram_span,
            histogram_mode,
            heatmap_name,
            heatmap_column,
            heatmap_summary,
            heatmap_largest,
            funnel_name,
            funnel_stage,
            funnel_of_first,
            funnel_of_previous,
            funnel_item,
            funnel_summary,
            funnel_more,
            gauge_name,
            gauge_value_or_start,
            gauge_max_or_end,
            gauge_item,
            gauge_range,
            gauge_summary,
            gauge_band,
            gauge_thresholds,
            sparkline_name,
            sparkline_index,
            sparkline_empty,
            sparkline_steady,
            sparkline_rising,
            sparkline_falling,
            sparkline_summary,
            chart_legend_more,
            chart_date_time,
            chart_date_day,
            chart_date_month,
            chart_summary_pie_one,
            chart_summary_one,
            chart_more_one,
            chart_legend_more_one,
            treemap_summary_one,
            treemap_in_groups_one,
            sankey_ignored_links_one,
            gantt_span_one,
            boxplot_item_one,
            boxplot_summary_one,
            boxplot_more_one,
            funnel_summary_one,
            funnel_more_one,
            sparkline_summary_one,
            sankey_summary_parts,
            sankey_nodes_one,
            sankey_nodes_other,
            sankey_columns_one,
            sankey_columns_other,
            sankey_links_one,
            sankey_links_other,
            gantt_summary_parts,
            gantt_tasks_one,
            gantt_tasks_other,
            gantt_milestones_one,
            gantt_milestones_other,
            gantt_dependencies_one,
            gantt_dependencies_other,
            candlestick_summary_parts,
            candlestick_periods_one,
            candlestick_periods_other,
            candlestick_rising_one,
            candlestick_rising_other,
            candlestick_falling_one,
            candlestick_falling_other,
            radar_summary_parts,
            radar_axes_one,
            radar_axes_other,
            radar_series_one,
            radar_series_other,
            histogram_summary_parts,
            histogram_values_one,
            histogram_values_other,
            histogram_bins_one,
            histogram_bins_other,
            heatmap_summary_parts,
            heatmap_rows_one,
            heatmap_rows_other,
            heatmap_columns_one,
            heatmap_columns_other,
            drag_source_hint,
            drag_picked_up_template,
            drag_over_target_template,
            drag_dropped_template,
            drag_cancelled_template,
            drag_item,
            plural_rule,
            tab_menu_move,
            dock_place_tab_template,
            dock_place_left_template,
            dock_place_right_template,
            dock_place_above_template,
            dock_place_below_template,
            dock_place_outer_left,
            dock_place_outer_right,
            dock_place_outer_top,
            dock_place_outer_bottom,
            dock_place_empty,
            dock_place_float,
            dock_place_new_window,
            panel_floated_template,
            panel_torn_off_template,
        } = *self;
        vec![
            ("dialog", dialog),
            ("fullscreen_view", fullscreen_view),
            ("file_drop_here", file_drop_here),
            ("file_drop_rejected", file_drop_rejected),
            ("grid_no_rows", grid_no_rows),
            ("grid_select_all_page", grid_select_all_page),
            ("grid_select_row", grid_select_row),
            ("grid_filter_menu_item", grid_filter_menu_item),
            ("grid_clear_filter_item", grid_clear_filter_item),
            ("grid_pin_left", grid_pin_left),
            ("grid_pin_right", grid_pin_right),
            ("grid_unpin", grid_unpin),
            ("grid_ungroup", grid_ungroup),
            ("grid_group_column", grid_group_column),
            ("grid_hide_column", grid_hide_column),
            ("grid_show_all_columns", grid_show_all_columns),
            ("grid_export_csv_item", grid_export_csv_item),
            ("grid_export_xlsx_item", grid_export_xlsx_item),
            (
                "grid_export_xlsx_dialog_title",
                grid_export_xlsx_dialog_title,
            ),
            ("grid_xlsx_filter_name", grid_xlsx_filter_name),
            ("grid_view_table", grid_view_table),
            ("grid_view_cards", grid_view_cards),
            ("grid_sort_menu", grid_sort_menu),
            ("grid_export_dialog_title", grid_export_dialog_title),
            ("grid_csv_filter_name", grid_csv_filter_name),
            ("grid_export_failed", grid_export_failed),
            ("grid_export_saved_template", grid_export_saved_template),
            ("grid_all_columns_visible", grid_all_columns_visible),
            (
                "grid_column_visibility_template",
                grid_column_visibility_template,
            ),
            ("grid_verb_hidden", grid_verb_hidden),
            ("grid_verb_visible", grid_verb_visible),
            ("grid_column_moved_template", grid_column_moved_template),
            ("grid_pinned_left_template", grid_pinned_left_template),
            ("grid_pinned_right_template", grid_pinned_right_template),
            ("grid_unpinned_template", grid_unpinned_template),
            ("grid_column_width_template", grid_column_width_template),
            ("grid_cells_selected_template", grid_cells_selected_template),
            ("grid_edit_cancelled", grid_edit_cancelled),
            ("grid_undo_template", grid_undo_template),
            ("grid_redo_template", grid_redo_template),
            ("grid_copied_template", grid_copied_template),
            ("grid_pasted_template", grid_pasted_template),
            ("grid_paste_rejected_template", grid_paste_rejected_template),
            ("grid_filled_template", grid_filled_template),
            ("grid_editing_template", grid_editing_template),
            (
                "grid_error_in_column_template",
                grid_error_in_column_template,
            ),
            ("grid_value_changed_template", grid_value_changed_template),
            ("grid_cell_announce_template", grid_cell_announce_template),
            ("grid_group_count_template", grid_group_count_template),
            ("grid_no_grouping", grid_no_grouping),
            ("grid_group_expanded", grid_group_expanded),
            ("grid_group_collapsed", grid_group_collapsed),
            ("grid_total_label", grid_total_label),
            ("grid_footer_summary_template", grid_footer_summary_template),
            ("grid_footer_label_template", grid_footer_label_template),
            ("grid_filtered_description", grid_filtered_description),
            ("grid_empty_cell_marker", grid_empty_cell_marker),
            ("grid_cell_label_template", grid_cell_label_template),
            ("grid_row_missing", grid_row_missing),
            ("grid_read_only", grid_read_only),
            ("grid_unknown_column_template", grid_unknown_column_template),
            ("grid_sort_none", grid_sort_none),
            ("grid_sort_asc_template", grid_sort_asc_template),
            ("grid_sort_desc_template", grid_sort_desc_template),
            ("tree_node_moved_template", tree_node_moved_template),
            ("grid_row_moved_template", grid_row_moved_template),
            ("grid_filter_label_template", grid_filter_label_template),
            ("grid_column_options_template", grid_column_options_template),
            ("grid_filter_field_template", grid_filter_field_template),
            ("grid_filter_value", grid_filter_value),
            ("grid_filter_from", grid_filter_from),
            ("grid_filter_to", grid_filter_to),
            ("grid_filter_compare_label", grid_filter_compare_label),
            ("contains", contains),
            ("equals", equals),
            ("grid_filter_apply", grid_filter_apply),
            ("clear", clear),
            ("min_label", min_label),
            ("max_label", max_label),
            ("grid_bool_yes", grid_bool_yes),
            ("grid_bool_no", grid_bool_no),
            ("aggregate_sum", aggregate_sum),
            ("aggregate_avg", aggregate_avg),
            ("aggregate_count", aggregate_count),
            ("cell_invalid_number", cell_invalid_number),
            ("cell_invalid_integer", cell_invalid_integer),
            ("cell_invalid_date", cell_invalid_date),
            ("cell_value_outside_list", cell_value_outside_list),
            ("cell_bool_hint", cell_bool_hint),
            ("paginator_rows_per_page", paginator_rows_per_page),
            ("of_word", of_word),
            ("row_one", row_one),
            ("row_other", row_other),
            ("paginator_first_page", paginator_first_page),
            ("paginator_previous_page", paginator_previous_page),
            ("paginator_next_page", paginator_next_page),
            ("paginator_last_page", paginator_last_page),
            ("paginator_navigation", paginator_navigation),
            ("paginator_range_template", paginator_range_template),
            ("paginator_zero_template", paginator_zero_template),
            ("grid_count_filtered_template", grid_count_filtered_template),
            ("grid_row_count_template", grid_row_count_template),
            ("chip_removable_template", chip_removable_template),
            ("carousel_label", carousel_label),
            ("carousel_prev_item", carousel_prev_item),
            ("carousel_next_item", carousel_next_item),
            ("avatar_more_hidden_template", avatar_more_hidden_template),
            ("badge_new", badge_new),
            ("command_overlap_template", command_overlap_template),
            ("palette_placeholder", palette_placeholder),
            ("palette_empty", palette_empty),
            ("palette_title", palette_title),
            ("palette_label", palette_label),
            ("command_field_label", command_field_label),
            ("default_section", default_section),
            ("recents_section", recents_section),
            ("loading_suggestions", loading_suggestions),
            ("autocomplete_no_results", autocomplete_no_results),
            ("suggestions_list", suggestions_list),
            ("back", back),
            ("clear_text", clear_text),
            ("hide_password", hide_password),
            ("show_password", show_password),
            ("field_required", field_required),
            ("field_invalid_email", field_invalid_email),
            ("select_placeholder", select_placeholder),
            ("no_selection", no_selection),
            ("select_selected_template", select_selected_template),
            ("select_filter_placeholder", select_filter_placeholder),
            ("edit_template", edit_template),
            ("edit_text_field", edit_text_field),
            ("strength_empty", strength_empty),
            ("strength_weak", strength_weak),
            ("strength_medium", strength_medium),
            ("strength_strong", strength_strong),
            ("password_strength_label", password_strength_label),
            ("otp_default_label", otp_default_label),
            ("otp_digit_template", otp_digit_template),
            ("increase", increase),
            ("decrease", decrease),
            ("image_enter_hint", image_enter_hint),
            ("image_unavailable_template", image_unavailable_template),
            (
                "animation_unavailable_template",
                animation_unavailable_template,
            ),
            ("image_preview_template", image_preview_template),
            ("image_preview_default", image_preview_default),
            ("image_keys_help", image_keys_help),
            ("image_zoom_template", image_zoom_template),
            ("close_alert", close_alert),
            ("copy_action", copy_action),
            ("select_all_action", select_all_action),
            ("copied_notice", copied_notice),
            ("kbd_plus", kbd_plus),
            ("kbd_control", kbd_control),
            ("kbd_shift", kbd_shift),
            ("kbd_command", kbd_command),
            ("kbd_option", kbd_option),
            ("status_bar_label", status_bar_label),
            ("settings_search", settings_search),
            ("settings_no_results", settings_no_results),
            ("settings_reset_all", settings_reset_all),
            ("settings_reset_one", settings_reset_one),
            ("settings_label", settings_label),
            ("quiz_next", quiz_next),
            ("quiz_finish", quiz_finish),
            ("quiz_step_template", quiz_step_template),
            ("quiz_summary", quiz_summary),
            ("quiz_min_choices_template", quiz_min_choices_template),
            ("quiz_max_choices_template", quiz_max_choices_template),
            ("title_bar_label", title_bar_label),
            ("diff_label", diff_label),
            ("diff_added_line", diff_added_line),
            ("diff_removed_line", diff_removed_line),
            ("diff_blank_line", diff_blank_line),
            ("dock_splitter", dock_splitter),
            ("diff_unchanged_template", diff_unchanged_template),
            ("diff_next_change", diff_next_change),
            ("diff_previous_change", diff_previous_change),
            ("diff_side_by_side", diff_side_by_side),
            ("diff_inline", diff_inline),
            ("chat_messages_label", chat_messages_label),
            ("chat_new_messages_template", chat_new_messages_template),
            ("chat_unread", chat_unread),
            ("chat_typing_template", chat_typing_template),
            ("chat_today", chat_today),
            ("chat_yesterday", chat_yesterday),
            ("chat_sending", chat_sending),
            ("chat_sent", chat_sent),
            ("chat_read", chat_read),
            ("chat_failed", chat_failed),
            ("chat_retry", chat_retry),
            ("chat_reply", chat_reply),
            ("chat_reaction_template", chat_reaction_template),
            ("attachment_open", attachment_open),
            ("attachment_download", attachment_download),
            ("attachment_cancel", attachment_cancel),
            ("attachment_remove", attachment_remove),
            ("size_unit_b", size_unit_b),
            ("size_unit_kb", size_unit_kb),
            ("size_unit_mb", size_unit_mb),
            ("size_unit_gb", size_unit_gb),
            ("size_unit_tb", size_unit_tb),
            ("dictation_start", dictation_start),
            ("dictation_stop", dictation_stop),
            ("dictation_listening", dictation_listening),
            ("dictation_denied", dictation_denied),
            ("dictation_unsupported", dictation_unsupported),
            ("dictation_error", dictation_error),
            ("failure_title", failure_title),
            ("reload", reload),
            ("confirm", confirm),
            ("cancel", cancel),
            ("select_period", select_period),
            ("date_range_placeholder", date_range_placeholder),
            ("drop_zone_text", drop_zone_text),
            ("close", close),
            ("restore", restore),
            ("maximize", maximize),
            ("minimize", minimize),
            ("sheet_handle", sheet_handle),
            ("sheet_side_panel", sheet_side_panel),
            ("sheet_bottom_panel", sheet_bottom_panel),
            ("breadcrumb_nav", breadcrumb_nav),
            ("show_hidden_items", show_hidden_items),
            ("more_options", more_options),
            ("back_to_top", back_to_top),
            ("scroll_area", scroll_area),
            ("navigation", navigation),
            ("none_value", none_value),
            ("menu", menu),
            ("navigation_menu", navigation_menu),
            ("mega_menu", mega_menu),
            ("menubar_label", menubar_label),
            ("tree_default_label", tree_default_label),
            ("timeline_label", timeline_label),
            ("meter_group_label", meter_group_label),
            ("editor_label", editor_label),
            ("loading", loading),
            ("progress_label", progress_label),
            ("percent_template", percent_template),
            ("indeterminate", indeterminate),
            ("running", running),
            ("done", done),
            ("paused", paused),
            ("stepper_pending", stepper_pending),
            ("stepper_current", stepper_current),
            ("stepper_error", stepper_error),
            ("remove_template", remove_template),
            ("splitter_template", splitter_template),
            ("panel_docked_template", panel_docked_template),
            ("color_picker_label", color_picker_label),
            ("color_picker_title", color_picker_title),
            ("time_picker_title", time_picker_title),
            ("time_label", time_label),
            ("date_hint_day", date_hint_day),
            ("date_hint_month", date_hint_month),
            ("date_hint_year", date_hint_year),
            ("date_before_min", date_before_min),
            ("date_after_max", date_after_max),
            ("date_unavailable", date_unavailable),
            ("time_before_min", time_before_min),
            ("time_after_max", time_after_max),
            ("time_off_step", time_off_step),
            ("date_format_invalid", date_format_invalid),
            ("segmented_count_template", segmented_count_template),
            ("select_index_template", select_index_template),
            ("date_input_mode", date_input_mode),
            ("date_calendar_mode", date_calendar_mode),
            ("progress_status_template", progress_status_template),
            ("progress_indeterminate_value", progress_indeterminate_value),
            (
                "motion_ripple_status_template",
                motion_ripple_status_template,
            ),
            ("motion_status_template", motion_status_template),
            ("motion_reduced_motion", motion_reduced_motion),
            ("palette_count_one", palette_count_one),
            ("palette_count_other", palette_count_other),
            ("autocomplete_results_one", autocomplete_results_one),
            ("autocomplete_results_other", autocomplete_results_other),
            ("time_picker_select_hours", time_picker_select_hours),
            ("time_picker_select_minutes", time_picker_select_minutes),
            ("time_picker_hour", time_picker_hour),
            ("time_picker_minute", time_picker_minute),
            ("time_picker_period", time_picker_period),
            ("color_picker_hue", color_picker_hue),
            ("color_picker_chroma", color_picker_chroma),
            ("color_picker_hex", color_picker_hex),
            ("color_picker_tone", color_picker_tone),
            ("color_picker_open", color_picker_open),
            ("color_picker_saturation", color_picker_saturation),
            ("color_picker_brightness", color_picker_brightness),
            ("color_picker_opacity", color_picker_opacity),
            ("color_picker_presets", color_picker_presets),
            ("color_picker_recent", color_picker_recent),
            ("grid_clipboard_failed", grid_clipboard_failed),
            ("grid_filter_search", grid_filter_search),
            ("service_clipboard_template", service_clipboard_template),
            ("service_file_dialog_template", service_file_dialog_template),
            ("service_open_url_template", service_open_url_template),
            ("service_unsupported_template", service_unsupported_template),
            ("service_io_template", service_io_template),
            ("codec_line_template", codec_line_template),
            ("codec_unknown_header", codec_unknown_header),
            ("codec_missing_field", codec_missing_field),
            ("codec_invalid_escape", codec_invalid_escape),
            ("codec_invalid_number", codec_invalid_number),
            ("codec_invalid_date", codec_invalid_date),
            ("codec_invalid_width", codec_invalid_width),
            ("codec_invalid_pin", codec_invalid_pin),
            ("codec_invalid_hidden", codec_invalid_hidden),
            ("codec_invalid_direction", codec_invalid_direction),
            ("codec_invalid_comparison", codec_invalid_comparison),
            ("codec_unknown_filter", codec_unknown_filter),
            ("codec_unknown_line", codec_unknown_line),
            ("command_duplicate_template", command_duplicate_template),
            ("command_conflict_template", command_conflict_template),
            ("persistence_idle", persistence_idle),
            ("persistence_queued", persistence_queued),
            ("persistence_saving", persistence_saving),
            ("persistence_loading", persistence_loading),
            ("persistence_saved", persistence_saved),
            ("persistence_restored", persistence_restored),
            ("persistence_cancelled", persistence_cancelled),
            ("persistence_error_template", persistence_error_template),
            ("persistence_retry", persistence_retry),
            ("persistence_factory_layout", persistence_factory_layout),
            ("persistence_factory_restored", persistence_factory_restored),
            (
                "persistence_problem_folder_template",
                persistence_problem_folder_template,
            ),
            (
                "persistence_problem_permission_template",
                persistence_problem_permission_template,
            ),
            (
                "persistence_problem_disk_template",
                persistence_problem_disk_template,
            ),
            ("persistence_problem_no_saved", persistence_problem_no_saved),
            ("persistence_problem_version", persistence_problem_version),
            (
                "persistence_problem_corrupted",
                persistence_problem_corrupted,
            ),
            ("persistence_problem_hint", persistence_problem_hint),
            ("restore_factory_template", restore_factory_template),
            (
                "restore_removes_live_template",
                restore_removes_live_template,
            ),
            ("restore_interaction", restore_interaction),
            ("restore_invalid_template", restore_invalid_template),
            ("restore_unavailable_template", restore_unavailable_template),
            (
                "dock_move_workspace_missing_template",
                dock_move_workspace_missing_template,
            ),
            (
                "dock_move_target_inside_source",
                dock_move_target_inside_source,
            ),
            (
                "dock_move_already_in_target_template",
                dock_move_already_in_target_template,
            ),
            (
                "dock_move_metadata_missing_template",
                dock_move_metadata_missing_template,
            ),
            (
                "dock_move_not_in_source_template",
                dock_move_not_in_source_template,
            ),
            ("dock_move_source_template", dock_move_source_template),
            (
                "dock_move_destination_template",
                dock_move_destination_template,
            ),
            (
                "dock_persistence_invalid_name",
                dock_persistence_invalid_name,
            ),
            (
                "dock_persistence_data_dir_unavailable",
                dock_persistence_data_dir_unavailable,
            ),
            (
                "dock_persistence_storage_template",
                dock_persistence_storage_template,
            ),
            (
                "dock_persistence_already_attached",
                dock_persistence_already_attached,
            ),
            (
                "dock_persistence_controller_in_use",
                dock_persistence_controller_in_use,
            ),
            (
                "dock_persistence_worker_shutting_down",
                dock_persistence_worker_shutting_down,
            ),
            (
                "dock_history_already_attached",
                dock_history_already_attached,
            ),
            (
                "dock_history_controller_in_use",
                dock_history_controller_in_use,
            ),
            (
                "panel_factory_registered_template",
                panel_factory_registered_template,
            ),
            (
                "panel_factory_missing_template",
                panel_factory_missing_template,
            ),
            (
                "panel_factory_identity_template",
                panel_factory_identity_template,
            ),
            ("grid_export_dialog_template", grid_export_dialog_template),
            ("grid_export_write_template", grid_export_write_template),
            ("rating_value_template", rating_value_template),
            ("rich_text_label", rich_text_label),
            ("link_open_hint", link_open_hint),
            ("tab_menu_close", tab_menu_close),
            ("tab_menu_close_others", tab_menu_close_others),
            ("tab_menu_close_right", tab_menu_close_right),
            ("tab_bar_label", tab_bar_label),
            ("drag_handle_template", drag_handle_template),
            ("drag_handle_label_template", drag_handle_label_template),
            ("markdown_label", markdown_label),
            ("markdown_editor_label", markdown_editor_label),
            ("markdown_preview_label", markdown_preview_label),
            ("md_bold", md_bold),
            ("md_italic", md_italic),
            ("md_heading", md_heading),
            ("md_bullet_list", md_bullet_list),
            ("md_numbered_list", md_numbered_list),
            ("md_link", md_link),
            ("md_code", md_code),
            ("md_quote", md_quote),
            ("md_strikethrough", md_strikethrough),
            ("md_task_list", md_task_list),
            ("md_horizontal_rule", md_horizontal_rule),
            ("md_table", md_table),
            ("md_undo", md_undo),
            ("md_redo", md_redo),
            ("md_show_preview", md_show_preview),
            ("md_show_source", md_show_source),
            ("md_alert_note", md_alert_note),
            ("md_alert_tip", md_alert_tip),
            ("md_alert_important", md_alert_important),
            ("md_alert_warning", md_alert_warning),
            ("md_alert_caution", md_alert_caution),
            ("md_copy_code", md_copy_code),
            ("md_copy_code_nth_template", md_copy_code_nth_template),
            ("md_code_copied", md_code_copied),
            ("tab_close_template", tab_close_template),
            ("tab_modified", tab_modified),
            ("document_editor_label", document_editor_label),
            ("doc_raw_block", doc_raw_block),
            ("doc_code_block", doc_code_block),
            ("doc_code_block_template", doc_code_block_template),
            ("doc_code_tab_hint", doc_code_tab_hint),
            ("doc_table", doc_table),
            ("doc_table_hint", doc_table_hint),
            ("doc_underline", doc_underline),
            ("find_label", find_label),
            ("replace_label", replace_label),
            ("replace_one", replace_one),
            ("replace_all_label", replace_all_label),
            ("find_next", find_next),
            ("find_previous", find_previous),
            ("match_case", match_case),
            ("whole_word", whole_word),
            ("find_matches", find_matches),
            ("find_no_matches", find_no_matches),
            ("find_close", find_close),
            ("security_settings_title", security_settings_title),
            ("security_profile_label", security_profile_label),
            ("security_profile_off", security_profile_off),
            ("security_profile_standard", security_profile_standard),
            ("security_profile_strict", security_profile_strict),
            ("security_profile_custom", security_profile_custom),
            ("security_locked_by_admin", security_locked_by_admin),
            ("security_attempts_label", security_attempts_label),
            ("security_max_attempts", security_max_attempts),
            ("security_locked_out", security_locked_out),
            ("security_attempts_left", security_attempts_left),
            ("security_idle_lock_label", security_idle_lock_label),
            ("security_idle_minutes", security_idle_minutes),
            ("security_unlock_title", security_unlock_title),
            ("security_unlock_action", security_unlock_action),
            ("security_clipboard_clear", security_clipboard_clear),
            ("security_capture_protection", security_capture_protection),
            ("security_audit_label", security_audit_label),
            ("security_mcp_allowed", security_mcp_allowed),
            ("security_rate_limited", security_rate_limited),
            ("security_copy_blocked", security_copy_blocked),
            ("webview_label", webview_label),
            ("webview_loading", webview_loading),
            ("webview_unavailable", webview_unavailable),
            ("webview_runtime_missing", webview_runtime_missing),
            ("webview_blocked", webview_blocked),
            ("mcp_confirm_title", mcp_confirm_title),
            ("mcp_confirm_body", mcp_confirm_body),
            ("mcp_allow", mcp_allow),
            ("mcp_deny", mcp_deny),
            ("bezier_handle_template", bezier_handle_template),
            ("bezier_value_template", bezier_value_template),
            ("gpu_failure_title", gpu_failure_title),
            ("gpu_failure_body", gpu_failure_body),
            ("gpu_failure_retry", gpu_failure_retry),
            ("web_no_webgpu", web_no_webgpu),
            ("web_gpu_failed", web_gpu_failed),
            ("web_panic", web_panic),
            ("web_notice_reload", web_notice_reload),
            ("route_not_found_title", route_not_found_title),
            ("route_not_found_body", route_not_found_body),
            ("route_not_found_action", route_not_found_action),
            ("chart_line", chart_line),
            ("chart_area", chart_area),
            ("chart_bar", chart_bar),
            ("chart_scatter", chart_scatter),
            ("chart_pie", chart_pie),
            ("chart_donut", chart_donut),
            ("chart_combo", chart_combo),
            ("chart_combo_full", chart_combo_full),
            ("chart_bar_h", chart_bar_h),
            ("chart_bar_h_stacked", chart_bar_h_stacked),
            ("chart_bar_h_percent", chart_bar_h_percent),
            ("chart_bar_stacked", chart_bar_stacked),
            ("chart_bar_percent", chart_bar_percent),
            ("chart_area_stacked", chart_area_stacked),
            ("chart_area_percent", chart_area_percent),
            ("chart_bubble", chart_bubble),
            ("chart_line_step", chart_line_step),
            ("chart_line_smooth", chart_line_smooth),
            ("chart_summary_pie", chart_summary_pie),
            ("chart_summary_slice", chart_summary_slice),
            ("chart_summary", chart_summary),
            ("chart_series_one", chart_series_one),
            ("chart_series_many", chart_series_many),
            ("chart_series_range", chart_series_range),
            ("chart_series_last", chart_series_last),
            ("chart_more", chart_more),
            ("chart_zoom", chart_zoom),
            ("chart_data_table", chart_data_table),
            ("chart_legend", chart_legend),
            ("chart_bubble_size", chart_bubble_size),
            ("chart_value", chart_value),
            ("plot_no_data", plot_no_data),
            ("plot_item", plot_item),
            ("plot_group", plot_group),
            ("treemap_name", treemap_name),
            ("treemap_summary", treemap_summary),
            ("treemap_in_groups", treemap_in_groups),
            ("treemap_largest", treemap_largest),
            ("sankey_name", sankey_name),
            ("sankey_ignored", sankey_ignored),
            ("sankey_node_or_link", sankey_node_or_link),
            ("sankey_inflow", sankey_inflow),
            ("sankey_outflow", sankey_outflow),
            ("sankey_node", sankey_node),
            ("sankey_summary", sankey_summary),
            ("sankey_ignored_links", sankey_ignored_links),
            ("sankey_largest", sankey_largest),
            ("gantt_name", gantt_name),
            ("gantt_task", gantt_task),
            ("gantt_start", gantt_start),
            ("gantt_end", gantt_end),
            ("gantt_days", gantt_days),
            ("gantt_done", gantt_done),
            ("gantt_depends", gantt_depends),
            ("gantt_no_date", gantt_no_date),
            ("gantt_milestone", gantt_milestone),
            ("gantt_span", gantt_span),
            ("gantt_done_part", gantt_done_part),
            ("gantt_depends_part", gantt_depends_part),
            ("gantt_summary", gantt_summary),
            ("candlestick_name", candlestick_name),
            ("candlestick_up", candlestick_up),
            ("candlestick_down", candlestick_down),
            ("candlestick_period", candlestick_period),
            ("candlestick_open", candlestick_open),
            ("candlestick_high", candlestick_high),
            ("candlestick_low", candlestick_low),
            ("candlestick_close", candlestick_close),
            ("candlestick_item", candlestick_item),
            ("candlestick_empty", candlestick_empty),
            ("candlestick_summary", candlestick_summary),
            ("boxplot_name", boxplot_name),
            ("boxplot_min", boxplot_min),
            ("boxplot_low_whisker", boxplot_low_whisker),
            ("boxplot_q1", boxplot_q1),
            ("boxplot_median", boxplot_median),
            ("boxplot_q3", boxplot_q3),
            ("boxplot_high_whisker", boxplot_high_whisker),
            ("boxplot_max", boxplot_max),
            ("boxplot_outliers", boxplot_outliers),
            ("boxplot_item", boxplot_item),
            ("boxplot_summary", boxplot_summary),
            ("boxplot_more", boxplot_more),
            ("radar_name", radar_name),
            ("radar_axis", radar_axis),
            ("radar_summary", radar_summary),
            ("radar_best", radar_best),
            ("histogram_name", histogram_name),
            ("histogram_interval", histogram_interval),
            ("histogram_count", histogram_count),
            ("histogram_summary", histogram_summary),
            ("histogram_span", histogram_span),
            ("histogram_mode", histogram_mode),
            ("heatmap_name", heatmap_name),
            ("heatmap_column", heatmap_column),
            ("heatmap_summary", heatmap_summary),
            ("heatmap_largest", heatmap_largest),
            ("funnel_name", funnel_name),
            ("funnel_stage", funnel_stage),
            ("funnel_of_first", funnel_of_first),
            ("funnel_of_previous", funnel_of_previous),
            ("funnel_item", funnel_item),
            ("funnel_summary", funnel_summary),
            ("funnel_more", funnel_more),
            ("gauge_name", gauge_name),
            ("gauge_value_or_start", gauge_value_or_start),
            ("gauge_max_or_end", gauge_max_or_end),
            ("gauge_item", gauge_item),
            ("gauge_range", gauge_range),
            ("gauge_summary", gauge_summary),
            ("gauge_band", gauge_band),
            ("gauge_thresholds", gauge_thresholds),
            ("sparkline_name", sparkline_name),
            ("sparkline_index", sparkline_index),
            ("sparkline_empty", sparkline_empty),
            ("sparkline_steady", sparkline_steady),
            ("sparkline_rising", sparkline_rising),
            ("sparkline_falling", sparkline_falling),
            ("sparkline_summary", sparkline_summary),
            ("chart_legend_more", chart_legend_more),
            ("chart_date_time", chart_date_time),
            ("chart_date_day", chart_date_day),
            ("chart_date_month", chart_date_month),
            ("chart_summary_pie_one", chart_summary_pie_one),
            ("chart_summary_one", chart_summary_one),
            ("chart_more_one", chart_more_one),
            ("chart_legend_more_one", chart_legend_more_one),
            ("treemap_summary_one", treemap_summary_one),
            ("treemap_in_groups_one", treemap_in_groups_one),
            ("sankey_ignored_links_one", sankey_ignored_links_one),
            ("gantt_span_one", gantt_span_one),
            ("boxplot_item_one", boxplot_item_one),
            ("boxplot_summary_one", boxplot_summary_one),
            ("boxplot_more_one", boxplot_more_one),
            ("funnel_summary_one", funnel_summary_one),
            ("funnel_more_one", funnel_more_one),
            ("sparkline_summary_one", sparkline_summary_one),
            ("sankey_summary_parts", sankey_summary_parts),
            ("sankey_nodes_one", sankey_nodes_one),
            ("sankey_nodes_other", sankey_nodes_other),
            ("sankey_columns_one", sankey_columns_one),
            ("sankey_columns_other", sankey_columns_other),
            ("sankey_links_one", sankey_links_one),
            ("sankey_links_other", sankey_links_other),
            ("gantt_summary_parts", gantt_summary_parts),
            ("gantt_tasks_one", gantt_tasks_one),
            ("gantt_tasks_other", gantt_tasks_other),
            ("gantt_milestones_one", gantt_milestones_one),
            ("gantt_milestones_other", gantt_milestones_other),
            ("gantt_dependencies_one", gantt_dependencies_one),
            ("gantt_dependencies_other", gantt_dependencies_other),
            ("candlestick_summary_parts", candlestick_summary_parts),
            ("candlestick_periods_one", candlestick_periods_one),
            ("candlestick_periods_other", candlestick_periods_other),
            ("candlestick_rising_one", candlestick_rising_one),
            ("candlestick_rising_other", candlestick_rising_other),
            ("candlestick_falling_one", candlestick_falling_one),
            ("candlestick_falling_other", candlestick_falling_other),
            ("radar_summary_parts", radar_summary_parts),
            ("radar_axes_one", radar_axes_one),
            ("radar_axes_other", radar_axes_other),
            ("radar_series_one", radar_series_one),
            ("radar_series_other", radar_series_other),
            ("histogram_summary_parts", histogram_summary_parts),
            ("histogram_values_one", histogram_values_one),
            ("histogram_values_other", histogram_values_other),
            ("histogram_bins_one", histogram_bins_one),
            ("histogram_bins_other", histogram_bins_other),
            ("heatmap_summary_parts", heatmap_summary_parts),
            ("heatmap_rows_one", heatmap_rows_one),
            ("heatmap_rows_other", heatmap_rows_other),
            ("heatmap_columns_one", heatmap_columns_one),
            ("heatmap_columns_other", heatmap_columns_other),
            ("drag_source_hint", drag_source_hint),
            ("drag_picked_up_template", drag_picked_up_template),
            ("drag_over_target_template", drag_over_target_template),
            ("drag_dropped_template", drag_dropped_template),
            ("drag_cancelled_template", drag_cancelled_template),
            ("drag_item", drag_item),
            ("plural_rule", plural_rule),
            ("tab_menu_move", tab_menu_move),
            ("dock_place_tab_template", dock_place_tab_template),
            ("dock_place_left_template", dock_place_left_template),
            ("dock_place_right_template", dock_place_right_template),
            ("dock_place_above_template", dock_place_above_template),
            ("dock_place_below_template", dock_place_below_template),
            ("dock_place_outer_left", dock_place_outer_left),
            ("dock_place_outer_right", dock_place_outer_right),
            ("dock_place_outer_top", dock_place_outer_top),
            ("dock_place_outer_bottom", dock_place_outer_bottom),
            ("dock_place_empty", dock_place_empty),
            ("dock_place_float", dock_place_float),
            ("dock_place_new_window", dock_place_new_window),
            ("panel_floated_template", panel_floated_template),
            ("panel_torn_off_template", panel_torn_off_template),
        ]
    }
}
impl Default for &'static UiStrings {
    fn default() -> Self {
        &PT_BR
    }
}

/// Fills the `{0}`, `{1}`... placeholders of `template` with `args`. A
/// placeholder without an argument stays as it is.
pub fn fill(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let tail = &rest[open + 1..];
        let found = tail.find('}').and_then(|close| {
            let index = tail[..close].parse::<usize>().ok()?;
            args.get(index).map(|arg| (*arg, close))
        });
        match found {
            Some((arg, close)) => {
                out.push_str(arg);
                rest = &tail[close + 1..];
            }
            None => {
                out.push('{');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_replaces_indexed_markers() {
        assert_eq!(fill("{1}/{0}", &["a", "b"]), "b/a");
        assert_eq!(fill("{2} {x}", &["a"]), "{2} {x}");
        assert_eq!(fill("no markers", &[]), "no markers");
    }

    #[test]
    fn pt_br_is_the_default() {
        assert_eq!(<&UiStrings>::default(), UiStrings::of(Locale::PtBr));
    }

    fn markers(template: &str) -> Vec<usize> {
        let mut out = Vec::new();
        let mut rest = template;
        while let Some(open) = rest.find('{') {
            let tail = &rest[open + 1..];
            let Some(close) = tail.find('}') else {
                break;
            };
            if let Ok(index) = tail[..close].parse::<usize>() {
                out.push(index);
            }
            rest = &tail[close + 1..];
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    #[test]
    fn every_locale_is_complete_and_keeps_pt_br_markers() {
        let pt = PT_BR.all();
        let locales = [
            ("en-US", EN_US),
            ("es-ES", ES_ES),
            ("de-DE", DE_DE),
            ("fr-FR", FR_FR),
            ("ja-JP", JA_JP),
        ];
        for (name, table) in locales {
            let fields = table.all();
            assert_eq!(fields.len(), pt.len(), "{name}: number of fields");
            for ((field, text), (pt_field, pt_text)) in fields.iter().zip(pt.iter()) {
                assert_eq!(field, pt_field, "{name}: field order");
                assert!(!text.trim().is_empty(), "{name}: {field} is empty");
                assert_eq!(
                    markers(text),
                    markers(pt_text),
                    "{name}: {field} has different markers than pt-BR"
                );
            }
        }
    }
}
