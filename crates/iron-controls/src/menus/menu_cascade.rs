//! # State machine of the cascading menus
//!
//! `MenuCascade` holds the open levels of a menu with submenus (the lit
//! item of each level and the item that opened the next one) and translates keyboard and
//! pointer into outcomes (`MenuOutcome`). Whoever uses it — `Md3MenuBar`,
//! `Md3TieredMenu`, `Md3PanelMenu`, `Md3MegaMenu` — decides what to do with
//! "next menu", "close" or "activated".
//!
//! - Keyboard (APG menu): Up/Down cycle through the enabled items (skipping
//!   separators and disabled items), Home/End, Right opens the item's submenu
//!   (or asks for the next menu of the bar), Left and Escape close only the deepest
//!   level (at the first level they ask for the previous menu / for closing),
//!   Enter and Space activate, letters use the mnemonic (`&File`) and, without a
//!   mnemonic, type-ahead search (`TypeAhead`).
//! - Pointer: hovering over an item with children opens the submenu; the "safe
//!   triangle" delays by [`SAFE_TRIANGLE_DELAY_S`] the switch of item when the
//!   pointer moves toward the open submenu (the delay runs in `tick`,
//!   which only requests frames while a switch is pending).
//! - Geometry: the first level is given by whoever uses it; submenus are placed
//!   with `Anchored::SUBMENU` against the parent item, inside the viewport (it flips
//!   to the other side and clamps), so three levels fit in the window.
//! - Painting: `Md3ContextMenu` surfaces (`surface_container`, level 2,
//!   4 dp corners), state layer on the lit item, mark column for
//!   checkboxes and radios, shortcut on the right and `›` on items with a submenu.

use iron_engine_core::core::anchored::Anchored;
use iron_engine_core::core::metrics::{TypeRole, TypeStyle, UiMetrics};
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::LayoutRect;

use super::menu::{Md3MenuItem, MenuItemKind};
pub use super::menu_a11y::MenuIds;
pub(crate) use super::menu_a11y::*;
pub(crate) use super::menu_nav::focusable;
use super::menu_nav::{edge, menu_key, step, LetterHit, MenuKey, MenuTypeAhead};
pub(crate) use super::menu_overlay::*;
pub(crate) use super::menu_paint::*;
use crate::widget_kit::expressive_support::styled_text_width;

/// Safe-triangle delay, in seconds.
pub const SAFE_TRIANGLE_DELAY_S: f32 = 0.3;

/// Label with a mnemonic: `"&File"` shows "File" with the "F" underlined
/// and responds to Alt+F; `"&&"` is a literal `&`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mnemonic {
    /// Displayed text, without the `&`.
    pub text: String,
    /// Mnemonic letter, in lowercase.
    pub key: Option<char>,
    /// Byte position, in `text`, of the underlined letter.
    pub index: Option<usize>,
}

/// Reads the mnemonic of a label (the first `&` followed by a character).
pub fn parse_mnemonic(label: &str) -> Mnemonic {
    let mut text = String::with_capacity(label.len());
    let (mut key, mut index) = (None, None);
    let mut chars = label.chars();
    while let Some(c) = chars.next() {
        if c != '&' {
            text.push(c);
            continue;
        }
        match chars.next() {
            Some('&') => text.push('&'),
            Some(next) => {
                if key.is_none() {
                    key = next.to_lowercase().next();
                    index = Some(text.len());
                }
                text.push(next);
            }
            None => {}
        }
    }
    Mnemonic { text, key, index }
}

/// M3 measurements of a menu at the current metric. All values come from
/// `ComponentMetrics::menu` and `ComponentMetrics::menu_item` (IronDesign),
/// with the density applied; it is the only source of sizes for
/// `Md3ContextMenu`, `Md3MenuBar`, `Md3TieredMenu` and the like.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MenuMetrics {
    /// Height of a one-line item (M3: 48dp; density -8/+8).
    pub item: f32,
    /// Height of a divider row: gap + 1dp + gap.
    pub separator: f32,
    /// Space above the first and below the last item.
    pub pad: f32,
    pub min_width: f32,
    pub max_width: f32,
    /// Leading and trailing space of an item (M3: 12dp).
    pub inset: f32,
    /// Leading and trailing icons (M3: 24dp).
    pub icon: f32,
    /// Space between the leading icon and the label (M3: 12dp).
    pub icon_gap: f32,
    /// Minimum space between the label and the trailing element (M3: 12dp).
    pub trailing_gap: f32,
    /// Vertical padding of a multi-line item.
    pub line_pad: f32,
    pub label: TypeStyle,
    /// Style of an item's supporting text (M3: body-small).
    pub supporting: TypeStyle,
    /// Scroll thumb of a long level.
    pub scroll: md3_design::MenuScrollMetrics,
}

impl MenuMetrics {
    pub(crate) fn new(m: UiMetrics) -> Self {
        let c = m.components().menu;
        let i = m.components().menu_item;
        Self {
            item: m.row_height(c.item_height, 20.0, 8.0),
            separator: 2.0 * m.padding(i.divider_spacing) + 1.0,
            pad: m.padding(c.vertical_padding),
            min_width: c.min_width,
            max_width: i.max_width.max(c.min_width),
            inset: i.horizontal_padding,
            icon: i.icon_size,
            icon_gap: i.icon_gap,
            trailing_gap: i.trailing_gap,
            line_pad: m.padding(8.0),
            label: m.type_style(TypeRole::LabelLarge),
            supporting: m.type_style(TypeRole::BodySmall),
            scroll: m.components().menu_scroll,
        }
    }

    pub(crate) fn row(&self, item: &Md3MenuItem) -> f32 {
        if item.is_separator() {
            self.separator
        } else if item.supporting_text.is_some() {
            self.wrapped_height(item, 1)
        } else {
            self.item
        }
    }

    /// Height of the supporting line of an item (0 without one).
    pub(crate) fn supporting_height(&self, item: &Md3MenuItem) -> f32 {
        if item.supporting_text.is_some() {
            self.supporting.line_height
        } else {
            0.0
        }
    }

    /// Width of a level's leading column: icon + gap when some
    /// item has a leading icon or is a checkbox/radio (the mark takes the icon's place).
    pub(crate) fn lead(&self, items: &[Md3MenuItem]) -> f32 {
        if items.iter().any(|i| {
            i.leading_icon.is_some() || matches!(i.kind, MenuItemKind::Check | MenuItemKind::Radio)
        }) {
            self.icon + self.icon_gap
        } else {
            0.0
        }
    }

    /// Width of an item's trailing elements (shortcut, trailing icon, arrow),
    /// without the gap that separates them from the label.
    pub(crate) fn trailing(&self, item: &Md3MenuItem) -> f32 {
        let mut parts = Vec::with_capacity(3);
        if let Some(sc) = &item.shortcut {
            parts.push(styled_text_width(sc, &self.label));
        }
        if item.trailing_icon.is_some() {
            parts.push(self.icon);
        }
        if item.has_submenu() {
            parts.push(self.icon);
        }
        let gaps = parts.len().saturating_sub(1) as f32 * self.trailing_gap;
        parts.iter().sum::<f32>() + gaps
    }

    /// Label box of an item in `r` (LTR; [`mirror`] for RTL).
    pub(crate) fn label_box(&self, item: &Md3MenuItem, r: LayoutRect, lead: f32) -> LayoutRect {
        let trailing = self.trailing(item);
        let gap = if trailing > 0.0 {
            self.trailing_gap
        } else {
            0.0
        };
        let x = r.x + self.inset + lead;
        LayoutRect::new(
            x,
            r.y,
            (r.width - 2.0 * self.inset - lead - trailing - gap).max(1.0),
            r.height,
        )
    }

    /// Box of the leading icon (or of the mark) of an item in `r` (LTR).
    pub(crate) fn lead_box(&self, r: LayoutRect) -> LayoutRect {
        LayoutRect::new(
            r.x + self.inset,
            r.y + (r.height - self.icon) * 0.5,
            self.icon,
            self.icon,
        )
    }

    /// Natural width of an item (without line wrapping).
    pub(crate) fn natural_item_width(&self, item: &Md3MenuItem, lead: f32) -> f32 {
        let mut label = styled_text_width(&parse_mnemonic(&item.label).text, &self.label);
        if let Some(text) = &item.supporting_text {
            label = label.max(styled_text_width(text, &self.supporting));
        }
        let trailing = self.trailing(item);
        let gap = if trailing > 0.0 {
            self.trailing_gap
        } else {
            0.0
        };
        2.0 * self.inset + lead + label + gap + trailing
    }

    /// Lines of the wrapped label in the label box (`Md3ContextMenu`).
    pub(crate) fn wrapped(&self, item: &Md3MenuItem, r: LayoutRect, lead: f32) -> Vec<String> {
        iron_engine_core::text::layout::wrap_lines_weighted(
            &parse_mnemonic(&item.label).text,
            self.label.size,
            self.label.weight,
            self.label_box(item, r, lead).width,
        )
    }

    /// Height of an item whose label wrapped into `lines` lines, with its
    /// supporting line if any (at least `item`; `Md3ContextMenu` measures its
    /// rows once with it).
    pub(crate) fn wrapped_height(&self, item: &Md3MenuItem, lines: usize) -> f32 {
        self.item.max(
            lines.max(1) as f32 * self.label.line_height
                + self.supporting_height(item)
                + 2.0 * self.line_pad,
        )
    }
}

/// Mirrors box `b` within row `r` (RTL).
pub(crate) fn mirror(b: LayoutRect, r: LayoutRect, rtl: bool) -> LayoutRect {
    if rtl {
        LayoutRect::new(
            r.x + r.width - (b.x - r.x) - b.width,
            b.y,
            b.width,
            b.height,
        )
    } else {
        b
    }
}

/// Natural width and height of a list of items (width between the M3 minimum
/// and maximum).
pub(crate) fn level_size(items: &[Md3MenuItem], mm: &MenuMetrics) -> (f32, f32) {
    let lead = mm.lead(items);
    let width = items
        .iter()
        .filter(|i| !i.is_separator())
        .map(|item| mm.natural_item_width(item, lead))
        .fold(mm.min_width, f32::max)
        .min(mm.max_width);
    let height = mm.pad * 2.0 + items.iter().map(|i| mm.row(i)).sum::<f32>();
    (width, height)
}

/// Rectangle of each item within the level rectangle.
pub(crate) fn item_rects(
    items: &[Md3MenuItem],
    rect: LayoutRect,
    mm: &MenuMetrics,
) -> Vec<LayoutRect> {
    let mut y = rect.y + mm.pad;
    items
        .iter()
        .map(|item| {
            let h = mm.row(item);
            let r = LayoutRect::new(rect.x, y, rect.width, h);
            y += h;
            r
        })
        .collect()
}

/// Items on the path `path` (indices of items with children starting from `roots`).
pub(crate) fn items_at<'a>(roots: &'a [Md3MenuItem], path: &[usize]) -> &'a [Md3MenuItem] {
    let mut items = roots;
    for &i in path {
        match items.get(i) {
            Some(item) => items = &item.children,
            None => return &[],
        }
    }
    items
}

fn items_at_mut<'a>(roots: &'a mut [Md3MenuItem], path: &[usize]) -> Option<&'a mut [Md3MenuItem]> {
    let mut items = roots;
    for &i in path {
        items = items.get_mut(i)?.children.as_mut_slice();
    }
    Some(items)
}

/// Finds an item by id across the whole tree.
pub(crate) fn find_item_mut<'a>(
    items: &'a mut [Md3MenuItem],
    id: &str,
) -> Option<&'a mut Md3MenuItem> {
    let index = items.iter().position(|i| i.id == id && !i.is_separator());
    match index {
        Some(i) => items.get_mut(i),
        None => items
            .iter_mut()
            .find_map(|i| find_item_mut(&mut i.children, id)),
    }
}

/// Finds an item by id (read-only).
pub(crate) fn find_item<'a>(items: &'a [Md3MenuItem], id: &str) -> Option<&'a Md3MenuItem> {
    items.iter().find_map(|i| {
        if i.id == id && !i.is_separator() {
            Some(i)
        } else {
            find_item(&i.children, id)
        }
    })
}

/// Toggles a checkbox or selects a radio (deselecting the neighboring radios, up to an
/// item that is not a radio). Returns the item id.
pub(crate) fn toggle(items: &mut [Md3MenuItem], index: usize) -> Option<String> {
    let kind = items.get(index)?.kind;
    match kind {
        MenuItemKind::Check => {
            let item = items.get_mut(index)?;
            item.checked = !item.checked;
        }
        MenuItemKind::Radio => {
            let start = items
                .iter()
                .take(index)
                .rposition(|i| i.kind != MenuItemKind::Radio)
                .map_or(0, |p| p + 1);
            let end = items
                .iter()
                .skip(index)
                .position(|i| i.kind != MenuItemKind::Radio)
                .map_or(items.len(), |p| index + p);
            for (j, item) in items.iter_mut().enumerate().take(end).skip(start) {
                item.checked = j == index;
            }
        }
        _ => {}
    }
    items.get(index).map(|i| i.id.clone())
}

/// Toggles the checkbox or selects the radio of `id` anywhere in the tree.
pub(crate) fn toggle_by_id(items: &mut [Md3MenuItem], id: &str) {
    if let Some(index) = items.iter().position(|i| i.id == id && !i.is_separator()) {
        toggle(items, index);
        return;
    }
    for item in items.iter_mut() {
        toggle_by_id(&mut item.children, id);
    }
}

/// An open level: the item that opened it at the previous level and the lit item.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Level {
    pub parent: usize,
    pub hovered: Option<usize>,
    /// Scroll of the level when it is taller than the viewport.
    pub scroll: f32,
}

/// Natural height (without limit) of a list of items.
pub(crate) fn content_height(items: &[Md3MenuItem], mm: &MenuMetrics) -> f32 {
    mm.pad * 2.0 + items.iter().map(|i| mm.row(i)).sum::<f32>()
}

/// Rectangle of the content of a level visible in `rect` with `scroll`:
/// the items are placed in it and clipped by `rect`.
pub(crate) fn scrolled(
    items: &[Md3MenuItem],
    rect: LayoutRect,
    mm: &MenuMetrics,
    scroll: f32,
) -> LayoutRect {
    LayoutRect::new(
        rect.x,
        rect.y - scroll,
        rect.width,
        content_height(items, mm).max(rect.height),
    )
}

/// The scrollbar thumb of a level whose content (`total` dp) is
/// taller than `rect`: a bar of the theme's width, inset from the end edge
/// (the left edge in RTL), at least the theme's minimum tall. `None` when
/// everything fits.
pub(crate) fn scroll_thumb(
    rect: LayoutRect,
    total: f32,
    scroll: f32,
    rtl: bool,
    sizes: &md3_design::MenuScrollMetrics,
) -> Option<LayoutRect> {
    let (width, inset, min_thumb) = (sizes.width, sizes.inset, sizes.min_thumb);
    let range = total - rect.height;
    if range.is_nan() || range <= 0.5 || rect.height <= 0.0 {
        return None;
    }
    let track_h = (rect.height - 2.0 * inset).max(0.0);
    let thumb_h = (track_h * rect.height / total).max(min_thumb).min(track_h);
    let travel = (track_h - thumb_h).max(0.0);
    let t = (scroll / range).clamp(0.0, 1.0);
    let x = if rtl {
        rect.x + inset
    } else {
        rect.x + rect.width - inset - width
    };
    Some(LayoutRect::new(
        x,
        rect.y + inset + travel * t,
        width,
        thumb_h,
    ))
}

/// Where to light up when opening.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Highlight {
    None,
    First,
    Last,
}

/// What the cascade asks of whoever uses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MenuOutcome {
    /// The key or pointer does not belong to the cascade.
    Ignored,
    /// The state changed (repaint).
    Changed,
    /// An item was activated (checkboxes and radios have already changed state).
    Activated(String),
    /// Escape at the first level: close the menu.
    Close,
    /// Right on an item without a submenu: next menu of the bar.
    Next,
    /// Left at the first level: previous menu of the bar.
    Prev,
    /// Tab: close everything and let focus proceed.
    Tab,
}

/// The safe-triangle rule, the one copy shared by the cascade
/// (`MenuCascade`) and `Md3ContextMenu`. While a submenu is open for one
/// item, a pointer moving onto another item but toward the submenu (inside
/// the triangle from where it was to the submenu's near edge) does not switch
/// at once: the switch waits [`SAFE_TRIANGLE_DELAY_S`], and a move that
/// reaches the submenu or leaves the triangle settles it first. `K` names
/// the item (its index, or the level and the index).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SafeTriangle<K> {
    last: Option<(f32, f32)>,
    pending: Option<(K, f32)>,
}

impl<K> Default for SafeTriangle<K> {
    fn default() -> Self {
        Self {
            last: None,
            pending: None,
        }
    }
}

/// What [`SafeTriangle::tick`] says.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum TriangleTick<K> {
    /// No switch is waiting.
    Idle,
    /// A switch is waiting.
    Waiting,
    /// The delay ran out: switch to this item now.
    Due(K),
}

impl<K: Copy + PartialEq> SafeTriangle<K> {
    /// Notes the pointer at `to` and returns where it was before.
    pub(crate) fn moved(&mut self, to: (f32, f32)) -> Option<(f32, f32)> {
        self.last.replace(to)
    }

    /// The pointer went from `from` to `to`, onto item `key`, while the
    /// submenu `sub` of another item is open. `true`: the switch waits
    /// (armed now, or still running for the same item). `false`: switch now.
    pub(crate) fn defer(
        &mut self,
        from: Option<(f32, f32)>,
        to: (f32, f32),
        key: K,
        sub: LayoutRect,
    ) -> bool {
        if from.is_some_and(|from| toward(from, to, sub)) {
            if self.pending.map(|(k, _)| k) != Some(key) {
                self.pending = Some((key, SAFE_TRIANGLE_DELAY_S));
            }
            return true;
        }
        self.pending = None;
        false
    }

    /// Drops a waiting switch; `true` if there was one.
    pub(crate) fn cancel(&mut self) -> bool {
        self.pending.take().is_some()
    }

    /// Forgets the pointer too (the menu closed).
    pub(crate) fn reset(&mut self) {
        self.last = None;
        self.pending = None;
    }

    /// Whether a switch is waiting.
    pub(crate) fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Runs the delay by `dt` seconds.
    pub(crate) fn tick(&mut self, dt: f32) -> TriangleTick<K> {
        let Some((key, remaining)) = self.pending.take() else {
            return TriangleTick::Idle;
        };
        let remaining = remaining - dt.max(0.0);
        if remaining > 0.0 {
            self.pending = Some((key, remaining));
            TriangleTick::Waiting
        } else {
            TriangleTick::Due(key)
        }
    }
}

/// State machine of a menu with submenus (see the module).
#[derive(Debug, Clone, Default)]
pub(crate) struct MenuCascade {
    pub levels: Vec<Level>,
    typeahead: MenuTypeAhead,
    /// The switch of item delayed by the safe triangle, by level.
    triangle: SafeTriangle<(usize, usize)>,
    /// Text direction (arrows and side of the submenus).
    pub(crate) rtl: bool,
    /// The lit item came from the keyboard (focus visible); the pointer clears it.
    pub(crate) keyboard: bool,
}

impl MenuCascade {
    pub(crate) fn is_open(&self) -> bool {
        !self.levels.is_empty()
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.triangle.is_pending()
    }

    /// Opens the first level over `items`.
    pub(crate) fn open(&mut self, items: &[Md3MenuItem], highlight: Highlight) {
        let hovered = match highlight {
            Highlight::None => None,
            Highlight::First => items.iter().position(focusable),
            Highlight::Last => items.iter().rposition(focusable),
        };
        self.levels = vec![Level {
            parent: 0,
            hovered,
            scroll: 0.0,
        }];
        self.triangle.cancel();
        self.typeahead.clear();
    }

    pub(crate) fn close(&mut self) {
        self.levels.clear();
        self.triangle.reset();
    }

    /// Path (indices of the parent items) of level `depth`.
    pub(crate) fn path(&self, depth: usize) -> Vec<usize> {
        self.levels
            .iter()
            .take(depth + 1)
            .skip(1)
            .map(|l| l.parent)
            .collect()
    }

    /// Deepest level and the lit item in it.
    pub(crate) fn active(&self) -> Option<(usize, usize)> {
        let depth = self.levels.len().checked_sub(1)?;
        self.levels.get(depth)?.hovered.map(|i| (depth, i))
    }

    /// Opens the submenu of item `index` of level `depth`.
    pub(crate) fn open_child(
        &mut self,
        roots: &[Md3MenuItem],
        depth: usize,
        index: usize,
        highlight_first: bool,
    ) -> bool {
        let items = items_at(roots, &self.path(depth));
        let Some(item) = items.get(index).filter(|i| i.has_submenu() && focusable(i)) else {
            return false;
        };
        let hovered = if highlight_first {
            item.children.iter().position(focusable)
        } else {
            None
        };
        self.levels.truncate(depth + 1);
        if let Some(level) = self.levels.get_mut(depth) {
            level.hovered = Some(index);
        }
        self.levels.push(Level {
            parent: index,
            hovered,
            scroll: 0.0,
        });
        true
    }

    pub(super) fn activate(
        &mut self,
        roots: &mut [Md3MenuItem],
        depth: usize,
        index: usize,
    ) -> MenuOutcome {
        let path = self.path(depth);
        let has_children = items_at(roots, &path)
            .get(index)
            .filter(|i| focusable(i))
            .map(|i| i.has_submenu());
        match has_children {
            None => MenuOutcome::Ignored,
            Some(true) => {
                self.open_child(roots, depth, index, true);
                MenuOutcome::Changed
            }
            Some(false) => {
                match items_at_mut(roots, &path).and_then(|items| toggle(items, index)) {
                    Some(id) => MenuOutcome::Activated(id),
                    None => MenuOutcome::Ignored,
                }
            }
        }
    }

    /// Keyboard with the menu open (see the module). Reading the key, the arrow
    /// step, Home/End and the letter come from [`super::menu_nav`].
    pub(crate) fn key(&mut self, roots: &mut [Md3MenuItem], event: &DomEvent) -> MenuOutcome {
        let Some(depth) = self.levels.len().checked_sub(1) else {
            return MenuOutcome::Ignored;
        };
        let Some(key) = menu_key(event, self.rtl) else {
            return MenuOutcome::Ignored;
        };
        self.keyboard = true;
        let items = items_at(roots, &self.path(depth));
        let hovered = self.levels.get(depth).and_then(|l| l.hovered);
        match key {
            MenuKey::Step(down) if !items.is_empty() => {
                let next = step(items, hovered, down);
                if let Some(level) = self.levels.get_mut(depth) {
                    level.hovered = next;
                }
                self.triangle.cancel();
                MenuOutcome::Changed
            }
            MenuKey::Step(_) => MenuOutcome::Ignored,
            MenuKey::Edge(first) => {
                let next = edge(items, first);
                if let Some(level) = self.levels.get_mut(depth) {
                    level.hovered = next;
                }
                MenuOutcome::Changed
            }
            MenuKey::Open => match hovered {
                Some(h) if self.open_child(roots, depth, h, true) => MenuOutcome::Changed,
                _ => MenuOutcome::Next,
            },
            MenuKey::Close | MenuKey::Escape if depth > 0 => {
                self.levels.truncate(depth);
                self.triangle.cancel();
                MenuOutcome::Changed
            }
            MenuKey::Close => MenuOutcome::Prev,
            MenuKey::Escape => MenuOutcome::Close,
            MenuKey::HeldActivate => MenuOutcome::Changed,
            MenuKey::Activate => match hovered {
                Some(h) => self.activate(roots, depth, h),
                None => MenuOutcome::Changed,
            },
            MenuKey::Tab => MenuOutcome::Tab,
            MenuKey::Letter(c) => self.letter(roots, depth, c),
        }
    }

    /// Letter: a unique mnemonic activates; otherwise, type-ahead search.
    fn letter(&mut self, roots: &mut [Md3MenuItem], depth: usize, c: char) -> MenuOutcome {
        let items = items_at(roots, &self.path(depth));
        let hovered = self.levels.get(depth).and_then(|l| l.hovered);
        match self.typeahead.letter(items, hovered, c) {
            LetterHit::Mnemonic(only) => {
                if let Some(level) = self.levels.get_mut(depth) {
                    level.hovered = Some(only);
                }
                self.activate(roots, depth, only)
            }
            LetterHit::Search(found) => {
                if let (Some(i), Some(level)) = (found, self.levels.get_mut(depth)) {
                    level.hovered = Some(i);
                }
                MenuOutcome::Changed
            }
        }
    }

    /// Level and item under the point (the deepest level first).
    pub(crate) fn hit(
        &self,
        roots: &[Md3MenuItem],
        rects: &[LayoutRect],
        mm: &MenuMetrics,
        x: f32,
        y: f32,
    ) -> Option<(usize, Option<usize>)> {
        (0..self.levels.len().min(rects.len()))
            .rev()
            .find(|&d| rects.get(d).is_some_and(|r| r.contains_point(x, y)))
            .and_then(|d| {
                let rect = *rects.get(d)?;
                let scroll = self.levels.get(d)?.scroll;
                let items = items_at(roots, &self.path(d));
                let content = scrolled(items, rect, mm, scroll);
                let index = item_rects(items, content, mm)
                    .iter()
                    .position(|r| r.contains_point(x, y))
                    .filter(|&i| items.get(i).is_some_and(|it| !it.is_separator()));
                Some((d, index))
            })
    }

    fn hover(&mut self, roots: &[Md3MenuItem], depth: usize, index: usize) -> bool {
        let child_parent = self.levels.get(depth + 1).map(|l| l.parent);
        if self.levels.get(depth).and_then(|l| l.hovered) == Some(index)
            && (child_parent.is_none() || child_parent == Some(index))
        {
            return false;
        }
        self.levels.truncate(depth + 1);
        let items = items_at(roots, &self.path(depth));
        let hovered = items.get(index).filter(|i| focusable(i)).map(|_| index);
        if let Some(level) = self.levels.get_mut(depth) {
            level.hovered = hovered;
        }
        if !self.open_child(roots, depth, index, false) {
            self.levels.truncate(depth + 1);
        }
        true
    }

    /// Pointer movement over the already placed levels (`rects`).
    pub(crate) fn pointer_move(
        &mut self,
        roots: &[Md3MenuItem],
        rects: &[LayoutRect],
        mm: &MenuMetrics,
        x: f32,
        y: f32,
    ) -> bool {
        let last = self.triangle.moved((x, y));
        if last != Some((x, y)) {
            self.keyboard = false;
        }
        match self.hit(roots, rects, mm, x, y) {
            Some((depth, Some(index))) => {
                let child = self.levels.get(depth + 1).copied();
                if let (Some(child), Some(sub)) = (child, rects.get(depth + 1)) {
                    if child.parent != index
                        && self.triangle.defer(last, (x, y), (depth, index), *sub)
                    {
                        return false;
                    }
                }
                self.triangle.cancel();
                self.hover(roots, depth, index)
            }
            Some((_, None)) => false,
            None => self.triangle.cancel(),
        }
    }

    /// Click over the levels. `Ignored` when the point is outside all of them.
    pub(crate) fn click(
        &mut self,
        roots: &mut [Md3MenuItem],
        rects: &[LayoutRect],
        mm: &MenuMetrics,
        x: f32,
        y: f32,
    ) -> MenuOutcome {
        self.triangle.cancel();
        self.keyboard = false;
        match self.hit(roots, rects, mm, x, y) {
            None => MenuOutcome::Ignored,
            Some((_, None)) => MenuOutcome::Changed,
            Some((depth, Some(index))) => {
                self.levels.truncate(depth + 1);
                if let Some(level) = self.levels.get_mut(depth) {
                    level.hovered = Some(index);
                }
                if self.open_child(roots, depth, index, false) {
                    MenuOutcome::Changed
                } else {
                    self.activate(roots, depth, index)
                }
            }
        }
    }

    /// Mouse wheel over a level taller than the viewport. `true`
    /// when the scroll changed.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn wheel(
        &mut self,
        roots: &[Md3MenuItem],
        rects: &[LayoutRect],
        mm: &MenuMetrics,
        x: f32,
        y: f32,
        delta_y: f32,
    ) -> bool {
        if !delta_y.is_finite() {
            return false;
        }
        let Some(d) = (0..self.levels.len().min(rects.len()))
            .rev()
            .find(|&d| rects.get(d).is_some_and(|r| r.contains_point(x, y)))
        else {
            return false;
        };
        let view_h = rects.get(d).map_or(0.0, |r| r.height);
        let max = (content_height(items_at(roots, &self.path(d)), mm) - view_h).max(0.0);
        let Some(level) = self.levels.get_mut(d) else {
            return false;
        };
        let scroll = (level.scroll + delta_y).clamp(0.0, max);
        if scroll == level.scroll {
            return false;
        }
        level.scroll = scroll;
        // Deeper levels were anchored to the old item positions.
        self.levels.truncate(d + 1);
        self.triangle.cancel();
        true
    }

    /// Clamps the scroll of each level to the placed `rects` and scrolls to
    /// the lit item (keyboard navigation). `true` when something changed.
    pub(crate) fn reveal(
        &mut self,
        roots: &[Md3MenuItem],
        rects: &[LayoutRect],
        mm: &MenuMetrics,
    ) -> bool {
        let mut changed = false;
        for (d, &view) in rects.iter().enumerate().take(self.levels.len()) {
            let items = items_at(roots, &self.path(d));
            let max = (content_height(items, mm) - view.height).max(0.0);
            let Some(level_scroll) = self.levels.get(d).map(|l| l.scroll) else {
                continue;
            };
            let mut scroll = level_scroll.clamp(0.0, max);
            if let Some(h) = self.levels.get(d).and_then(|l| l.hovered) {
                let content = scrolled(items, view, mm, scroll);
                if let Some(r) = item_rects(items, content, mm).get(h) {
                    let top = view.y + mm.pad;
                    let bottom = view.y + view.height - mm.pad;
                    if r.y < top {
                        scroll -= top - r.y;
                    } else if r.y + r.height > bottom {
                        scroll += r.y + r.height - bottom;
                    }
                }
                scroll = scroll.clamp(0.0, max);
            }
            if let Some(level) = self.levels.get_mut(d) {
                if scroll != level.scroll {
                    level.scroll = scroll;
                    changed = true;
                }
            }
        }
        changed
    }

    /// Runs the safe-triangle delay; `true` while a switch is pending.
    pub(crate) fn tick(&mut self, roots: &[Md3MenuItem], dt: f32) -> bool {
        match self.triangle.tick(dt) {
            TriangleTick::Idle => false,
            TriangleTick::Waiting => true,
            TriangleTick::Due((depth, index)) => {
                if depth < self.levels.len() {
                    self.hover(roots, depth, index);
                }
                true
            }
        }
    }

    /// Rectangles of the open levels: the first is `first`; each submenu is
    /// placed with `Anchored::SUBMENU` against the parent item, inside `viewport`.
    pub(crate) fn place(
        &self,
        roots: &[Md3MenuItem],
        first: LayoutRect,
        viewport: LayoutRect,
        mm: &MenuMetrics,
    ) -> Vec<LayoutRect> {
        let mut out = Vec::with_capacity(self.levels.len());
        if self.levels.is_empty() {
            return out;
        }
        out.push(first);
        for depth in 1..self.levels.len() {
            let parent_items = items_at(roots, &self.path(depth - 1));
            let Some(&parent_rect) = out.get(depth - 1) else {
                break;
            };
            let parent_scroll = self.levels.get(depth - 1).map_or(0.0, |l| l.scroll);
            let content = scrolled(parent_items, parent_rect, mm, parent_scroll);
            let Some(parent_index) = self.levels.get(depth).map(|l| l.parent) else {
                break;
            };
            let Some(anchor) = item_rects(parent_items, content, mm)
                .get(parent_index)
                .copied()
            else {
                break;
            };
            let anchor = LayoutRect::new(anchor.x, anchor.y - mm.pad, anchor.width, anchor.height);
            let size = level_size(items_at(roots, &self.path(depth)), mm);
            out.push(
                Anchored::SUBMENU
                    .resolve(anchor, size, viewport, self.rtl)
                    .rect,
            );
        }
        out
    }
}

/// The pointer went from `from` to `to` inside the triangle between `from` and the
/// near edge of submenu `sub`.
fn toward(from: (f32, f32), to: (f32, f32), sub: LayoutRect) -> bool {
    if from == to {
        return false;
    }
    let edge = if sub.x >= from.0 {
        sub.x
    } else {
        sub.x + sub.width
    };
    let (a, b, c) = (from, (edge, sub.y), (edge, sub.y + sub.height));
    let sign = |p: (f32, f32), q: (f32, f32), r: (f32, f32)| {
        (p.0 - r.0) * (q.1 - r.1) - (q.0 - r.0) * (p.1 - r.1)
    };
    let d1 = sign(to, a, b);
    let d2 = sign(to, b, c);
    let d3 = sign(to, c, a);
    let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(neg && pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mnemonic_parsing() {
        let m = parse_mnemonic("&File");
        assert_eq!(
            (m.text.as_str(), m.key, m.index),
            ("File", Some('f'), Some(0))
        );
        let m = parse_mnemonic("E&xit && back");
        assert_eq!(
            (m.text.as_str(), m.key, m.index),
            ("Exit & back", Some('x'), Some(1))
        );
        assert_eq!(parse_mnemonic("None").key, None);
    }

    #[test]
    fn radios_are_exclusive_up_to_a_separator() {
        let mut items = vec![
            Md3MenuItem::radio("a", "A", true),
            Md3MenuItem::radio("b", "B", false),
            Md3MenuItem::separator(),
            Md3MenuItem::radio("c", "C", true),
        ];
        toggle(&mut items, 1);
        assert!(!items[0].checked && items[1].checked && items[3].checked);
    }

    #[test]
    fn safe_triangle_geometry() {
        let sub = LayoutRect::new(200.0, 0.0, 100.0, 200.0);
        assert!(toward((100.0, 50.0), (150.0, 60.0), sub));
        assert!(!toward((100.0, 50.0), (100.0, 120.0), sub));
    }
}
