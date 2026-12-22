//! Sizes of the list, table, message and written-content components.
//!
//! Each group carries the built-in values and the ones of the other visual
//! profiles as constants.

/// List item.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ListItemMetrics {
    /// Height of an item with one line.
    pub one_line: f32,
    /// Height of an item with two lines.
    pub two_line: f32,
    /// Height of an item with three lines.
    pub three_line: f32,
    /// Space at the ends of an item.
    pub padding: f32,
    /// Space between the leading or trailing slot and the text.
    pub slot_gap: f32,
    /// Diameter of the avatar.
    pub avatar: f32,
}

impl ListItemMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        one_line: 56.0,
        two_line: 72.0,
        three_line: 88.0,
        padding: 16.0,
        slot_gap: 16.0,
        avatar: 40.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        one_line: 52.0,
        two_line: 68.0,
        three_line: 84.0,
        padding: 16.0,
        slot_gap: 12.0,
        avatar: 36.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        one_line: 36.0,
        two_line: 52.0,
        three_line: 68.0,
        padding: 12.0,
        slot_gap: 8.0,
        avatar: 28.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        one_line: 44.0,
        two_line: 60.0,
        three_line: 76.0,
        padding: 12.0,
        slot_gap: 12.0,
        avatar: 32.0,
    };
}

/// Empty state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EmptyStateMetrics {
    /// Widest text.
    pub max_text_width: f32,
    /// Space between actions.
    pub action_gap: f32,
}

impl EmptyStateMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        max_text_width: 360.0,
        action_gap: 8.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        max_text_width: 360.0,
        action_gap: 10.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        max_text_width: 320.0,
        action_gap: 6.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        max_text_width: 340.0,
        action_gap: 8.0,
    };
}

/// Data grid shown as cards.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridCardMetrics {
    /// Narrowest card.
    pub min_width: f32,
    /// Space between cards.
    pub gap: f32,
    /// Padding of a card.
    pub padding: f32,
    /// Height of the title line.
    pub title: f32,
    /// Height of a field line.
    pub line: f32,
    /// Side of the area of the selection box.
    pub check: f32,
    /// Height of the bar above the cards.
    pub toolbar: f32,
}

impl GridCardMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        min_width: 280.0,
        gap: 12.0,
        padding: 16.0,
        title: 28.0,
        line: 22.0,
        check: 40.0,
        toolbar: 48.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        min_width: 280.0,
        gap: 16.0,
        padding: 16.0,
        title: 28.0,
        line: 22.0,
        check: 40.0,
        toolbar: 48.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        min_width: 240.0,
        gap: 8.0,
        padding: 10.0,
        title: 24.0,
        line: 20.0,
        check: 32.0,
        toolbar: 36.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        min_width: 260.0,
        gap: 12.0,
        padding: 12.0,
        title: 24.0,
        line: 20.0,
        check: 36.0,
        toolbar: 40.0,
    };
}

/// Data grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DataGridMetrics {
    /// Width of the selection column.
    pub checkbox_column: f32,
    /// Side of the selection box.
    pub check: f32,
    /// Side of the sort arrow.
    pub arrow: f32,
    /// Side padding of a cell.
    pub cell_padding: f32,
    /// Side of the column menu button.
    pub menu: f32,
    /// Thickness of the horizontal scroll thumb.
    pub hscroll: f32,
    /// Side of the filter mark.
    pub filter_icon: f32,
    /// Side of the group chevron.
    pub chevron: f32,
    /// Indent of each group level.
    pub group_indent: f32,
}

impl DataGridMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        checkbox_column: 56.0,
        check: 18.0,
        arrow: 18.0,
        cell_padding: 16.0,
        menu: 40.0,
        hscroll: 8.0,
        filter_icon: 16.0,
        chevron: 18.0,
        group_indent: 20.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        checkbox_column: 52.0,
        check: 20.0,
        arrow: 18.0,
        cell_padding: 16.0,
        menu: 36.0,
        hscroll: 8.0,
        filter_icon: 16.0,
        chevron: 18.0,
        group_indent: 20.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        checkbox_column: 40.0,
        check: 16.0,
        arrow: 14.0,
        cell_padding: 8.0,
        menu: 28.0,
        hscroll: 6.0,
        filter_icon: 14.0,
        chevron: 14.0,
        group_indent: 16.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        checkbox_column: 48.0,
        check: 16.0,
        arrow: 16.0,
        cell_padding: 12.0,
        menu: 32.0,
        hscroll: 4.0,
        filter_icon: 14.0,
        chevron: 16.0,
        group_indent: 16.0,
    };
}

/// Tree view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreeMetrics {
    /// Height of a row.
    pub row: f32,
    /// Space at the ends of a row.
    pub row_padding: f32,
    /// Side of the chevron and the icon.
    pub glyph: f32,
}

impl TreeMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        row: 48.0,
        row_padding: 12.0,
        glyph: 24.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        row: 40.0,
        row_padding: 12.0,
        glyph: 22.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        row: 28.0,
        row_padding: 6.0,
        glyph: 16.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        row: 36.0,
        row_padding: 8.0,
        glyph: 20.0,
    };
}

/// Paginator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaginatorMetrics {
    /// Side of a page button.
    pub button: f32,
}

impl PaginatorMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self { button: 40.0 };
    /// `MD3Glass`.
    pub const GLASS: Self = Self { button: 40.0 };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self { button: 32.0 };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self { button: 36.0 };
}

/// Chat messages.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChatMetrics {
    /// Diameter of the avatar of a message.
    pub avatar: f32,
    /// Side of the preview of an attachment.
    pub attachment_preview: f32,
    /// Diameter of a dot of the typing mark.
    pub typing_dot: f32,
    /// Space between those dots.
    pub typing_dot_gap: f32,
}

impl ChatMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        avatar: 32.0,
        attachment_preview: 48.0,
        typing_dot: 6.0,
        typing_dot_gap: 4.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        avatar: 32.0,
        attachment_preview: 52.0,
        typing_dot: 7.0,
        typing_dot_gap: 4.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        avatar: 28.0,
        attachment_preview: 40.0,
        typing_dot: 5.0,
        typing_dot_gap: 3.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        avatar: 28.0,
        attachment_preview: 44.0,
        typing_dot: 5.0,
        typing_dot_gap: 3.0,
    };
}

/// Diff view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiffMetrics {
    /// Height of a line.
    pub row: f32,
    /// Width of the column with the sign.
    pub sign: f32,
    /// Side padding of the text.
    pub padding: f32,
    /// Height of the horizontal scroll bar.
    pub hscroll: f32,
}

impl DiffMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        row: 22.0,
        sign: 16.0,
        padding: 8.0,
        hscroll: 12.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        row: 22.0,
        sign: 16.0,
        padding: 8.0,
        hscroll: 10.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        row: 20.0,
        sign: 14.0,
        padding: 6.0,
        hscroll: 10.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        row: 20.0,
        sign: 14.0,
        padding: 8.0,
        hscroll: 8.0,
    };
}

/// Find and replace bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FindBarMetrics {
    /// Height of a row.
    pub row: f32,
    /// Space at the ends of a row.
    pub padding: f32,
    /// Height of a field.
    pub field_height: f32,
    /// Side of an icon button.
    pub button: f32,
    /// Width of a text button.
    pub text_button_width: f32,
    /// Space between parts.
    pub gap: f32,
    /// Space between buttons of one group.
    pub small_gap: f32,
    /// Width of the match counter.
    pub status_width: f32,
    /// Side padding inside a field.
    pub field_padding: f32,
}

impl FindBarMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        row: 48.0,
        padding: 12.0,
        field_height: 36.0,
        button: 36.0,
        text_button_width: 120.0,
        gap: 8.0,
        small_gap: 4.0,
        status_width: 110.0,
        field_padding: 12.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        row: 48.0,
        padding: 12.0,
        field_height: 36.0,
        button: 36.0,
        text_button_width: 120.0,
        gap: 8.0,
        small_gap: 4.0,
        status_width: 110.0,
        field_padding: 12.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        row: 36.0,
        padding: 8.0,
        field_height: 28.0,
        button: 28.0,
        text_button_width: 104.0,
        gap: 6.0,
        small_gap: 2.0,
        status_width: 96.0,
        field_padding: 8.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        row: 40.0,
        padding: 8.0,
        field_height: 32.0,
        button: 32.0,
        text_button_width: 112.0,
        gap: 8.0,
        small_gap: 4.0,
        status_width: 104.0,
        field_padding: 10.0,
    };
}

/// Rich text and markdown blocks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RichTextMetrics {
    /// Indent of a list or quote level.
    pub indent: f32,
    /// Space between blocks.
    pub block_gap: f32,
    /// Padding of a code block.
    pub code_padding: f32,
    /// Thickness of the accent edge of an alert.
    pub alert_border: f32,
    /// Space above and below an alert.
    pub alert_padding_y: f32,
    /// Space before and after an alert.
    pub alert_padding_x: f32,
    /// Side of the icon of an alert.
    pub alert_icon: f32,
    /// Space between the icon and the title of an alert.
    pub alert_gap: f32,
    /// Space between the title and the body of an alert.
    pub alert_header_gap: f32,
    /// Space around the language label of a code block.
    pub code_label_padding: f32,
}

impl RichTextMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        indent: 24.0,
        block_gap: 8.0,
        code_padding: 12.0,
        alert_border: 4.0,
        alert_padding_y: 12.0,
        alert_padding_x: 16.0,
        alert_icon: 20.0,
        alert_gap: 8.0,
        alert_header_gap: 4.0,
        code_label_padding: 12.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        indent: 24.0,
        block_gap: 10.0,
        code_padding: 14.0,
        alert_border: 4.0,
        alert_padding_y: 12.0,
        alert_padding_x: 16.0,
        alert_icon: 20.0,
        alert_gap: 8.0,
        alert_header_gap: 4.0,
        code_label_padding: 12.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        indent: 20.0,
        block_gap: 6.0,
        code_padding: 8.0,
        alert_border: 3.0,
        alert_padding_y: 8.0,
        alert_padding_x: 12.0,
        alert_icon: 16.0,
        alert_gap: 6.0,
        alert_header_gap: 2.0,
        code_label_padding: 8.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        indent: 24.0,
        block_gap: 8.0,
        code_padding: 12.0,
        alert_border: 2.0,
        alert_padding_y: 10.0,
        alert_padding_x: 12.0,
        alert_icon: 18.0,
        alert_gap: 8.0,
        alert_header_gap: 4.0,
        code_label_padding: 10.0,
    };
}

/// Description list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DescriptionListMetrics {
    /// Width of the name column.
    pub name_width: f32,
    /// Space above and below a pair.
    pub pair_padding: f32,
    /// Space between the name and the value.
    pub name_value_gap: f32,
    /// Space between the name and the value when stacked.
    pub stacked_gap: f32,
    /// Space between columns.
    pub column_gap: f32,
}

impl DescriptionListMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        name_width: 160.0,
        pair_padding: 8.0,
        name_value_gap: 16.0,
        stacked_gap: 4.0,
        column_gap: 24.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        name_width: 160.0,
        pair_padding: 10.0,
        name_value_gap: 16.0,
        stacked_gap: 4.0,
        column_gap: 24.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        name_width: 140.0,
        pair_padding: 4.0,
        name_value_gap: 12.0,
        stacked_gap: 2.0,
        column_gap: 16.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        name_width: 160.0,
        pair_padding: 8.0,
        name_value_gap: 16.0,
        stacked_gap: 4.0,
        column_gap: 24.0,
    };
}

/// Timeline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineMetrics {
    /// Height of the header of a horizontal timeline.
    pub header: f32,
    /// Width of a column of a horizontal timeline.
    pub column: f32,
    /// Diameter of a marker.
    pub marker: f32,
    /// Distance from the top of an event to the center of its marker.
    pub marker_center: f32,
    /// Thickness of the line between markers.
    pub connector: f32,
    /// Space before the line.
    pub edge: f32,
    /// Space between the line and the text.
    pub text_gap: f32,
}

impl TimelineMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        header: 72.0,
        column: 160.0,
        marker: 20.0,
        marker_center: 12.0,
        connector: 2.0,
        edge: 16.0,
        text_gap: 24.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        header: 72.0,
        column: 160.0,
        marker: 22.0,
        marker_center: 12.0,
        connector: 2.0,
        edge: 16.0,
        text_gap: 24.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        header: 56.0,
        column: 140.0,
        marker: 14.0,
        marker_center: 10.0,
        connector: 1.0,
        edge: 12.0,
        text_gap: 16.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        header: 64.0,
        column: 160.0,
        marker: 12.0,
        marker_center: 10.0,
        connector: 1.0,
        edge: 12.0,
        text_gap: 20.0,
    };
}
