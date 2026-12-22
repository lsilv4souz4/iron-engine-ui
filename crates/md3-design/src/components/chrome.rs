//! Sizes of the navigation, command, menu, window and notice components.
//!
//! Each group carries the built-in values and the ones of the other visual
//! profiles as constants.

/// Breadcrumb: links and separators.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BreadcrumbMetrics {
    /// Side padding of a link.
    pub link_padding: f32,
    /// Space on each side of a separator.
    pub separator_gap: f32,
    /// Space between the icon and the text of a link.
    pub icon_gap: f32,
}

impl BreadcrumbMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        link_padding: 8.0,
        separator_gap: 6.0,
        icon_gap: 4.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        link_padding: 8.0,
        separator_gap: 6.0,
        icon_gap: 4.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        link_padding: 4.0,
        separator_gap: 4.0,
        icon_gap: 4.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        link_padding: 6.0,
        separator_gap: 4.0,
        icon_gap: 4.0,
    };
}

/// Navigation rail in its compact form.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RailCompactMetrics {
    /// Width of the compact rail.
    pub width: f32,
    /// Space between the edge and the selection indicator.
    pub indicator_inset: f32,
    /// Space between an item and its tooltip.
    pub tooltip_gap: f32,
}

impl RailCompactMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        width: 56.0,
        indicator_inset: 4.0,
        tooltip_gap: 4.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        width: 60.0,
        indicator_inset: 6.0,
        tooltip_gap: 6.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        width: 48.0,
        indicator_inset: 2.0,
        tooltip_gap: 4.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        width: 48.0,
        indicator_inset: 4.0,
        tooltip_gap: 4.0,
    };
}

/// Window title bar and its caption buttons.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TitleBarMetrics {
    /// Height of the bar.
    pub height: f32,
    /// Height of the tall bar.
    pub tall_height: f32,
    /// Width of a caption button.
    pub caption_width: f32,
    /// Side of the glyph of a caption button.
    pub caption_glyph: f32,
    /// Stroke of that glyph.
    pub caption_stroke: f32,
    /// Space before and after the title.
    pub title_margin: f32,
    /// Space at the ends of the bar.
    pub edge_padding: f32,
}

impl TitleBarMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        height: 40.0,
        tall_height: 48.0,
        caption_width: 46.0,
        caption_glyph: 10.0,
        caption_stroke: 1.0,
        title_margin: 12.0,
        edge_padding: 4.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        height: 44.0,
        tall_height: 52.0,
        caption_width: 46.0,
        caption_glyph: 10.0,
        caption_stroke: 1.2,
        title_margin: 14.0,
        edge_padding: 6.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        height: 32.0,
        tall_height: 40.0,
        caption_width: 46.0,
        caption_glyph: 10.0,
        caption_stroke: 1.0,
        title_margin: 8.0,
        edge_padding: 2.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        height: 36.0,
        tall_height: 44.0,
        caption_width: 40.0,
        caption_glyph: 10.0,
        caption_stroke: 1.0,
        title_margin: 12.0,
        edge_padding: 4.0,
    };
}

/// Toolbar: text items and separators.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolbarItemMetrics {
    /// Side padding of a text item.
    pub text_padding: f32,
    /// Thickness of a separator.
    pub separator_width: f32,
}

impl ToolbarItemMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        text_padding: 12.0,
        separator_width: 1.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        text_padding: 14.0,
        separator_width: 1.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        text_padding: 8.0,
        separator_width: 1.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        text_padding: 10.0,
        separator_width: 1.0,
    };
}

/// Blocking overlay: the card with the spinner and the message.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockUiMetrics {
    /// Widest card.
    pub card_max_width: f32,
    /// Padding of the card.
    pub card_padding: f32,
    /// Space between the spinner and the message.
    pub card_gap: f32,
    /// Height of the message line.
    pub message_height: f32,
}

impl BlockUiMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        card_max_width: 280.0,
        card_padding: 16.0,
        card_gap: 8.0,
        message_height: 24.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        card_max_width: 300.0,
        card_padding: 20.0,
        card_gap: 10.0,
        message_height: 24.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        card_max_width: 260.0,
        card_padding: 12.0,
        card_gap: 8.0,
        message_height: 20.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        card_max_width: 260.0,
        card_padding: 16.0,
        card_gap: 8.0,
        message_height: 20.0,
    };
}

/// Toasts: the stack at the edge of the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToastMetrics {
    /// Widest toast.
    pub max_width: f32,
    /// Space between the stack and the window edge.
    pub margin: f32,
    /// Space between toasts.
    pub gap: f32,
}

impl ToastMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        max_width: 360.0,
        margin: 16.0,
        gap: 8.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        max_width: 380.0,
        margin: 20.0,
        gap: 10.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        max_width: 320.0,
        margin: 12.0,
        gap: 6.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        max_width: 340.0,
        margin: 16.0,
        gap: 8.0,
    };
}

/// Command palette.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaletteMetrics {
    /// Height of a command.
    pub row: f32,
}

impl PaletteMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self { row: 44.0 };
    /// `MD3Glass`.
    pub const GLASS: Self = Self { row: 44.0 };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self { row: 32.0 };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self { row: 36.0 };
}

/// Status bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StatusBarMetrics {
    /// Height of the bar.
    pub height: f32,
    /// Tallest bar large text may ask for.
    pub max_height: f32,
    /// Space at the ends of the bar.
    pub padding: f32,
    /// Space between the regions.
    pub region_gap: f32,
    /// Space between items.
    pub item_gap: f32,
    /// Space on each side of a separator.
    pub separated_gap: f32,
    /// Side of an icon.
    pub icon: f32,
    /// Space between an icon and its text.
    pub icon_gap: f32,
    /// Width of a progress bar.
    pub progress_width: f32,
    /// Height of a progress bar.
    pub progress_height: f32,
    /// Height of a button.
    pub button_height: f32,
    /// Side padding of a button.
    pub button_padding: f32,
    /// Height of a separator.
    pub separator_height: f32,
}

impl StatusBarMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        height: 24.0,
        max_height: 28.0,
        padding: 8.0,
        region_gap: 16.0,
        item_gap: 12.0,
        separated_gap: 8.0,
        icon: 16.0,
        icon_gap: 4.0,
        progress_width: 80.0,
        progress_height: 4.0,
        button_height: 20.0,
        button_padding: 8.0,
        separator_height: 12.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        height: 28.0,
        max_height: 32.0,
        padding: 12.0,
        region_gap: 16.0,
        item_gap: 12.0,
        separated_gap: 8.0,
        icon: 16.0,
        icon_gap: 4.0,
        progress_width: 80.0,
        progress_height: 4.0,
        button_height: 22.0,
        button_padding: 10.0,
        separator_height: 12.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        height: 22.0,
        max_height: 26.0,
        padding: 8.0,
        region_gap: 12.0,
        item_gap: 8.0,
        separated_gap: 6.0,
        icon: 16.0,
        icon_gap: 4.0,
        progress_width: 72.0,
        progress_height: 2.0,
        button_height: 18.0,
        button_padding: 6.0,
        separator_height: 12.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        height: 24.0,
        max_height: 28.0,
        padding: 8.0,
        region_gap: 16.0,
        item_gap: 12.0,
        separated_gap: 8.0,
        icon: 14.0,
        icon_gap: 4.0,
        progress_width: 72.0,
        progress_height: 2.0,
        button_height: 20.0,
        button_padding: 8.0,
        separator_height: 10.0,
    };
}

/// Popover.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopoverMetrics {
    /// Height of the arrow that points at the anchor.
    pub arrow: f32,
}

impl PopoverMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self { arrow: 6.0 };
    /// `MD3Glass`.
    pub const GLASS: Self = Self { arrow: 8.0 };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self { arrow: 5.0 };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self { arrow: 0.0 };
}

/// Inline alert.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InlineAlertMetrics {
    /// Padding of the alert.
    pub padding: f32,
    /// Space between the icon, the text and the actions.
    pub gap: f32,
    /// Space between the title and the body.
    pub body_gap: f32,
    /// Space between actions.
    pub action_gap: f32,
    /// Side of the icon.
    pub icon: f32,
}

impl InlineAlertMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        padding: 16.0,
        gap: 12.0,
        body_gap: 4.0,
        action_gap: 8.0,
        icon: 24.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        padding: 16.0,
        gap: 12.0,
        body_gap: 4.0,
        action_gap: 8.0,
        icon: 24.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        padding: 12.0,
        gap: 8.0,
        body_gap: 2.0,
        action_gap: 6.0,
        icon: 20.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        padding: 12.0,
        gap: 10.0,
        body_gap: 4.0,
        action_gap: 8.0,
        icon: 20.0,
    };
}

/// Badge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BadgeMetrics {
    /// Diameter of the dot badge.
    pub small: f32,
    /// Height of the badge with text.
    pub large: f32,
    /// Side padding of the badge with text.
    pub padding: f32,
}

impl BadgeMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        small: 6.0,
        large: 16.0,
        padding: 4.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        small: 8.0,
        large: 18.0,
        padding: 5.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        small: 6.0,
        large: 16.0,
        padding: 4.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        small: 6.0,
        large: 16.0,
        padding: 4.0,
    };
}

/// Menu bar and tiered menu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuBarMetrics {
    /// Side padding of a title of the bar.
    pub title_padding: f32,
    /// Space above and below a title inside the bar.
    pub bar_inset: f32,
    /// Side padding of the trigger of a tiered menu.
    pub trigger_padding: f32,
    /// Space between the columns of a tiered menu.
    pub column_gap: f32,
}

impl MenuBarMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        title_padding: 12.0,
        bar_inset: 4.0,
        trigger_padding: 16.0,
        column_gap: 8.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        title_padding: 12.0,
        bar_inset: 4.0,
        trigger_padding: 16.0,
        column_gap: 8.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        title_padding: 8.0,
        bar_inset: 2.0,
        trigger_padding: 10.0,
        column_gap: 4.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        title_padding: 10.0,
        bar_inset: 4.0,
        trigger_padding: 12.0,
        column_gap: 6.0,
    };
}

/// Scroll thumb of a long menu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuScrollMetrics {
    /// Thickness of the thumb.
    pub width: f32,
    /// Space between the thumb and the menu edge.
    pub inset: f32,
    /// Shortest thumb.
    pub min_thumb: f32,
}

impl MenuScrollMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        width: 4.0,
        inset: 2.0,
        min_thumb: 16.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        width: 6.0,
        inset: 3.0,
        min_thumb: 24.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        width: 3.0,
        inset: 2.0,
        min_thumb: 16.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        width: 3.0,
        inset: 2.0,
        min_thumb: 16.0,
    };
}

/// Modal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModalMetrics {
    /// Height of the row with the close button.
    pub close_row: f32,
}

impl ModalMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self { close_row: 48.0 };
    /// `MD3Glass`.
    pub const GLASS: Self = Self { close_row: 44.0 };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self { close_row: 36.0 };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self { close_row: 40.0 };
}

/// Small tabs of documents and docks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabChromeMetrics {
    /// Thickness of the selection line.
    pub indicator: f32,
    /// Corner radius of that line.
    pub indicator_radius: f32,
    /// Diameter of the unsaved-changes dot.
    pub dirty_dot: f32,
}

impl TabChromeMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        indicator: 2.5,
        indicator_radius: 1.5,
        dirty_dot: 8.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        indicator: 3.0,
        indicator_radius: 1.5,
        dirty_dot: 8.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        indicator: 2.0,
        indicator_radius: 0.0,
        dirty_dot: 6.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        indicator: 2.0,
        indicator_radius: 1.0,
        dirty_dot: 6.0,
    };
}
