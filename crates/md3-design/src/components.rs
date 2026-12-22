//! Component metrics: the sizes that used to live as constants inside the
//! widgets (menu item height, title bar height, resize handle, docking tab
//! bar…). All values are logical dp at **standard density**; widgets apply
//! density and text scale through [`UiMetrics`](crate::UiMetrics) exactly as
//! before, so the Material 3 defaults below reproduce the previous pixels.
//!
//! Change them through [`DesignConfig::components`](crate::DesignConfig) and
//! every component that reads the theme follows.

mod chrome;
pub use chrome::{
    BadgeMetrics, BlockUiMetrics, BreadcrumbMetrics, InlineAlertMetrics, MenuBarMetrics,
    MenuScrollMetrics, ModalMetrics, PaletteMetrics, PopoverMetrics, RailCompactMetrics,
    StatusBarMetrics, TabChromeMetrics, TitleBarMetrics, ToastMetrics, ToolbarItemMetrics,
};
mod content;
pub use content::{
    ChatMetrics, DataGridMetrics, DescriptionListMetrics, DiffMetrics, EmptyStateMetrics,
    FindBarMetrics, GridCardMetrics, ListItemMetrics, PaginatorMetrics, RichTextMetrics,
    TimelineMetrics, TreeMetrics,
};
mod feedback;
pub use feedback::{
    BezierEditorMetrics, DictationMetrics, HudMetrics, ImagePreviewMetrics, KbdMetrics,
    LoadingMetrics, MeterMetrics, ProgressMetrics, SkeletonMetrics, TooltipBoxMetrics,
};
mod charts;
pub use charts::ChartMetrics;
mod controls;
mod inputs;
pub use inputs::{
    ChipsFieldMetrics, PasswordMeterMetrics, RatingMetrics, SegmentedMetrics, SelectMetrics,
    SpectrumMetrics, StepperMetrics, SuggestionMetrics, WheelMetrics,
};

pub use controls::{
    ButtonBaseMetrics, CheckboxMetrics, FieldMetrics, IconButtonBaseMetrics, OtpMetrics,
    RadioMetrics, SwitchMetrics,
};

/// Minimum interactive size required by Material 3 for every touch target.
///
/// Alias of [`crate::tokens::MIN_TOUCH_TARGET_DP`], which is the canonical
/// definition (48 dp); kept under this name for existing callers.
pub const MATERIAL3_TOUCH_TARGET_DP: f32 = crate::tokens::MIN_TOUCH_TARGET_DP;

/// Menus (context menu, menu button popup).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuMetrics {
    /// Height of one item row.
    pub item_height: f32,
    /// Minimum popup width.
    pub min_width: f32,
    /// Padding above the first and below the last item.
    pub vertical_padding: f32,
}

/// Material 3 menu list item tokens (`md.comp.menu.*` and the list
/// item inside a menu). Logical dp at standard density.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuItemMetrics {
    /// Maximum popup width (M3: 280dp).
    pub max_width: f32,
    /// Leading and trailing space of an item (M3: 12dp).
    pub horizontal_padding: f32,
    /// Leading and trailing icon size (M3: 24dp).
    pub icon_size: f32,
    /// Space between a leading icon and the label (M3: 12dp).
    pub icon_gap: f32,
    /// Minimum space between the label and the trailing element (M3: 12dp).
    pub trailing_gap: f32,
    /// Space above and below a divider (M3: 8dp).
    pub divider_spacing: f32,
    /// Container corner radius (M3: corner extra-small, 4dp).
    pub container_corner: f32,
}

/// Plain tooltip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TooltipMetrics {
    /// Height of a single-line tooltip.
    pub height: f32,
}

/// Internal (MDI) windows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowMetrics {
    /// Title bar height.
    pub titlebar_height: f32,
    /// Width of the resize band on the right and bottom edges.
    pub resize_handle: f32,
}

/// Docking workspace: tab groups, splitters and drop zones.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockMetrics {
    /// Height of the tab bar of a tab group.
    pub tab_bar_height: f32,
    /// Narrowest tab.
    pub tab_min_width: f32,
    /// Widest tab.
    pub tab_max_width: f32,
    /// Side of the close button inside a tab.
    pub tab_close_size: f32,
    /// Thickness of a split view divider.
    pub splitter_size: f32,
    /// Smallest pane a split view keeps.
    pub min_pane_size: f32,
    /// Distance from the workspace edge that activates an outer drop zone.
    pub outer_edge_threshold: f32,
}

/// Material 3 tabs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabsMetrics {
    /// Horizontal padding on each side of a tab's content.
    pub padding: f32,
    /// Minimum width of a scrollable tab.
    pub scrollable_min_width: f32,
    /// Thickness of the primary tabs indicator.
    pub primary_indicator: f32,
    /// Thickness of the secondary tabs indicator.
    pub secondary_indicator: f32,
    /// Minimum width of the primary tabs indicator.
    pub indicator_min_width: f32,
}

/// Standard heights of the common single-line controls. The text-derived
/// floor (line height and padding) stays in each widget; density and text
/// scale apply through [`UiMetrics::row_height`](crate::UiMetrics::row_height).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlMetrics {
    /// Container height of buttons, segmented and toggle buttons.
    pub button_height: f32,
    /// Height of chips, date picker cells and the drag preview chip.
    pub chip_height: f32,
    /// Height of the body of a text field.
    pub field_height: f32,
    /// Height of the top app bar.
    pub app_bar_height: f32,
}

/// Material 3 snackbar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnackbarMetrics {
    /// Leading padding of the message.
    pub padding_start: f32,
    /// Horizontal padding of the action button.
    pub action_padding: f32,
    /// Height of the action button.
    pub action_height: f32,
    /// Maximum container width.
    pub max_width: f32,
}

/// Material 3 navigation bar, rail and drawer (Compose `*Tokens.kt`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NavigationMetrics {
    /// Short navigation bar height.
    pub bar_height: f32,
    /// Tall navigation bar height.
    pub bar_tall_height: f32,
    /// Active indicator width of a bar item with the icon above the label.
    pub bar_indicator_width: f32,
    /// Active indicator height of a bar item with the icon above the label.
    pub bar_indicator_height: f32,
    /// Space between indicator and label of a bar item.
    pub bar_icon_label_space: f32,
    /// Indicator height of a bar item with the icon beside the label.
    pub bar_horizontal_indicator_height: f32,
    /// Horizontal padding of the beside-the-label indicator.
    pub bar_horizontal_indicator_padding: f32,
    /// Width of the collapsed rail.
    pub rail_width: f32,
    /// Vertical space between rail items.
    pub rail_item_space: f32,
    /// Space above the first rail destination.
    pub rail_top_space: f32,
    /// Smallest width of the expanded rail.
    pub rail_expanded_min_width: f32,
    /// Largest width of the expanded rail.
    pub rail_expanded_max_width: f32,
    /// Height of an expanded rail or drawer destination.
    pub item_height: f32,
    /// Horizontal padding inside an expanded destination.
    pub item_padding: f32,
    /// Space between icon and label of a horizontal destination.
    pub icon_label_space: f32,
    /// Width of the navigation drawer.
    pub drawer_width: f32,
    /// Width of the active indicator of a drawer destination.
    pub drawer_indicator_width: f32,
    /// Space between icon and label of a drawer destination.
    pub drawer_icon_label_space: f32,
    /// Corner radius of the modal drawer container.
    pub drawer_corner_radius: f32,
    /// Icon size.
    pub icon_size: f32,
}

/// Material 3 bottom and side sheets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SheetMetrics {
    /// Width of the drag handle.
    pub drag_handle_width: f32,
    /// Height (thickness) of the drag handle.
    pub drag_handle_height: f32,
    /// Height of the drag handle area (touch target).
    pub drag_handle_area: f32,
    /// Corner radius of the bottom sheet top corners.
    pub bottom_corner_radius: f32,
    /// Widest bottom sheet.
    pub bottom_max_width: f32,
    /// Height of the collapsed (peek) bottom sheet.
    pub peek_height: f32,
    /// Space kept free above an expanded bottom sheet.
    pub expanded_top_inset: f32,
    /// Narrowest side sheet.
    pub side_min_width: f32,
    /// Widest side sheet.
    pub side_max_width: f32,
    /// Corner radius of the inner edge of a side sheet.
    pub side_corner_radius: f32,
    /// Height of the side sheet header (title and close button).
    pub side_header_height: f32,
    /// Scrim opacity of modal sheets and drawers.
    pub scrim_opacity: f32,
    /// Opacity of the drag handle (`on_surface_variant`).
    pub drag_handle_opacity: f32,
    /// Partially expanded height as a fraction of the window height.
    pub partial_fraction: f32,
}

/// Material 3 search bar and search view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SearchMetrics {
    /// Height of the collapsed search bar.
    pub bar_height: f32,
    /// Narrowest search bar.
    pub bar_min_width: f32,
    /// Widest search bar.
    pub bar_max_width: f32,
    /// Height of the header of the docked search view.
    pub docked_header_height: f32,
    /// Height of the header of the full-screen search view.
    pub full_screen_header_height: f32,
    /// Largest height of the docked suggestion list.
    pub docked_max_height: f32,
    /// Diameter of the avatar.
    pub avatar_size: f32,
    /// Icon size.
    pub icon_size: f32,
    /// Horizontal padding.
    pub padding: f32,
    /// Corner radius of the docked search view.
    pub docked_corner_radius: f32,
}

/// Material 3 Expressive FAB menu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FabMenuMetrics {
    /// Height of one menu item.
    pub item_height: f32,
    /// Vertical space between menu items.
    pub item_space: f32,
    /// Horizontal padding inside a menu item.
    pub item_padding: f32,
    /// Space between icon and label of a menu item.
    pub icon_label_space: f32,
    /// Side of the button that closes the menu.
    pub close_size: f32,
    /// Icon size of the close button.
    pub close_icon_size: f32,
    /// Space between the close button and the items.
    pub close_space: f32,
    /// Icon size of a menu item.
    pub icon_size: f32,
    /// Side of the FAB that opens the menu.
    pub fab_size: f32,
}

/// Material 3 Expressive floating toolbar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolbarMetrics {
    /// Height of the toolbar.
    pub height: f32,
    /// Space between the toolbar and the edge of the window.
    pub external_padding: f32,
    /// Space between toolbar items.
    pub item_space: f32,
    /// Padding inside the toolbar.
    pub padding: f32,
    /// Icon size.
    pub icon_size: f32,
}

/// Material 3 date range picker (docked).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DatePickerMetrics {
    /// Width of the picker container.
    pub width: f32,
    /// Height of the header that shows the selected range.
    pub header_height: f32,
    /// Height of the month navigation row.
    pub nav_height: f32,
    /// Height of the weekday initials row.
    pub weekday_height: f32,
    /// Height of one week row (and the minimum touch size of a day).
    pub row_height: f32,
    /// Diameter of the selected day circle.
    pub day_size: f32,
    /// Horizontal padding around the day grid.
    pub padding: f32,
    /// Corner radius of the container.
    pub corner_radius: f32,
}

/// Material 3 Expressive slider: the track and the bar handle of the slider
/// and the range slider.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliderMetrics {
    /// Thickness of the track (M3 Expressive: 16dp).
    pub track_height: f32,
    /// Width of the handle at rest (M3 Expressive: 4dp).
    pub handle_width: f32,
    /// Width of the handle while it is pressed or dragged (M3 Expressive: 2dp).
    pub handle_pressed_width: f32,
    /// Height of the handle (M3 Expressive: 44dp).
    pub handle_height: f32,
    /// Space the track leaves on each side of the handle (M3 Expressive:
    /// 6dp); 0 runs the track under the handle.
    pub handle_gap: f32,
}

impl SliderMetrics {
    /// The built-in look: a thick track and a bar handle.
    pub const MATERIAL3: Self = Self {
        track_height: 16.0,
        handle_width: 4.0,
        handle_pressed_width: 2.0,
        handle_height: 44.0,
        handle_gap: 6.0,
    };
    /// `MD3Glass`: a thin track under a round handle.
    pub const GLASS: Self = Self {
        track_height: 6.0,
        handle_width: 26.0,
        handle_pressed_width: 30.0,
        handle_height: 26.0,
        handle_gap: 0.0,
    };
    /// `MD3Crisp`: a hairline track under a small round handle.
    pub const CRISP: Self = Self {
        track_height: 4.0,
        handle_width: 20.0,
        handle_pressed_width: 18.0,
        handle_height: 20.0,
        handle_gap: 0.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        track_height: 6.0,
        handle_width: 16.0,
        handle_pressed_width: 16.0,
        handle_height: 16.0,
        handle_gap: 0.0,
    };
    /// How far from the ends of the track the center of the handle stops:
    /// half the track, or half of a handle that rides over it.
    pub fn travel_inset(&self) -> f32 {
        let handle = if self.handle_gap > 0.0 {
            0.0
        } else {
            self.handle_width
        };
        self.track_height.max(handle) * 0.5
    }
    /// Width of the handle at rest or, when `pressed`, while it is pressed
    /// or dragged.
    pub fn handle_width_for(&self, pressed: bool) -> f32 {
        if pressed {
            self.handle_pressed_width
        } else {
            self.handle_width
        }
    }
}

/// Every component size token, grouped by component.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ComponentMetrics {
    /// Minimum interactive area of icon buttons, radios, segmented and
    /// toggle buttons, sliders and snackbar actions.
    pub touch_target: f32,
    /// Menu sizes.
    pub menu: MenuMetrics,
    /// Material 3 menu item sizes.
    pub menu_item: MenuItemMetrics,
    /// Plain tooltip sizes.
    pub tooltip: TooltipMetrics,
    /// Internal (MDI) window sizes.
    pub window: WindowMetrics,
    /// Docking workspace sizes.
    pub dock: DockMetrics,
    /// Material 3 tabs sizes.
    pub tabs: TabsMetrics,
    /// Heights of the common single-line controls.
    pub control: ControlMetrics,
    /// Snackbar sizes.
    pub snackbar: SnackbarMetrics,
    /// Navigation bar, rail and drawer sizes.
    pub navigation: NavigationMetrics,
    /// Bottom and side sheet sizes.
    pub sheet: SheetMetrics,
    /// Search bar and search view sizes.
    pub search: SearchMetrics,
    /// FAB menu sizes.
    pub fab_menu: FabMenuMetrics,
    /// Floating toolbar sizes.
    pub toolbar: ToolbarMetrics,
    /// Date range picker sizes.
    pub date_picker: DatePickerMetrics,
    /// Slider and range slider sizes.
    pub slider: SliderMetrics,
    /// Row height of a virtualized list (one-line list item).
    pub virtual_list_row: f32,
    /// Line height of a multi-line text area.
    pub text_area_line: f32,
    /// Inner padding of anchored popups (menus, popovers).
    pub popup_padding: f32,
    /// Indentation per tree level.
    pub tree_indent: f32,
    /// Common button sizes.
    pub button: ButtonBaseMetrics,
    /// Common icon button sizes.
    pub icon_button: IconButtonBaseMetrics,
    /// Text field sizes.
    pub field: FieldMetrics,
    /// One-time code field sizes.
    pub otp: OtpMetrics,
    /// Charts and plots.
    pub chart: ChartMetrics,
    /// Skeleton placeholders.
    pub skeleton: SkeletonMetrics,
    /// Loading indicator.
    pub loading: LoadingMetrics,
    /// Progress indicators.
    pub progress: ProgressMetrics,
    /// Meter group.
    pub meter: MeterMetrics,
    /// Keyboard key.
    pub kbd: KbdMetrics,
    /// Full-window image preview.
    pub image_preview: ImagePreviewMetrics,
    /// Dictation button.
    pub dictation: DictationMetrics,
    /// Bezier curve editor.
    pub bezier_editor: BezierEditorMetrics,
    /// Tooltip box.
    pub tooltip_box: TooltipBoxMetrics,
    /// Diagnostic overlay.
    pub hud: HudMetrics,
    /// List item.
    pub list_item: ListItemMetrics,
    /// Empty state.
    pub empty_state: EmptyStateMetrics,
    /// Data grid shown as cards.
    pub grid_card: GridCardMetrics,
    /// Data grid.
    pub data_grid: DataGridMetrics,
    /// Tree view.
    pub tree: TreeMetrics,
    /// Paginator.
    pub paginator: PaginatorMetrics,
    /// Chat messages.
    pub chat: ChatMetrics,
    /// Diff view.
    pub diff: DiffMetrics,
    /// Find and replace bar.
    pub find_bar: FindBarMetrics,
    /// Rich text and markdown blocks.
    pub rich_text: RichTextMetrics,
    /// Description list.
    pub description_list: DescriptionListMetrics,
    /// Timeline.
    pub timeline: TimelineMetrics,
    /// Breadcrumb: links and separators.
    pub breadcrumb: BreadcrumbMetrics,
    /// Navigation rail in its compact form.
    pub rail_compact: RailCompactMetrics,
    /// Window title bar and its caption buttons.
    pub title_bar: TitleBarMetrics,
    /// Toolbar: text items and separators.
    pub toolbar_item: ToolbarItemMetrics,
    /// Blocking overlay: the card with the spinner and the message.
    pub block_ui: BlockUiMetrics,
    /// Toasts: the stack at the edge of the window.
    pub toast: ToastMetrics,
    /// Command palette.
    pub palette: PaletteMetrics,
    /// Status bar.
    pub status_bar: StatusBarMetrics,
    /// Popover.
    pub popover: PopoverMetrics,
    /// Inline alert.
    pub inline_alert: InlineAlertMetrics,
    /// Badge.
    pub badge: BadgeMetrics,
    /// Menu bar and tiered menu.
    pub menu_bar: MenuBarMetrics,
    /// Scroll thumb of a long menu.
    pub menu_scroll: MenuScrollMetrics,
    /// Modal.
    pub modal: ModalMetrics,
    /// Small tabs of documents and docks.
    pub tab_chrome: TabChromeMetrics,
    /// Segmented button: the inside of a segment.
    pub segmented: SegmentedMetrics,
    /// Rating: the glyphs.
    pub rating: RatingMetrics,
    /// Chips field: label and chips.
    pub chips_field: ChipsFieldMetrics,
    /// Password field: the strength meter.
    pub password_meter: PasswordMeterMetrics,
    /// Stepper: the numbered circles and what joins them.
    pub stepper: StepperMetrics,
    /// Select: the rows of the list and the field.
    pub select: SelectMetrics,
    /// Suggestion panel of an autocomplete field.
    pub suggestions: SuggestionMetrics,
    /// Color spectrum picker.
    pub spectrum: SpectrumMetrics,
    /// Wheel picker.
    pub wheel: WheelMetrics,
    /// Switch sizes.
    pub switch: SwitchMetrics,
    /// Checkbox sizes.
    pub checkbox: CheckboxMetrics,
    /// Radio button sizes.
    pub radio: RadioMetrics,
}

impl ComponentMetrics {
    /// Material 3 baseline, identical to the earlier built-in constants.
    pub const MATERIAL3: Self = Self {
        touch_target: MATERIAL3_TOUCH_TARGET_DP,
        menu: MenuMetrics {
            // M3 list item height 48dp, container min width 112dp.
            item_height: 48.0,
            min_width: 112.0,
            vertical_padding: 8.0,
        },
        menu_item: MenuItemMetrics {
            max_width: 280.0,
            horizontal_padding: 12.0,
            icon_size: 24.0,
            icon_gap: 12.0,
            trailing_gap: 12.0,
            divider_spacing: 8.0,
            container_corner: 4.0,
        },
        tooltip: TooltipMetrics { height: 24.0 },
        window: WindowMetrics {
            titlebar_height: 40.0,
            resize_handle: 10.0,
        },
        dock: DockMetrics {
            tab_bar_height: 36.0,
            tab_min_width: 80.0,
            tab_max_width: 200.0,
            tab_close_size: 18.0,
            splitter_size: 4.0,
            min_pane_size: 80.0,
            outer_edge_threshold: 32.0,
        },
        tabs: TabsMetrics {
            padding: 16.0,
            scrollable_min_width: 90.0,
            primary_indicator: 3.0,
            secondary_indicator: 2.0,
            indicator_min_width: 24.0,
        },
        control: ControlMetrics {
            button_height: 40.0,
            chip_height: 32.0,
            field_height: 56.0,
            app_bar_height: 64.0,
        },
        snackbar: SnackbarMetrics {
            padding_start: 16.0,
            action_padding: 12.0,
            action_height: 36.0,
            max_width: 600.0,
        },
        navigation: NavigationMetrics {
            bar_height: 64.0,
            bar_tall_height: 80.0,
            bar_indicator_width: 56.0,
            bar_indicator_height: 32.0,
            bar_icon_label_space: 4.0,
            bar_horizontal_indicator_height: 40.0,
            bar_horizontal_indicator_padding: 16.0,
            rail_width: 96.0,
            rail_item_space: 4.0,
            rail_top_space: 44.0,
            rail_expanded_min_width: 220.0,
            rail_expanded_max_width: 360.0,
            item_height: 56.0,
            item_padding: 16.0,
            icon_label_space: 8.0,
            drawer_width: 360.0,
            drawer_indicator_width: 336.0,
            drawer_icon_label_space: 12.0,
            drawer_corner_radius: 16.0,
            icon_size: 24.0,
        },
        sheet: SheetMetrics {
            drag_handle_width: 32.0,
            drag_handle_height: 4.0,
            drag_handle_area: 48.0,
            bottom_corner_radius: 28.0,
            bottom_max_width: 640.0,
            peek_height: 56.0,
            expanded_top_inset: 72.0,
            side_min_width: 256.0,
            side_max_width: 400.0,
            side_corner_radius: 16.0,
            side_header_height: 56.0,
            scrim_opacity: 0.32,
            drag_handle_opacity: 0.4,
            partial_fraction: 0.5,
        },
        search: SearchMetrics {
            bar_height: 56.0,
            bar_min_width: 360.0,
            bar_max_width: 720.0,
            docked_header_height: 56.0,
            full_screen_header_height: 72.0,
            docked_max_height: 240.0,
            avatar_size: 32.0,
            icon_size: 24.0,
            padding: 16.0,
            docked_corner_radius: 28.0,
        },
        fab_menu: FabMenuMetrics {
            item_height: 56.0,
            item_space: 4.0,
            item_padding: 24.0,
            icon_label_space: 8.0,
            close_size: 56.0,
            close_icon_size: 20.0,
            close_space: 8.0,
            icon_size: 24.0,
            fab_size: 56.0,
        },
        toolbar: ToolbarMetrics {
            height: 64.0,
            external_padding: 16.0,
            item_space: 4.0,
            padding: 8.0,
            icon_size: 24.0,
        },
        date_picker: DatePickerMetrics {
            width: 360.0,
            header_height: 64.0,
            nav_height: 56.0,
            weekday_height: 40.0,
            row_height: 48.0,
            day_size: 40.0,
            padding: 12.0,
            corner_radius: 28.0,
        },
        slider: SliderMetrics::MATERIAL3,
        virtual_list_row: 56.0,
        text_area_line: 24.0,
        popup_padding: 8.0,
        tree_indent: 24.0,
        button: ButtonBaseMetrics::MATERIAL3,
        icon_button: IconButtonBaseMetrics::MATERIAL3,
        field: FieldMetrics::MATERIAL3,
        otp: OtpMetrics::MATERIAL3,
        chart: ChartMetrics::MATERIAL3,
        skeleton: SkeletonMetrics::MATERIAL3,
        loading: LoadingMetrics::MATERIAL3,
        progress: ProgressMetrics::MATERIAL3,
        meter: MeterMetrics::MATERIAL3,
        kbd: KbdMetrics::MATERIAL3,
        image_preview: ImagePreviewMetrics::MATERIAL3,
        dictation: DictationMetrics::MATERIAL3,
        bezier_editor: BezierEditorMetrics::MATERIAL3,
        tooltip_box: TooltipBoxMetrics::MATERIAL3,
        hud: HudMetrics::MATERIAL3,
        list_item: ListItemMetrics::MATERIAL3,
        empty_state: EmptyStateMetrics::MATERIAL3,
        grid_card: GridCardMetrics::MATERIAL3,
        data_grid: DataGridMetrics::MATERIAL3,
        tree: TreeMetrics::MATERIAL3,
        paginator: PaginatorMetrics::MATERIAL3,
        chat: ChatMetrics::MATERIAL3,
        diff: DiffMetrics::MATERIAL3,
        find_bar: FindBarMetrics::MATERIAL3,
        rich_text: RichTextMetrics::MATERIAL3,
        description_list: DescriptionListMetrics::MATERIAL3,
        timeline: TimelineMetrics::MATERIAL3,
        breadcrumb: BreadcrumbMetrics::MATERIAL3,
        rail_compact: RailCompactMetrics::MATERIAL3,
        title_bar: TitleBarMetrics::MATERIAL3,
        toolbar_item: ToolbarItemMetrics::MATERIAL3,
        block_ui: BlockUiMetrics::MATERIAL3,
        toast: ToastMetrics::MATERIAL3,
        palette: PaletteMetrics::MATERIAL3,
        status_bar: StatusBarMetrics::MATERIAL3,
        popover: PopoverMetrics::MATERIAL3,
        inline_alert: InlineAlertMetrics::MATERIAL3,
        badge: BadgeMetrics::MATERIAL3,
        menu_bar: MenuBarMetrics::MATERIAL3,
        menu_scroll: MenuScrollMetrics::MATERIAL3,
        modal: ModalMetrics::MATERIAL3,
        tab_chrome: TabChromeMetrics::MATERIAL3,
        segmented: SegmentedMetrics::MATERIAL3,
        rating: RatingMetrics::MATERIAL3,
        chips_field: ChipsFieldMetrics::MATERIAL3,
        password_meter: PasswordMeterMetrics::MATERIAL3,
        stepper: StepperMetrics::MATERIAL3,
        select: SelectMetrics::MATERIAL3,
        suggestions: SuggestionMetrics::MATERIAL3,
        spectrum: SpectrumMetrics::MATERIAL3,
        wheel: WheelMetrics::MATERIAL3,
        switch: SwitchMetrics::MATERIAL3,
        checkbox: CheckboxMetrics::MATERIAL3,
        radio: RadioMetrics::MATERIAL3,
    };

    /// Sizes of the `MD3Glass` profile: taller controls and roomier menus.
    pub const GLASS: Self = Self {
        touch_target: 44.0,
        control: ControlMetrics {
            button_height: 44.0,
            field_height: 48.0,
            app_bar_height: 56.0,
            ..Self::MATERIAL3.control
        },
        menu: MenuMetrics {
            item_height: 44.0,
            min_width: 180.0,
            vertical_padding: 6.0,
        },
        menu_item: MenuItemMetrics {
            horizontal_padding: 16.0,
            icon_size: 20.0,
            container_corner: 10.0,
            ..Self::MATERIAL3.menu_item
        },
        button: ButtonBaseMetrics::GLASS,
        icon_button: IconButtonBaseMetrics::GLASS,
        field: FieldMetrics::GLASS,
        otp: OtpMetrics::GLASS,
        chart: ChartMetrics::GLASS,
        skeleton: SkeletonMetrics::GLASS,
        loading: LoadingMetrics::GLASS,
        progress: ProgressMetrics::GLASS,
        meter: MeterMetrics::GLASS,
        kbd: KbdMetrics::GLASS,
        image_preview: ImagePreviewMetrics::GLASS,
        dictation: DictationMetrics::GLASS,
        bezier_editor: BezierEditorMetrics::GLASS,
        tooltip_box: TooltipBoxMetrics::GLASS,
        hud: HudMetrics::GLASS,
        list_item: ListItemMetrics::GLASS,
        empty_state: EmptyStateMetrics::GLASS,
        grid_card: GridCardMetrics::GLASS,
        data_grid: DataGridMetrics::GLASS,
        tree: TreeMetrics::GLASS,
        paginator: PaginatorMetrics::GLASS,
        chat: ChatMetrics::GLASS,
        diff: DiffMetrics::GLASS,
        find_bar: FindBarMetrics::GLASS,
        rich_text: RichTextMetrics::GLASS,
        description_list: DescriptionListMetrics::GLASS,
        timeline: TimelineMetrics::GLASS,
        breadcrumb: BreadcrumbMetrics::GLASS,
        rail_compact: RailCompactMetrics::GLASS,
        title_bar: TitleBarMetrics::GLASS,
        toolbar_item: ToolbarItemMetrics::GLASS,
        block_ui: BlockUiMetrics::GLASS,
        toast: ToastMetrics::GLASS,
        palette: PaletteMetrics::GLASS,
        status_bar: StatusBarMetrics::GLASS,
        popover: PopoverMetrics::GLASS,
        inline_alert: InlineAlertMetrics::GLASS,
        badge: BadgeMetrics::GLASS,
        menu_bar: MenuBarMetrics::GLASS,
        menu_scroll: MenuScrollMetrics::GLASS,
        modal: ModalMetrics::GLASS,
        tab_chrome: TabChromeMetrics::GLASS,
        segmented: SegmentedMetrics::GLASS,
        rating: RatingMetrics::GLASS,
        chips_field: ChipsFieldMetrics::GLASS,
        password_meter: PasswordMeterMetrics::GLASS,
        stepper: StepperMetrics::GLASS,
        select: SelectMetrics::GLASS,
        suggestions: SuggestionMetrics::GLASS,
        spectrum: SpectrumMetrics::GLASS,
        wheel: WheelMetrics::GLASS,
        slider: SliderMetrics::GLASS,
        switch: SwitchMetrics::GLASS,
        checkbox: CheckboxMetrics::GLASS,
        radio: RadioMetrics::GLASS,
        tooltip: TooltipMetrics { height: 28.0 },
        window: WindowMetrics {
            titlebar_height: 44.0,
            ..Self::MATERIAL3.window
        },
        dock: DockMetrics {
            tab_bar_height: 36.0,
            tab_close_size: 20.0,
            ..Self::MATERIAL3.dock
        },
        tabs: TabsMetrics {
            padding: 16.0,
            primary_indicator: 3.0,
            secondary_indicator: 2.0,
            ..Self::MATERIAL3.tabs
        },
        snackbar: SnackbarMetrics {
            padding_start: 16.0,
            action_padding: 12.0,
            action_height: 36.0,
            ..Self::MATERIAL3.snackbar
        },
        navigation: NavigationMetrics {
            bar_height: 60.0,
            bar_tall_height: 76.0,
            bar_indicator_width: 52.0,
            rail_width: 96.0,
            rail_item_space: 4.0,
            item_height: 48.0,
            item_padding: 14.0,
            drawer_width: 340.0,
            drawer_indicator_width: 316.0,
            drawer_corner_radius: 12.0,
            icon_size: 22.0,
            ..Self::MATERIAL3.navigation
        },
        sheet: SheetMetrics {
            drag_handle_width: 36.0,
            drag_handle_height: 5.0,
            bottom_corner_radius: 20.0,
            side_corner_radius: 14.0,
            side_header_height: 52.0,
            ..Self::MATERIAL3.sheet
        },
        search: SearchMetrics {
            bar_height: 48.0,
            docked_header_height: 48.0,
            docked_corner_radius: 24.0,
            padding: 14.0,
            ..Self::MATERIAL3.search
        },
        fab_menu: FabMenuMetrics {
            item_height: 52.0,
            item_space: 4.0,
            item_padding: 20.0,
            close_size: 52.0,
            ..Self::MATERIAL3.fab_menu
        },
        toolbar: ToolbarMetrics {
            height: 56.0,
            external_padding: 16.0,
            item_space: 6.0,
            padding: 8.0,
            icon_size: 22.0,
        },
        virtual_list_row: 48.0,
        text_area_line: 24.0,
        popup_padding: 6.0,
        tree_indent: 20.0,
        date_picker: DatePickerMetrics {
            header_height: 56.0,
            nav_height: 48.0,
            weekday_height: 36.0,
            row_height: 44.0,
            day_size: 36.0,
            padding: 12.0,
            corner_radius: 20.0,
            ..Self::MATERIAL3.date_picker
        },
    };

    /// Sizes of the `MD3Crisp` profile: compact controls.
    pub const CRISP: Self = Self {
        touch_target: 40.0,
        control: ControlMetrics {
            button_height: 32.0,
            chip_height: 28.0,
            field_height: 36.0,
            app_bar_height: 48.0,
        },
        menu: MenuMetrics {
            item_height: 36.0,
            min_width: 120.0,
            vertical_padding: 4.0,
        },
        menu_item: MenuItemMetrics {
            icon_size: 20.0,
            icon_gap: 8.0,
            divider_spacing: 4.0,
            ..Self::MATERIAL3.menu_item
        },
        button: ButtonBaseMetrics::CRISP,
        icon_button: IconButtonBaseMetrics::CRISP,
        field: FieldMetrics::CRISP,
        otp: OtpMetrics::CRISP,
        chart: ChartMetrics::CRISP,
        skeleton: SkeletonMetrics::CRISP,
        loading: LoadingMetrics::CRISP,
        progress: ProgressMetrics::CRISP,
        meter: MeterMetrics::CRISP,
        kbd: KbdMetrics::CRISP,
        image_preview: ImagePreviewMetrics::CRISP,
        dictation: DictationMetrics::CRISP,
        bezier_editor: BezierEditorMetrics::CRISP,
        tooltip_box: TooltipBoxMetrics::CRISP,
        hud: HudMetrics::CRISP,
        list_item: ListItemMetrics::CRISP,
        empty_state: EmptyStateMetrics::CRISP,
        grid_card: GridCardMetrics::CRISP,
        data_grid: DataGridMetrics::CRISP,
        tree: TreeMetrics::CRISP,
        paginator: PaginatorMetrics::CRISP,
        chat: ChatMetrics::CRISP,
        diff: DiffMetrics::CRISP,
        find_bar: FindBarMetrics::CRISP,
        rich_text: RichTextMetrics::CRISP,
        description_list: DescriptionListMetrics::CRISP,
        timeline: TimelineMetrics::CRISP,
        breadcrumb: BreadcrumbMetrics::CRISP,
        rail_compact: RailCompactMetrics::CRISP,
        title_bar: TitleBarMetrics::CRISP,
        toolbar_item: ToolbarItemMetrics::CRISP,
        block_ui: BlockUiMetrics::CRISP,
        toast: ToastMetrics::CRISP,
        palette: PaletteMetrics::CRISP,
        status_bar: StatusBarMetrics::CRISP,
        popover: PopoverMetrics::CRISP,
        inline_alert: InlineAlertMetrics::CRISP,
        badge: BadgeMetrics::CRISP,
        menu_bar: MenuBarMetrics::CRISP,
        menu_scroll: MenuScrollMetrics::CRISP,
        modal: ModalMetrics::CRISP,
        tab_chrome: TabChromeMetrics::CRISP,
        segmented: SegmentedMetrics::CRISP,
        rating: RatingMetrics::CRISP,
        chips_field: ChipsFieldMetrics::CRISP,
        password_meter: PasswordMeterMetrics::CRISP,
        stepper: StepperMetrics::CRISP,
        select: SelectMetrics::CRISP,
        suggestions: SuggestionMetrics::CRISP,
        spectrum: SpectrumMetrics::CRISP,
        wheel: WheelMetrics::CRISP,
        slider: SliderMetrics::CRISP,
        switch: SwitchMetrics::CRISP,
        checkbox: CheckboxMetrics::CRISP,
        radio: RadioMetrics::CRISP,
        tooltip: TooltipMetrics { height: 22.0 },
        window: WindowMetrics {
            titlebar_height: 32.0,
            ..Self::MATERIAL3.window
        },
        dock: DockMetrics {
            tab_bar_height: 30.0,
            tab_close_size: 16.0,
            ..Self::MATERIAL3.dock
        },
        tabs: TabsMetrics {
            padding: 12.0,
            primary_indicator: 2.0,
            secondary_indicator: 2.0,
            ..Self::MATERIAL3.tabs
        },
        snackbar: SnackbarMetrics {
            padding_start: 12.0,
            action_padding: 8.0,
            action_height: 28.0,
            ..Self::MATERIAL3.snackbar
        },
        navigation: NavigationMetrics {
            bar_height: 48.0,
            bar_tall_height: 64.0,
            bar_indicator_width: 48.0,
            rail_width: 72.0,
            rail_item_space: 2.0,
            item_height: 32.0,
            item_padding: 10.0,
            drawer_width: 300.0,
            drawer_indicator_width: 284.0,
            drawer_corner_radius: 4.0,
            icon_size: 20.0,
            ..Self::MATERIAL3.navigation
        },
        sheet: SheetMetrics {
            drag_handle_width: 32.0,
            drag_handle_height: 4.0,
            bottom_corner_radius: 8.0,
            side_corner_radius: 8.0,
            side_header_height: 40.0,
            ..Self::MATERIAL3.sheet
        },
        search: SearchMetrics {
            bar_height: 36.0,
            docked_header_height: 36.0,
            docked_corner_radius: 8.0,
            padding: 10.0,
            ..Self::MATERIAL3.search
        },
        fab_menu: FabMenuMetrics {
            item_height: 40.0,
            item_space: 2.0,
            item_padding: 16.0,
            close_size: 40.0,
            ..Self::MATERIAL3.fab_menu
        },
        toolbar: ToolbarMetrics {
            height: 44.0,
            external_padding: 8.0,
            item_space: 2.0,
            padding: 4.0,
            icon_size: 20.0,
        },
        virtual_list_row: 36.0,
        text_area_line: 24.0,
        popup_padding: 4.0,
        tree_indent: 16.0,
        date_picker: DatePickerMetrics {
            header_height: 44.0,
            nav_height: 40.0,
            weekday_height: 28.0,
            row_height: 32.0,
            day_size: 28.0,
            padding: 8.0,
            corner_radius: 8.0,
            ..Self::MATERIAL3.date_picker
        },
    };

    /// Sizes of the `MD3Minimal` profile.
    pub const MINIMAL: Self = Self {
        touch_target: 40.0,
        control: ControlMetrics {
            button_height: 36.0,
            chip_height: 28.0,
            field_height: 40.0,
            app_bar_height: 56.0,
        },
        menu: MenuMetrics {
            item_height: 36.0,
            vertical_padding: 4.0,
            ..Self::MATERIAL3.menu
        },
        menu_item: MenuItemMetrics {
            icon_size: 20.0,
            icon_gap: 8.0,
            ..Self::MATERIAL3.menu_item
        },
        button: ButtonBaseMetrics::MINIMAL,
        icon_button: IconButtonBaseMetrics::MINIMAL,
        field: FieldMetrics::MINIMAL,
        otp: OtpMetrics::MINIMAL,
        chart: ChartMetrics::MINIMAL,
        skeleton: SkeletonMetrics::MINIMAL,
        loading: LoadingMetrics::MINIMAL,
        progress: ProgressMetrics::MINIMAL,
        meter: MeterMetrics::MINIMAL,
        kbd: KbdMetrics::MINIMAL,
        image_preview: ImagePreviewMetrics::MINIMAL,
        dictation: DictationMetrics::MINIMAL,
        bezier_editor: BezierEditorMetrics::MINIMAL,
        tooltip_box: TooltipBoxMetrics::MINIMAL,
        hud: HudMetrics::MINIMAL,
        list_item: ListItemMetrics::MINIMAL,
        empty_state: EmptyStateMetrics::MINIMAL,
        grid_card: GridCardMetrics::MINIMAL,
        data_grid: DataGridMetrics::MINIMAL,
        tree: TreeMetrics::MINIMAL,
        paginator: PaginatorMetrics::MINIMAL,
        chat: ChatMetrics::MINIMAL,
        diff: DiffMetrics::MINIMAL,
        find_bar: FindBarMetrics::MINIMAL,
        rich_text: RichTextMetrics::MINIMAL,
        description_list: DescriptionListMetrics::MINIMAL,
        timeline: TimelineMetrics::MINIMAL,
        breadcrumb: BreadcrumbMetrics::MINIMAL,
        rail_compact: RailCompactMetrics::MINIMAL,
        title_bar: TitleBarMetrics::MINIMAL,
        toolbar_item: ToolbarItemMetrics::MINIMAL,
        block_ui: BlockUiMetrics::MINIMAL,
        toast: ToastMetrics::MINIMAL,
        palette: PaletteMetrics::MINIMAL,
        status_bar: StatusBarMetrics::MINIMAL,
        popover: PopoverMetrics::MINIMAL,
        inline_alert: InlineAlertMetrics::MINIMAL,
        badge: BadgeMetrics::MINIMAL,
        menu_bar: MenuBarMetrics::MINIMAL,
        menu_scroll: MenuScrollMetrics::MINIMAL,
        modal: ModalMetrics::MINIMAL,
        tab_chrome: TabChromeMetrics::MINIMAL,
        segmented: SegmentedMetrics::MINIMAL,
        rating: RatingMetrics::MINIMAL,
        chips_field: ChipsFieldMetrics::MINIMAL,
        password_meter: PasswordMeterMetrics::MINIMAL,
        stepper: StepperMetrics::MINIMAL,
        select: SelectMetrics::MINIMAL,
        suggestions: SuggestionMetrics::MINIMAL,
        spectrum: SpectrumMetrics::MINIMAL,
        wheel: WheelMetrics::MINIMAL,
        slider: SliderMetrics::MINIMAL,
        switch: SwitchMetrics::MINIMAL,
        checkbox: CheckboxMetrics::MINIMAL,
        radio: RadioMetrics::MINIMAL,
        tooltip: TooltipMetrics { height: 24.0 },
        window: WindowMetrics {
            titlebar_height: 36.0,
            ..Self::MATERIAL3.window
        },
        dock: DockMetrics {
            tab_bar_height: 32.0,
            tab_close_size: 16.0,
            ..Self::MATERIAL3.dock
        },
        tabs: TabsMetrics {
            padding: 14.0,
            primary_indicator: 2.0,
            secondary_indicator: 2.0,
            ..Self::MATERIAL3.tabs
        },
        snackbar: SnackbarMetrics {
            padding_start: 16.0,
            action_padding: 10.0,
            action_height: 32.0,
            ..Self::MATERIAL3.snackbar
        },
        navigation: NavigationMetrics {
            bar_height: 56.0,
            bar_tall_height: 72.0,
            bar_indicator_width: 48.0,
            rail_width: 80.0,
            rail_item_space: 4.0,
            item_height: 40.0,
            item_padding: 12.0,
            drawer_width: 320.0,
            drawer_indicator_width: 300.0,
            drawer_corner_radius: 8.0,
            icon_size: 20.0,
            ..Self::MATERIAL3.navigation
        },
        sheet: SheetMetrics {
            drag_handle_width: 32.0,
            drag_handle_height: 4.0,
            bottom_corner_radius: 12.0,
            side_corner_radius: 8.0,
            side_header_height: 48.0,
            ..Self::MATERIAL3.sheet
        },
        search: SearchMetrics {
            bar_height: 44.0,
            docked_header_height: 44.0,
            docked_corner_radius: 12.0,
            padding: 12.0,
            ..Self::MATERIAL3.search
        },
        fab_menu: FabMenuMetrics {
            item_height: 48.0,
            item_space: 4.0,
            item_padding: 20.0,
            close_size: 48.0,
            ..Self::MATERIAL3.fab_menu
        },
        toolbar: ToolbarMetrics {
            height: 52.0,
            external_padding: 12.0,
            item_space: 4.0,
            padding: 6.0,
            icon_size: 20.0,
        },
        virtual_list_row: 44.0,
        text_area_line: 24.0,
        popup_padding: 6.0,
        tree_indent: 20.0,
        date_picker: DatePickerMetrics {
            header_height: 48.0,
            nav_height: 44.0,
            weekday_height: 32.0,
            row_height: 40.0,
            day_size: 32.0,
            padding: 12.0,
            corner_radius: 12.0,
            ..Self::MATERIAL3.date_picker
        },
    };

    /// Virtual list, text area, popup and tree sizes, kept apart so [`Self::entries`] keeps its array length.
    pub fn r9_entries(&self) -> [(&'static str, f32); 4] {
        [
            ("virtual-list-row", self.virtual_list_row),
            ("text-area-line", self.text_area_line),
            ("popup-padding", self.popup_padding),
            ("tree-indent", self.tree_indent),
        ]
    }

    /// Slider sizes, kept apart so [`Self::entries`] keeps its length.
    pub fn slider_entries(&self) -> [(&'static str, f32); 4] {
        let s = &self.slider;
        [
            ("slider-track-height", s.track_height),
            ("slider-handle-width", s.handle_width),
            ("slider-handle-pressed-width", s.handle_pressed_width),
            ("slider-handle-height", s.handle_height),
        ]
    }

    /// Menu item sizes, kept apart so [`Self::entries`] keeps its length.
    pub fn menu_item_entries(&self) -> [(&'static str, f32); 7] {
        let m = &self.menu_item;
        [
            ("menu-max-width", m.max_width),
            ("menu-item-horizontal-padding", m.horizontal_padding),
            ("menu-item-icon-size", m.icon_size),
            ("menu-item-icon-gap", m.icon_gap),
            ("menu-item-trailing-gap", m.trailing_gap),
            ("menu-divider-spacing", m.divider_spacing),
            ("menu-container-corner", m.container_corner),
        ]
    }

    /// `name → value (dp)` pairs, used by [`DesignTokens::to_css_vars`](crate::DesignTokens::to_css_vars).
    pub fn entries(&self) -> [(&'static str, f32); 90] {
        [
            ("touch-target", self.touch_target),
            ("menu-item-height", self.menu.item_height),
            ("menu-min-width", self.menu.min_width),
            ("menu-vertical-padding", self.menu.vertical_padding),
            ("tooltip-height", self.tooltip.height),
            ("window-titlebar-height", self.window.titlebar_height),
            ("window-resize-handle", self.window.resize_handle),
            ("dock-tab-bar-height", self.dock.tab_bar_height),
            ("dock-tab-min-width", self.dock.tab_min_width),
            ("dock-tab-max-width", self.dock.tab_max_width),
            ("dock-tab-close-size", self.dock.tab_close_size),
            ("dock-splitter-size", self.dock.splitter_size),
            ("dock-min-pane-size", self.dock.min_pane_size),
            ("dock-outer-edge-threshold", self.dock.outer_edge_threshold),
            ("tabs-padding", self.tabs.padding),
            ("tabs-scrollable-min-width", self.tabs.scrollable_min_width),
            ("tabs-primary-indicator", self.tabs.primary_indicator),
            ("tabs-secondary-indicator", self.tabs.secondary_indicator),
            ("tabs-indicator-min-width", self.tabs.indicator_min_width),
            ("control-button-height", self.control.button_height),
            ("control-chip-height", self.control.chip_height),
            ("control-field-height", self.control.field_height),
            ("control-app-bar-height", self.control.app_bar_height),
            ("snackbar-padding-start", self.snackbar.padding_start),
            ("snackbar-action-padding", self.snackbar.action_padding),
            ("snackbar-action-height", self.snackbar.action_height),
            ("snackbar-max-width", self.snackbar.max_width),
            ("nav-bar-height", self.navigation.bar_height),
            ("nav-bar-tall-height", self.navigation.bar_tall_height),
            (
                "nav-bar-indicator-width",
                self.navigation.bar_indicator_width,
            ),
            (
                "nav-bar-indicator-height",
                self.navigation.bar_indicator_height,
            ),
            (
                "nav-bar-icon-label-space",
                self.navigation.bar_icon_label_space,
            ),
            (
                "nav-bar-horizontal-indicator-height",
                self.navigation.bar_horizontal_indicator_height,
            ),
            (
                "nav-bar-horizontal-indicator-padding",
                self.navigation.bar_horizontal_indicator_padding,
            ),
            ("nav-rail-width", self.navigation.rail_width),
            ("nav-rail-item-space", self.navigation.rail_item_space),
            ("nav-rail-top-space", self.navigation.rail_top_space),
            (
                "nav-rail-expanded-min-width",
                self.navigation.rail_expanded_min_width,
            ),
            (
                "nav-rail-expanded-max-width",
                self.navigation.rail_expanded_max_width,
            ),
            ("nav-item-height", self.navigation.item_height),
            ("nav-item-padding", self.navigation.item_padding),
            ("nav-icon-label-space", self.navigation.icon_label_space),
            ("nav-drawer-width", self.navigation.drawer_width),
            (
                "nav-drawer-indicator-width",
                self.navigation.drawer_indicator_width,
            ),
            (
                "nav-drawer-icon-label-space",
                self.navigation.drawer_icon_label_space,
            ),
            (
                "nav-drawer-corner-radius",
                self.navigation.drawer_corner_radius,
            ),
            ("nav-icon-size", self.navigation.icon_size),
            ("sheet-drag-handle-width", self.sheet.drag_handle_width),
            ("sheet-drag-handle-height", self.sheet.drag_handle_height),
            ("sheet-drag-handle-area", self.sheet.drag_handle_area),
            (
                "sheet-bottom-corner-radius",
                self.sheet.bottom_corner_radius,
            ),
            ("sheet-bottom-max-width", self.sheet.bottom_max_width),
            ("sheet-peek-height", self.sheet.peek_height),
            ("sheet-expanded-top-inset", self.sheet.expanded_top_inset),
            ("sheet-side-min-width", self.sheet.side_min_width),
            ("sheet-side-max-width", self.sheet.side_max_width),
            ("sheet-side-corner-radius", self.sheet.side_corner_radius),
            ("sheet-side-header-height", self.sheet.side_header_height),
            ("search-bar-height", self.search.bar_height),
            ("search-bar-min-width", self.search.bar_min_width),
            ("search-bar-max-width", self.search.bar_max_width),
            (
                "search-docked-header-height",
                self.search.docked_header_height,
            ),
            (
                "search-full-screen-header-height",
                self.search.full_screen_header_height,
            ),
            ("search-docked-max-height", self.search.docked_max_height),
            ("search-avatar-size", self.search.avatar_size),
            ("search-icon-size", self.search.icon_size),
            ("search-padding", self.search.padding),
            (
                "search-docked-corner-radius",
                self.search.docked_corner_radius,
            ),
            ("fab-menu-item-height", self.fab_menu.item_height),
            ("fab-menu-item-space", self.fab_menu.item_space),
            ("fab-menu-item-padding", self.fab_menu.item_padding),
            ("fab-menu-icon-label-space", self.fab_menu.icon_label_space),
            ("fab-menu-close-size", self.fab_menu.close_size),
            ("fab-menu-close-icon-size", self.fab_menu.close_icon_size),
            ("fab-menu-close-space", self.fab_menu.close_space),
            ("fab-menu-icon-size", self.fab_menu.icon_size),
            ("fab-menu-fab-size", self.fab_menu.fab_size),
            ("toolbar-height", self.toolbar.height),
            ("toolbar-external-padding", self.toolbar.external_padding),
            ("toolbar-item-space", self.toolbar.item_space),
            ("toolbar-padding", self.toolbar.padding),
            ("toolbar-icon-size", self.toolbar.icon_size),
            ("date-picker-width", self.date_picker.width),
            ("date-picker-header-height", self.date_picker.header_height),
            ("date-picker-nav-height", self.date_picker.nav_height),
            (
                "date-picker-weekday-height",
                self.date_picker.weekday_height,
            ),
            ("date-picker-row-height", self.date_picker.row_height),
            ("date-picker-day-size", self.date_picker.day_size),
            ("date-picker-padding", self.date_picker.padding),
            ("date-picker-corner-radius", self.date_picker.corner_radius),
        ]
    }
}

impl Default for ComponentMetrics {
    fn default() -> Self {
        Self::MATERIAL3
    }
}

#[cfg(test)]
mod touch_target_tests {
    #[test]
    fn touch_target_has_one_source() {
        assert_eq!(
            super::MATERIAL3_TOUCH_TARGET_DP.to_bits(),
            crate::tokens::MIN_TOUCH_TARGET_DP.to_bits()
        );
        assert_eq!(
            crate::tokens::MIN_TOUCH_TARGET_DP.to_bits(),
            48.0_f32.to_bits()
        );
    }
}
