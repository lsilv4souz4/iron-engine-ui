//! Component metrics: the sizes that used to live as constants inside the
//! widgets (menu item height, title bar height, resize handle, docking tab
//! bar…). All values are logical dp at **standard density**; widgets apply
//! density and text scale through [`UiMetrics`](crate::UiMetrics) exactly as
//! before, so the Material 3 defaults below reproduce the previous pixels.
//!
//! Change them through [`DesignConfig::components`](crate::DesignConfig) and
//! every component that reads the theme follows.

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
}

impl SliderMetrics {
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
        slider: SliderMetrics {
            track_height: 16.0,
            handle_width: 4.0,
            handle_pressed_width: 2.0,
            handle_height: 44.0,
        },
        virtual_list_row: 56.0,
        text_area_line: 24.0,
        popup_padding: 8.0,
        tree_indent: 24.0,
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
