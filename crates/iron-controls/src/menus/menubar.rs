//! # Menu bar
//!
//! [`Md3MenuBar`] is a menu bar drawn on the canvas (no native
//! system menu), with submenus, checkboxes and radios, mnemonics and
//! accelerators.
//!
//! - Model: one [`MenuModel`] per top-level menu (`"&File"`), with
//!   [`Md3MenuItem`] items (submenus via `with_submenu`, `checkbox`, `radio`,
//!   `separator`, `disabled`, `with_accelerator(KeyChord)`).
//! - Keyboard (APG menubar): Left/Right move between the top-level menus (wrapping
//!   around); Down, Enter and Space open on the first item, Up opens on the
//!   last; inside the menu the [`menu_cascade`](super::menu_cascade) machine applies:
//!   Right on an item with a submenu opens it, Left/Escape close one level,
//!   Right/Left at the first level switch the top-level menu, Home/End,
//!   type-ahead search and mnemonics. Tab closes and lets focus proceed.
//! - Alt alone (on release, if no other key or click came while
//!   Alt was pressed) or F10 moves focus to the bar and shows the
//!   mnemonics; Alt again, F10 or Escape return focus to whoever had it
//!   (to no widget, if nobody had). Alt+letter opens the menu of the
//!   mnemonic from anywhere in the window.
//! - Accelerators live in a global [`ShortcutRegistry`] and fire
//!   [`Md3MenuBar::with_on_action`] even with the menus closed (via
//!   [`Widget::handle_global_shortcut`]); checkboxes and radios change state.
//! - Pointer: a click opens/closes; with a menu open, hovering over another
//!   title switches the menu; submenus open on hover with a safe triangle.
//! - Submenus via [`Anchored::SUBMENU`](iron_engine_core::core::anchored::Anchored)
//!   inside the window (flips and clamps); the first level via `MENU`.
//! - Accessibility: `MenuBar` with the titles as `MenuItem` (`has_popup`,
//!   `expanded`), one `Menu` per open level and `MenuItem`,
//!   `MenuItemCheckBox` and `MenuItemRadio` items; the lit item is the active descendant.

use iron_engine_core::core::keyboard::vk;
use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::Cell;
use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::anchored::Anchored;
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::interaction::{
    key_event_focus, request_focus, request_focus_after_layout, request_focus_clear, WidgetHitBox,
};
use iron_engine_core::core::keyboard::{
    KeyChord, KeyCode, RovingFocus, ShortcutRegistry, ShortcutScope, TypeAhead,
};
use iron_engine_core::core::metrics::{TypeRole, TypeStyle, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::menu::{Md3MenuItem, MenuItemKind};
use super::menu_cascade::{
    activate_path, active_id, cascade_hot, cascade_link, find_item, find_item_mut, level_nodes,
    level_size, paint_cascade, paint_cascade_text, parse_mnemonic, push_popup_hit_boxes,
    toggle_by_id, Highlight, LevelRoot, MenuCascade, MenuIds, MenuMetrics, MenuOutcome, MenuRowKey,
    RowFade,
};
use super::menu_nav::search_labels;
use super::native_menu;
use crate::widget_kit::expressive_support::{
    activation_code, shape, state_layer, styled_label_command, styled_text_width, ActivationKey,
};
use crate::widget_kit::menu_nodes::link_trigger;
use crate::widget_kit::state_fade::StateMix;
use iron_platform::{NativeCheck, NativeMenu, NativeMenuItem};
use md3_design::app_style::{InteractionState, StyleSlot};

type ActionCallback = dyn Fn(&str);

const KEY_ALT: u32 = vk::Alt;
const KEY_F10: u32 = vk::F10;

/// A top-level menu of the bar: label with a mnemonic and items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuModel {
    /// Label; `&` marks the mnemonic (`"&File"`).
    pub label: String,
    /// Menu items.
    pub items: Vec<Md3MenuItem>,
    /// Whether the menu is disabled.
    pub disabled: bool,
}

impl MenuModel {
    /// Creates a menu with a label and items.
    pub fn new(label: impl Into<String>, items: Vec<Md3MenuItem>) -> Self {
        Self {
            label: label.into(),
            items,
            disabled: false,
        }
    }

    with_disabled_builder!(
        /// Sets whether the menu is disabled.
        field disabled
    );
}

/// Menu bar on the canvas (see the module).
///
/// ```ignore
/// let bar = Md3MenuBar::new(vec![
///     MenuModel::new("&File", vec![
///         Md3MenuItem::new("new", "&New").with_accelerator(KeyChord::parse("Ctrl+N")?),
///         Md3MenuItem::separator(),
///         Md3MenuItem::new("quit", "Sa&ir"),
///     ]),
/// ])
/// .with_on_action(|id| println!("{id}"));
/// ```
pub struct Md3MenuBar {
    id: WidgetId,
    retained: Retained,
    metrics: UiMetrics,
    strings: &'static UiStrings,
    menus: Vec<MenuModel>,
    /// Title with keyboard focus (roving).
    focus: usize,
    focused: bool,
    hovered_title: Option<usize>,
    open: Option<usize>,
    cascade: MenuCascade,
    typeahead: TypeAhead,
    shortcuts: ShortcutRegistry<String>,
    conflicts: Vec<KeyChord>,
    on_action: Option<Rc<ActionCallback>>,
    /// Who had focus when Alt/mnemonic brought up the bar.
    restore: Option<WidgetId>,
    /// Entered by keyboard with nothing focused: leaving leaves focus on no widget.
    clear_on_exit: bool,
    show_mnemonics: bool,
    /// Text direction.
    rtl: bool,
    last_action: Option<String>,
    bar_rect: Cell<LayoutRect>,
    viewport: Cell<LayoutRect>,
    title_ids: Vec<WidgetId>,
    ids: MenuIds,
    /// Menus in the system bar when the platform has one.
    native: bool,
    /// Glass on the navigation layer (open menus), read from the layout
    /// context.
    glass: bool,
    /// Floating surfaces of the last overlay paint (they become glass).
    surfaces: crate::widget_kit::glass_chrome::SurfaceMarks,
    /// Explicit changes over the theme's `MenuBar` slot (the strip); its
    /// state patches style the titles and the menu rows (`MenuItem` slot).
    style: crate::widget_kit::style::StyleOverride,
    /// Style by state of the titles of the bar, keyed by title index.
    titles: RowFade<usize>,
    /// Style by state of the rows of the open menu.
    rows: RowFade<MenuRowKey>,
}

impl std::fmt::Debug for Md3MenuBar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3MenuBar")
            .field("menus", &self.menus.len())
            .field("open", &self.open)
            .field("focus", &self.focus)
            .finish_non_exhaustive()
    }
}

fn native_items(
    items: &[Md3MenuItem],
    chords: &mut Vec<(String, KeyChord)>,
) -> Vec<NativeMenuItem> {
    items
        .iter()
        .map(|item| {
            let label = parse_mnemonic(&item.label).text;
            if item.kind == MenuItemKind::Separator {
                return NativeMenuItem::Separator;
            }
            if !item.children.is_empty() {
                return NativeMenuItem::Submenu {
                    label,
                    enabled: !item.is_disabled,
                    items: native_items(&item.children, chords),
                };
            }
            if let Some(chord) = item.accelerator {
                chords.push((item.id.clone(), chord));
            }
            NativeMenuItem::Action {
                id: item.id.clone(),
                label,
                shortcut: item.accelerator.map(native_menu::shortcut_of),
                enabled: !item.is_disabled,
                check: match item.kind {
                    MenuItemKind::Check => NativeCheck::Check(item.checked),
                    MenuItemKind::Radio => NativeCheck::Radio(item.checked),
                    _ => NativeCheck::None,
                },
            }
        })
        .collect()
}

fn collect_accelerators(items: &[Md3MenuItem], out: &mut Vec<(KeyChord, String)>) {
    for item in items {
        if let Some(chord) = item.accelerator {
            out.push((chord, item.id.clone()));
        }
        collect_accelerators(&item.children, out);
    }
}

impl Md3MenuBar {
    /// Creates the menu bar with the given menus.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(menus: Vec<MenuModel>) -> Self {
        let mut accelerators = Vec::new();
        for menu in &menus {
            collect_accelerators(&menu.items, &mut accelerators);
        }
        let mut shortcuts = ShortcutRegistry::new();
        let mut conflicts = Vec::new();
        for (chord, id) in accelerators {
            if shortcuts
                .register(chord, ShortcutScope::Global, id)
                .is_err()
            {
                conflicts.push(chord);
            }
        }
        let title_ids = menus.iter().map(|_| WidgetId::next()).collect();
        Self {
            id: WidgetId::next(),
            retained: Retained::new(),
            metrics: UiMetrics::default(),
            strings: UiStrings::of(Locale::default()),
            menus,
            focus: 0,
            focused: false,
            hovered_title: None,
            open: None,
            cascade: MenuCascade::default(),
            typeahead: TypeAhead::default(),
            shortcuts,
            conflicts,
            on_action: None,
            restore: None,
            clear_on_exit: false,
            show_mnemonics: false,
            rtl: false,
            last_action: None,
            bar_rect: Cell::new(LayoutRect::default()),
            viewport: Cell::new(LayoutRect::default()),
            title_ids,
            ids: MenuIds::default(),
            native: false,
            glass: false,
            surfaces: Default::default(),
            style: Default::default(),
            titles: RowFade::default(),
            rows: RowFade::default(),
        }
    }

    crate::style_override_builders!();

    /// Called with the id of the activated item (click, keyboard or accelerator).
    pub fn with_on_action(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_action = Some(Rc::new(callback));
        self
    }

    /// Shows the menus in the system bar when the platform has one
    /// (macOS). The bar disappears from the window, the items still fire
    /// [`Self::with_on_action`] and the shortcuts keep working through the keyboard. On other
    /// platforms nothing changes. Defaults to `false`; use on only one bar per window.
    pub fn with_native_menu(mut self, native: bool) -> Self {
        self.set_native_menu(native);
        self
    }

    /// Turns [`Self::with_native_menu`] on or off.
    pub fn set_native_menu(&mut self, native: bool) {
        if self.native == native {
            return;
        }
        if self.native {
            native_menu::withdraw();
        }
        self.native = native;
        self.retained.mark(Dirty::LAYOUT);
    }

    /// `true` when the menus are in the system bar (requested by
    /// [`Self::with_native_menu`] and supported by the platform).
    pub fn is_native_menu(&self) -> bool {
        self.native && native_menu::native_menu_supported()
    }

    /// Menus of the bar.
    pub fn menus(&self) -> &[MenuModel] {
        &self.menus
    }

    /// Index of the open top-level menu.
    pub fn open_menu(&self) -> Option<usize> {
        self.open
    }

    /// Open levels (0 with everything closed; 1 with the top-level menu; +1 per submenu).
    pub fn open_depth(&self) -> usize {
        self.cascade.levels.len()
    }

    /// Lit item at the deepest level: (level, index).
    pub fn active_item(&self) -> Option<(usize, usize)> {
        self.cascade.active()
    }

    /// Label (without `&`) of the lit item at the deepest level.
    pub fn active_label(&self) -> Option<String> {
        let (depth, index) = self.cascade.active()?;
        let menu = self.menus.get(self.open?)?;
        let items = super::menu_cascade::items_at(&menu.items, &self.cascade.path(depth));
        items.get(index).map(|i| parse_mnemonic(&i.label).text)
    }

    /// Title with keyboard focus.
    pub fn focused_title(&self) -> usize {
        self.focus
    }

    /// Whether the bar has focus.
    pub fn is_focused(&self) -> bool {
        self.focused
    }

    /// The mnemonics are underlined (bar brought up by the keyboard).
    pub fn shows_mnemonics(&self) -> bool {
        self.show_mnemonics
    }

    /// Last activated item.
    pub fn last_action(&self) -> Option<&str> {
        self.last_action.as_deref()
    }

    /// State of a checkbox or radio, in any menu.
    pub fn is_checked(&self, id: &str) -> bool {
        self.menus
            .iter()
            .find_map(|m| find_item(&m.items, id))
            .is_some_and(|i| i.checked)
    }

    /// Enables or disables an item (accelerators of disabled items do not fire).
    /// Marks the menubar for painting only when the value changes.
    pub fn set_item_disabled(&mut self, id: &str, disabled: bool) {
        for menu in &mut self.menus {
            if let Some(item) = find_item_mut(&mut menu.items, id) {
                if item.is_disabled != disabled {
                    item.is_disabled = disabled;
                    self.retained.mark(Dirty::PAINT);
                }
            }
        }
        self.sync_native();
    }

    /// Repeated chords in the tree (the first registered wins).
    pub fn accelerator_conflicts(&self) -> &[KeyChord] {
        &self.conflicts
    }

    /// Registered shortcuts (chord → item id).
    pub fn shortcuts(&self) -> &ShortcutRegistry<String> {
        &self.shortcuts
    }

    /// Rectangles of the open levels in the last known geometry.
    pub fn menu_rects(&self) -> Vec<LayoutRect> {
        self.placed_levels(self.bar_rect.get(), self.viewport.get())
    }

    /// Rectangles of the titles within the bar `rect`.
    pub fn title_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        let style = self.label_style();
        let mut x = rect.x + self.metrics.components().menu_bar.bar_inset;
        self.menus
            .iter()
            .map(|m| {
                let w = styled_text_width(&parse_mnemonic(&m.label).text, &style)
                    + self.metrics.components().menu_bar.title_padding * 2.0;
                let r = LayoutRect::new(
                    x,
                    rect.y + self.metrics.components().menu_bar.bar_inset,
                    w,
                    (rect.height - self.metrics.components().menu_bar.bar_inset * 2.0).max(0.0),
                );
                x += w;
                r
            })
            .collect()
    }

    fn label_style(&self) -> TypeStyle {
        self.metrics.type_style(TypeRole::LabelLarge)
    }

    fn mm(&self) -> MenuMetrics {
        MenuMetrics::new(self.metrics)
    }

    fn placed_levels(&self, bar: LayoutRect, viewport: LayoutRect) -> Vec<LayoutRect> {
        let Some(open) = self.open else {
            return Vec::new();
        };
        let Some(menu) = self.menus.get(open) else {
            return Vec::new();
        };
        let mm = self.mm();
        let Some(title) = self.title_rects(bar).get(open).copied() else {
            return Vec::new();
        };
        let size = level_size(&menu.items, &mm);
        let first = Anchored::MENU.resolve(title, size, viewport, self.rtl).rect;
        self.cascade.place(&menu.items, first, viewport, &mm)
    }

    /// The interaction state title `i` is painted in: the open title is
    /// `selected`; a title with no enabled item is only `disabled`.
    fn title_state(&self, i: usize) -> InteractionState {
        let base = InteractionState::REST.selected(self.open == Some(i));
        if !self.enabled(i) {
            return base.disabled(true);
        }
        // The title the keyboard is on, while the focus shows, is hovered
        // and focused; the one under the pointer is hovered.
        let key = self.key_title() == Some(i);
        base.hovered(key || self.hovered_title == Some(i))
            .focused(key)
    }

    /// The title with keyboard focus, while the focus shows.
    fn key_title(&self) -> Option<usize> {
        (self.focused && iron_engine_core::core::interaction::focus_visible()).then_some(self.focus)
    }

    /// The hot title for the style by state: the one under the pointer, else
    /// the one with keyboard focus.
    fn hot_title(&self) -> Option<(usize, InteractionState)> {
        let i = self
            .hovered_title
            .filter(|&i| self.enabled(i))
            .or(self.key_title())?;
        Some((i, self.title_state(i)))
    }

    /// What the state of title `i` changes, on a title `height` dp tall.
    fn title_mix(&self, theme: &ThemeManager, i: usize, height: f32) -> StateMix {
        self.titles
            .mix(theme, StyleSlot::MenuItem, &self.style, height, i, || {
                self.title_state(i)
            })
    }

    /// Advances the style changes of the hot title and of the hot menu row;
    /// `true` while one runs.
    fn tick_styles(&mut self, dt: f32) -> bool {
        if !self.titles.is_styled() {
            return false;
        }
        let hot_title = self.hot_title();
        let hot_row = self
            .open
            .and_then(|open| self.menus.get(open))
            .and_then(|menu| cascade_hot(&menu.items, &self.cascade));
        let fading = self.titles.tick(|| hot_title, dt) | self.rows.tick(|| hot_row, dt);
        if fading {
            self.touched();
        }
        fading
    }

    fn enabled(&self, i: usize) -> bool {
        self.menus
            .get(i)
            .is_some_and(|m| !m.disabled && !m.items.is_empty())
    }

    fn open_at(&mut self, index: usize, highlight: Highlight) {
        if !self.enabled(index) {
            return;
        }
        self.focus = index;
        self.open = Some(index);
        let items = self
            .menus
            .get(index)
            .map(|m| m.items.clone())
            .unwrap_or_default();
        self.cascade.open(&items, highlight);
    }

    fn close_menus(&mut self) {
        self.open = None;
        self.cascade.close();
    }

    /// Leaves the bar: closes and returns focus to whoever had it (Alt, Escape, activation).
    fn exit(&mut self) {
        // With a menu open the light-dismiss box still covers the window until
        // the next layout: the focus goes back after it.
        let was_open = self.open.is_some();
        self.close_menus();
        self.show_mnemonics = false;
        if let Some(target) = self.restore.take() {
            if was_open {
                request_focus_after_layout(target);
            } else {
                request_focus(target);
            }
        } else if std::mem::take(&mut self.clear_on_exit) {
            request_focus_clear();
        }
    }

    /// Enters by key (Alt, F10, Alt+letter): saves the current focus and requests focus.
    fn enter(&mut self) {
        if !self.focused {
            self.restore = key_event_focus().filter(|id| *id != self.id);
            self.clear_on_exit = self.restore.is_none();
        }
        self.show_mnemonics = true;
        if !self.enabled(self.focus) {
            self.focus = (0..self.menus.len())
                .find(|&i| self.enabled(i))
                .unwrap_or(0);
        }
        request_focus(self.id);
    }

    fn fire(&mut self, id: String) {
        self.last_action = Some(id.clone());
        if let Some(cb) = &self.on_action {
            cb(&id);
        }
    }

    /// Accelerator: fires the item (toggles checkbox/radio) if it is enabled.
    fn accelerator(&mut self, event: &DomEvent) -> bool {
        let Some(id) = self.shortcuts.resolve(event, &[]).cloned() else {
            return false;
        };
        self.activate_id(id);
        true
    }

    /// Fires item `id` like a click, if it is enabled: toggles checkbox
    /// and radio, closes the menus and calls `with_on_action`.
    fn activate_id(&mut self, id: String) {
        let enabled = self
            .menus
            .iter()
            .filter(|m| !m.disabled)
            .find_map(|m| find_item(&m.items, &id))
            .is_some_and(|i| !i.is_disabled);
        if !enabled {
            return;
        }
        for menu in &mut self.menus {
            toggle_by_id(&mut menu.items, &id);
        }
        if self.cascade.is_open() {
            self.close_menus();
        }
        self.fire(id);
        self.sync_native();
    }

    fn mnemonic_title(&self, c: char) -> Option<usize> {
        (0..self.menus.len()).find(|&i| {
            self.enabled(i)
                && self
                    .menus
                    .get(i)
                    .is_some_and(|m| parse_mnemonic(&m.label).key == Some(c))
        })
    }

    fn roving(&self) -> RovingFocus {
        RovingFocus::horizontal(self.menus.len())
            .with_wrap(true)
            .with_index(self.focus)
    }

    /// Keyboard with the bar focused and the menus closed.
    fn bar_key(&mut self, event: &DomEvent) -> EventResponse {
        let DomEventKind::KeyDown {
            key_code,
            ctrl,
            alt,
            ..
        } = event.kind
        else {
            return EventResponse::Ignored;
        };
        if self.accelerator(event) {
            return EventResponse::Consumed;
        }
        if key_code == KEY_F10 {
            self.exit();
            return EventResponse::Consumed;
        }
        let Some(key) = KeyCode::from_vk(key_code) else {
            return EventResponse::Ignored;
        };
        let key = mirror_horizontal(key, self.rtl);
        match key {
            KeyCode::ArrowLeft | KeyCode::ArrowRight | KeyCode::Home | KeyCode::End => {
                let mut roving = self.roving();
                if let Some(next) = roving.handle_key(key, |i| !self.enabled(i)) {
                    self.focus = next;
                }
                EventResponse::Consumed
            }
            // A held Enter or Space opens the menu once.
            KeyCode::Enter | KeyCode::Space
                if activation_code(key.vk()) == ActivationKey::Repeat =>
            {
                EventResponse::Consumed
            }
            KeyCode::ArrowDown | KeyCode::Enter | KeyCode::Space => {
                self.open_at(self.focus, Highlight::First);
                EventResponse::Consumed
            }
            KeyCode::ArrowUp => {
                self.open_at(self.focus, Highlight::Last);
                EventResponse::Consumed
            }
            KeyCode::Escape if self.restore.is_some() || self.show_mnemonics => {
                self.exit();
                EventResponse::Consumed
            }
            _ if !ctrl => match key.printable() {
                Some(c) => {
                    if let Some(i) = self.mnemonic_title(c) {
                        self.show_mnemonics |= alt;
                        self.open_at(i, Highlight::First);
                        return EventResponse::Consumed;
                    }
                    if alt {
                        return EventResponse::Ignored;
                    }
                    // Type-ahead over the top-level titles.
                    let enabled: Vec<bool> =
                        (0..self.menus.len()).map(|i| self.enabled(i)).collect();
                    if let Some(i) = search_labels(
                        &mut self.typeahead,
                        self.menus.iter().map(|m| m.label.as_str()),
                        self.focus,
                        c,
                        |i| enabled.get(i).copied().unwrap_or(false),
                    ) {
                        self.focus = i;
                    }
                    EventResponse::Consumed
                }
                None => EventResponse::Ignored,
            },
            _ => EventResponse::Ignored,
        }
    }

    /// Keyboard with a menu open.
    fn menu_key(&mut self, event: &DomEvent) -> EventResponse {
        let DomEventKind::KeyDown {
            key_code,
            ctrl,
            alt,
            ..
        } = event.kind
        else {
            return EventResponse::Ignored;
        };
        if key_code == KEY_F10 {
            self.exit();
            return EventResponse::Consumed;
        }
        if (ctrl || alt) && self.accelerator(event) {
            return EventResponse::Consumed;
        }
        if alt && !ctrl {
            // Alt+letter with a menu open switches to that menu.
            if let Some(i) = KeyCode::from_vk(key_code)
                .and_then(KeyCode::printable)
                .and_then(|c| self.mnemonic_title(c))
            {
                self.open_at(i, Highlight::First);
                return EventResponse::Consumed;
            }
        }
        let Some(open) = self.open else {
            return EventResponse::Ignored;
        };
        let outcome = match self.menus.get_mut(open) {
            Some(menu) => self.cascade.key(&mut menu.items, event),
            None => MenuOutcome::Ignored,
        };
        self.apply(outcome)
    }

    fn step_menu(&mut self, delta: isize) {
        let roving = self.roving();
        if let Some(next) = roving.step(delta, |i| !self.enabled(i)) {
            self.open_at(next, Highlight::First);
        }
    }

    fn apply(&mut self, outcome: MenuOutcome) -> EventResponse {
        match outcome {
            MenuOutcome::Ignored => EventResponse::Ignored,
            MenuOutcome::Changed => EventResponse::Consumed,
            MenuOutcome::Activated(id) => {
                self.exit();
                self.fire(id);
                EventResponse::Consumed
            }
            MenuOutcome::Close => {
                self.close_menus();
                EventResponse::Consumed
            }
            MenuOutcome::Next => {
                self.step_menu(1);
                EventResponse::Consumed
            }
            MenuOutcome::Prev => {
                self.step_menu(-1);
                EventResponse::Consumed
            }
            MenuOutcome::Tab => {
                self.close_menus();
                self.show_mnemonics = false;
                EventResponse::Ignored
            }
        }
    }

    fn pointer(&mut self, event: &DomEvent, bar: LayoutRect) -> EventResponse {
        let (x, y) = (event.client_x, event.client_y);
        let titles = self.title_rects(bar);
        let title = titles.iter().position(|r| r.contains_point(x, y));
        let viewport = self.viewport.get();
        let levels = self.placed_levels(bar, viewport);
        let mm = self.mm();
        match event.kind {
            DomEventKind::PointerMove { .. } => {
                let mut changed = std::mem::replace(&mut self.hovered_title, title) != title;
                if let (Some(t), Some(open)) = (title, self.open) {
                    if t != open && self.enabled(t) {
                        self.open_at(t, Highlight::None);
                        changed = true;
                    }
                } else if let Some(open) = self.open {
                    // The items borrowed beside the cascade (disjoint
                    // fields), not copied on every move.
                    let items = self.menus.get(open).map_or(&[][..], |m| m.items.as_slice());
                    changed |= self.cascade.pointer_move(items, &levels, &mm, x, y);
                }
                if changed {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                if self.hovered_title.take().is_some() {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerDown { .. } => {
                let inside = title.is_some() || levels.iter().any(|r| r.contains_point(x, y));
                if !inside && self.open.is_some() {
                    self.close_menus();
                }
                if inside || bar.contains_point(x, y) {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::Click => {
                if let Some(t) = title {
                    if self.open == Some(t) {
                        self.close_menus();
                    } else {
                        self.open_at(t, Highlight::None);
                    }
                    return EventResponse::Consumed;
                }
                let Some(open) = self.open else {
                    return EventResponse::Ignored;
                };
                let outcome = match self.menus.get_mut(open) {
                    Some(menu) => self.cascade.click(&mut menu.items, &levels, &mm, x, y),
                    None => MenuOutcome::Ignored,
                };
                if outcome == MenuOutcome::Ignored {
                    // Light dismiss.
                    self.close_menus();
                    return EventResponse::Consumed;
                }
                self.apply(outcome)
            }
            _ => EventResponse::Ignored,
        }
    }

    fn accessibility_item(&mut self, target: WidgetId, activate: bool) -> EventResponse {
        if let Some(t) = self.title_ids.iter().position(|id| *id == target) {
            self.focus = t;
            if activate {
                self.open_at(t, Highlight::First);
            }
            return EventResponse::Consumed;
        }
        let Some(key) = self.ids.key_of(target) else {
            return EventResponse::Ignored;
        };
        let Some((&menu, path)) = key.split_first() else {
            return EventResponse::Ignored;
        };
        if !self.enabled(menu) {
            return EventResponse::Ignored;
        }
        let Some(entry) = self.menus.get_mut(menu) else {
            return EventResponse::Ignored;
        };
        self.focus = menu;
        self.open = Some(menu);
        let outcome = activate_path(&mut self.cascade, &mut entry.items, path, activate);
        self.apply(outcome)
    }
}

impl Widget for Md3MenuBar {
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_focusable(&self) -> bool {
        !self.is_native_menu() && (0..self.menus.len()).any(|i| self.enabled(i))
    }

    fn focus_ring(
        &self,
        _rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // `render` paints the 2 dp focus ring on the focused title.
        iron_engine_core::core::widget::FocusRing::Own
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        self.rtl = ctx.is_rtl();
        self.glass = ctx.is_glass(md3_design::StyleSlot::Menu);
        self.cascade.rtl = self.rtl;
        if let Some(reduced) = engine.reduced_motion {
            self.set_reduced_motion(reduced);
        }
        if self.titles.sync(StyleSlot::MenuItem, &self.style, ctx)
            | self.rows.sync(StyleSlot::MenuItem, &self.style, ctx)
        {
            self.touched();
        }
        // With the menus in the system bar the in-window bar takes no space.
        let native = self.is_native_menu();
        self.sync_native();
        let height = if native {
            0.0
        } else {
            self.metrics.row_height(40.0, 20.0, 10.0)
                + self.metrics.components().menu_bar.bar_inset * 2.0
        };
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(height));
        style.min_height = CssValue::Dp(height);
        style.flex_shrink = 0.0;
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.bar_rect.set(rect);
        if self.is_native_menu() {
            return;
        }
        let s = theme.scheme();
        let none = Argb::TRANSPARENT;
        let inner = clip.intersect(rect);
        let strip = crate::widget_kit::style::resolve(
            theme,
            md3_design::StyleSlot::MenuBar,
            &self.style,
            rect.height,
        );
        out.push(crate::widget_kit::style::paint_surface(
            theme, &strip, rect, inner, 1.0,
        ));
        let style = self.label_style();
        let levels = theme.state_layers();
        for (i, r) in self.title_rects(rect).into_iter().enumerate() {
            let radius = [r.height * 0.5; 4];
            let lit = self.open == Some(i);
            // The theme's opacities: an open title (its menu is showing)
            // over a hovered one over the keyboard-focused one.
            let opacity = if lit {
                crate::widget_kit::state_layer::activated_opacity(&levels)
            } else if self.hovered_title == Some(i) && self.enabled(i) {
                levels.hover
            } else if self.focused && self.focus == i {
                levels.focus
            } else {
                0.0
            };
            let mix = self.title_mix(theme, i, r.height);
            out.extend(mix.part(r, inner, radius, None, 1.0));
            let opacity = mix.layer_opacity(opacity);
            if opacity > 0.0 {
                let mut p = shape(r, inner, radius, none, none, 0.0);
                p.state_color = state_layer(mix.layer_color(s.on_surface), opacity);
                out.push(p);
            }
            if self.focused && self.focus == i && self.open.is_none() {
                out.push(crate::widget_kit::expressive_support::focus_ring_shape(
                    r, inner, radius, theme,
                ));
            }
            if self.show_mnemonics {
                let Some(menu) = self.menus.get(i) else {
                    continue;
                };
                let m = parse_mnemonic(&menu.label);
                if let Some(index) = m.index {
                    let ch: String = m.text[index..].chars().take(1).collect();
                    let x = r.x
                        + self.metrics.components().menu_bar.title_padding
                        + styled_text_width(&m.text[..index], &style);
                    let y = r.y + r.height * 0.5 + style.line_height * 0.5 - 2.0;
                    out.push(shape(
                        LayoutRect::new(x, y, styled_text_width(&ch, &style).max(1.0), 1.0),
                        inner,
                        [0.0; 4],
                        mix.content(s.on_surface),
                        none,
                        0.0,
                    ));
                }
            }
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.is_native_menu() {
            return;
        }
        // The titles read on the strip that was actually painted.
        let on_strip = crate::widget_kit::style::resolve(
            theme,
            md3_design::StyleSlot::MenuBar,
            &self.style,
            rect.height,
        )
        .on_fill;
        let style = self.label_style();
        let inner = clip.intersect(rect);
        for (i, r) in self.title_rects(rect).into_iter().enumerate() {
            let Some(menu) = self.menus.get(i) else {
                continue;
            };
            let color = self
                .title_mix(theme, i, r.height)
                .content(if self.enabled(i) {
                    on_strip
                } else {
                    on_strip.with_alpha(97)
                });
            out.push(styled_label_command(
                &parse_mnemonic(&menu.label).text,
                r.x + self.metrics.components().menu_bar.title_padding,
                r,
                &style,
                color,
                inner.intersect(r),
            ));
        }
    }

    fn requires_ordered_paint(&self) -> bool {
        self.open.is_some()
    }

    fn ordered_paint(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        _overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        crate::widget_kit::glass_chrome::paint_menu_glass(
            self.glass,
            &self.surfaces,
            clip,
            theme,
            primitives,
            text,
            out,
        );
    }

    fn has_open_popup(&self) -> bool {
        self.open.is_some()
    }

    fn overlay_uses_window_viewport(&self) -> bool {
        true
    }

    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.bar_rect.set(rect);
        self.viewport.set(clip);
        self.surfaces.begin(out.len());
        let Some(menu) = self.open.and_then(|o| self.menus.get(o)) else {
            return;
        };
        let mm = self.mm();
        let rects = self.placed_levels(rect, clip);
        paint_cascade(
            &menu.items,
            &self.cascade,
            &rects,
            0,
            self.show_mnemonics,
            |_| true,
            &self.style.states_only(),
            &self.rows,
            &mm,
            theme,
            clip,
            &self.surfaces,
            out,
        );
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let Some(menu) = self.open.and_then(|o| self.menus.get(o)) else {
            return;
        };
        let mm = self.mm();
        let rects = self.placed_levels(rect, clip);
        paint_cascade_text(
            &menu.items,
            &self.cascade,
            &rects,
            0,
            &self.style.states_only(),
            &self.rows,
            &mm,
            theme,
            clip,
            out,
        );
    }

    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        _: &mut LayoutBoxes,
    ) {
        self.bar_rect.set(rect);
        self.viewport.set(clip);
        if self.open.is_none() {
            return;
        }
        push_popup_hit_boxes(
            self.id,
            clip,
            std::iter::once(rect).chain(self.placed_levels(rect, clip)),
            hits,
        );
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Levels taller than the window scroll (wheel, keyboard reveal).
        if let (Some(open), DomEventKind::Wheel { delta_y, .. }) = (self.open, &event.kind) {
            let levels = self.placed_levels(self.bar_rect.get(), self.viewport.get());
            let mm = self.mm();
            if let Some(menu) = self.menus.get(open) {
                let inside = levels
                    .iter()
                    .any(|r| r.contains_point(event.client_x, event.client_y));
                if self.cascade.wheel(
                    &menu.items,
                    &levels,
                    &mm,
                    event.client_x,
                    event.client_y,
                    *delta_y,
                ) {
                    self.touched();
                    return EventResponse::Consumed;
                }
                if inside {
                    return EventResponse::Consumed;
                }
            }
        }
        let response = self.route(event, rect);
        if let (Some(open), DomEventKind::KeyDown { .. }) = (self.open, &event.kind) {
            let levels = self.placed_levels(self.bar_rect.get(), self.viewport.get());
            let mm = self.mm();
            if let Some(menu) = self.menus.get(open) {
                if self.cascade.reveal(&menu.items, &levels, &mm) {
                    self.touched();
                }
            }
        }
        if response != EventResponse::Ignored || self.cascade.has_pending() {
            self.touched();
        }
        response
    }

    fn handle_global_shortcut(&mut self, event: &DomEvent, _boxes: &LayoutBoxes) -> EventResponse {
        if self.is_native_menu() {
            // Only accelerators: Alt, F10 and mnemonics belong to the in-window bar.
            let chord =
                matches!(event.kind, DomEventKind::KeyDown { ctrl, alt, .. } if ctrl || alt);
            return if chord && self.accelerator(event) {
                EventResponse::Consumed
            } else {
                EventResponse::Ignored
            };
        }
        let response = self.global(event);
        if response != EventResponse::Ignored {
            self.touched();
        }
        response
    }

    fn tick(&mut self, dt: f32) -> bool {
        if self.native && native_menu::has_pending() {
            for id in native_menu::take_pending() {
                self.activate_id(id);
            }
            self.touched();
        }
        let fading = self.tick_styles(dt);
        let Some(open) = self.open else {
            return fading;
        };
        if !self.cascade.has_pending() {
            return fading;
        }
        let Some(menu) = self.menus.get(open) else {
            return fading;
        };
        // Borrowed beside the cascade, not copied per tick.
        let active = self.cascade.tick(&menu.items, dt);
        self.touched();
        active || fading
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.titles.set_reduced_motion(reduced);
        self.rows.set_reduced_motion(reduced);
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        if self.is_native_menu() {
            return None;
        }
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::MenuBar, rect)
            .with_label(self.strings.menubar_label)
            .with_focusable(self.is_focusable())
            .with_focused(self.focused);
        node.active_descendant = match self.open {
            Some(open) => active_id(&self.cascade, &self.ids, &[open])
                .or_else(|| self.title_ids.get(open).copied()),
            None => self.title_ids.get(self.focus).copied(),
        };
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        if self.is_native_menu() {
            return Vec::new();
        }
        let size = self.menus.len();
        let mut out: Vec<AccessibleNode> = self
            .title_rects(rect)
            .into_iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let id = self.title_ids.get(i).copied()?;
                let menu = self.menus.get(i)?;
                // The open title controls its menu (`aria-controls`).
                let link = (self.open == Some(i))
                    .then(|| cascade_link(&self.cascade, &self.ids, &[i]))
                    .flatten();
                Some(link_trigger(
                    AccessibleNode::new(id, AccessibilityRole::MenuItem, r)
                        .with_label(parse_mnemonic(&menu.label).text)
                        .with_disabled(!self.enabled(i))
                        .with_focusable(self.enabled(i))
                        .with_position(i + 1, size),
                    link,
                ))
            })
            .collect();
        if let Some((open, menu)) = self.open.and_then(|o| self.menus.get(o).map(|m| (o, m))) {
            let rects = self.placed_levels(rect, self.viewport.get());
            let label = parse_mnemonic(&menu.label).text;
            level_nodes(
                &self.cascade,
                &menu.items,
                &rects,
                &self.mm(),
                &self.ids,
                &[open],
                &label,
                LevelRoot::Menu,
                &mut out,
            );
        }
        out
    }
}

impl Md3MenuBar {
    fn touched(&self) {
        self.retained.mark(Dirty::PAINT.union(Dirty::TEXT));
    }

    /// Publishes the menus to the host when they are in the system bar.
    fn sync_native(&self) {
        if !self.is_native_menu() {
            return;
        }
        let mut chords = Vec::new();
        let menus = self
            .menus
            .iter()
            .map(|m| NativeMenu {
                label: parse_mnemonic(&m.label).text,
                enabled: !m.disabled,
                items: native_items(&m.items, &mut chords),
            })
            .collect();
        native_menu::publish(menus, chords, self.retained.handle());
    }

    fn route(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Overlay hit boxes cover the window while a menu is open: the bar's
        // own geometry is the one painted last.
        let bar = if self.open.is_some() && self.bar_rect.get().width > 0.0 {
            self.bar_rect.get()
        } else {
            self.bar_rect.set(rect);
            rect
        };
        match event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                self.show_mnemonics = false;
                self.restore = None;
                self.clear_on_exit = false;
                self.close_menus();
                EventResponse::Handled
            }
            DomEventKind::PointerCancel => {
                self.close_menus();
                EventResponse::Handled
            }
            DomEventKind::AccessibilityItem { target, activate } => {
                self.accessibility_item(target, activate)
            }
            DomEventKind::KeyUp { key_code: KEY_ALT } => {
                self.exit();
                EventResponse::Consumed
            }
            DomEventKind::KeyDown { .. } => {
                if self.open.is_some() {
                    self.menu_key(event)
                } else {
                    self.bar_key(event)
                }
            }
            _ => self.pointer(event, bar),
        }
    }

    /// Alt, F10, Alt+letter and accelerators with the bar unfocused.
    fn global(&mut self, event: &DomEvent) -> EventResponse {
        // Alt alone acts on its release; the InteractionManager only
        // delivers it when nothing else was pressed while Alt was down.
        if matches!(event.kind, DomEventKind::KeyUp { key_code: KEY_ALT }) {
            if self.focused || !self.is_focusable() {
                return EventResponse::Ignored;
            }
            self.enter();
            return EventResponse::Consumed;
        }
        let DomEventKind::KeyDown {
            key_code,
            ctrl,
            alt,
            ..
        } = event.kind
        else {
            return EventResponse::Ignored;
        };
        // Focused, the bar already saw the key in handle_event.
        if self.focused || !self.is_focusable() {
            return EventResponse::Ignored;
        }
        if (ctrl || alt) && self.accelerator(event) {
            return EventResponse::Consumed;
        }
        if key_code == KEY_F10 && !ctrl && !alt {
            self.enter();
            return EventResponse::Consumed;
        }
        if alt && !ctrl {
            if let Some(i) = KeyCode::from_vk(key_code)
                .and_then(KeyCode::printable)
                .and_then(|c| self.mnemonic_title(c))
            {
                self.enter();
                self.open_at(i, Highlight::First);
                return EventResponse::Consumed;
            }
        }
        EventResponse::Ignored
    }
}

fn mirror_horizontal(key: KeyCode, rtl: bool) -> KeyCode {
    match (key, rtl) {
        (KeyCode::ArrowLeft, true) => KeyCode::ArrowRight,
        (KeyCode::ArrowRight, true) => KeyCode::ArrowLeft,
        _ => key,
    }
}

impl Drop for Md3MenuBar {
    fn drop(&mut self) {
        if self.native {
            native_menu::withdraw();
        }
    }
}
