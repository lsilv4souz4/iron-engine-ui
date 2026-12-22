//! # Paginator
//!
//! `Md3Paginator` is the visual control over the [`Pagination`] model: a rows-per-page
//! selector, the range text ("1–25 of 50,000 rows", with
//! `NumberFormat` and the locale's plural) and the first, previous,
//! next and last page buttons, in the footer of a Material 3 table.
//!
//! A single tab stop: Left/Right and Home/End move among the
//! enabled parts (active descendant), Enter/Space activate. The size
//! selector cycles through the offered sizes.

use iron_engine_core::layout::engine::LayoutBoxes;
use std::rc::Rc;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, Locale, NumberFormat, PluralCategory, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use iron_controls::widget_kit::expressive_support::{
    state_layer, styled_label_command, styled_text_width,
};
use iron_controls::widget_kit::pagination::Pagination;

/// Paginator texts (default in Portuguese).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaginatorText {
    /// Label of the page-size selector.
    pub rows_per_page: String,
    /// The word "of" between the current page and the total.
    pub of: String,
    /// Singular text for the total row count.
    pub row_one: String,
    /// Plural text for the total row count.
    pub row_other: String,
    /// Label of the first-page button.
    pub first: String,
    /// Label of the previous-page button.
    pub previous: String,
    /// Label of the next-page button.
    pub next: String,
    /// Label of the last-page button.
    pub last: String,
    /// Accessible name of the navigation region.
    pub navigation: String,
}

impl Default for PaginatorText {
    fn default() -> Self {
        let s = UiStrings::of(Locale::default());
        Self {
            rows_per_page: s.paginator_rows_per_page.into(),
            of: s.of_word.into(),
            row_one: s.row_one.into(),
            row_other: s.row_other.into(),
            first: s.paginator_first_page.into(),
            previous: s.paginator_previous_page.into(),
            next: s.paginator_next_page.into(),
            last: s.paginator_last_page.into(),
            navigation: s.paginator_navigation.into(),
        }
    }
}

/// Actionable parts, in internal tab order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaginatorPart {
    /// Page-size selector.
    PageSize,
    /// First-page button.
    First,
    /// Previous-page button.
    Previous,
    /// Next-page button.
    Next,
    /// Last-page button.
    Last,
}

const PARTS: [PaginatorPart; 5] = [
    PaginatorPart::PageSize,
    PaginatorPart::First,
    PaginatorPart::Previous,
    PaginatorPart::Next,
    PaginatorPart::Last,
];

// Material icons (viewBox 24), absolute polygons.
const FIRST_PATH: &str = "M18.41 16.59L13.82 12L18.41 7.41L17 6L11 12L17 18ZM6 6L8 6L8 18L6 18Z";
const PREV_PATH: &str = "M15.41 7.41L14 6L8 12L14 18L15.41 16.59L10.83 12Z";
const NEXT_PATH: &str = "M10 6L8.59 7.41L13.17 12L8.59 16.59L10 18L16 12Z";
const LAST_PATH: &str = "M5.59 7.41L10.18 12L5.59 16.59L7 18L13 12L7 6ZM16 6L18 6L18 18L16 18Z";
const DROP_PATH: &str = "M7 10L12 15L17 10Z";

type OnChange = Rc<dyn Fn(Pagination)>;

/// Material 3 paginator (see the module).
pub struct Md3Paginator {
    id: WidgetId,
    pagination: Pagination,
    sizes: Vec<usize>,
    locale: Locale,
    text: PaginatorText,
    /// `true` when the text came from `with_text`; otherwise it comes from `strings`.
    custom_text: bool,
    /// Fixed texts of the theme locale (set during layout).
    strings: &'static UiStrings,
    focus: usize,
    focused: bool,
    hovered: Option<usize>,
    /// State style of the buttons set on this paginator.
    item_style: iron_controls::widget_kit::style::StyleOverride,
    /// Style change of the hovered or keyboard-current button (a part index).
    buttons_fade: iron_controls::widget_kit::state_fade::ItemFade<usize>,
    part_ids: [WidgetId; 6],
    metrics: UiMetrics,
    on_change: Option<OnChange>,
    changes: u64,
    retained: Retained,
}

impl std::fmt::Debug for Md3Paginator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Paginator")
            .field("id", &self.id)
            .field("pagination", &self.pagination)
            .field("sizes", &self.sizes)
            .finish_non_exhaustive()
    }
}

struct Geometry {
    label_x: Option<f32>,
    size: LayoutRect,
    range_x: f32,
    buttons: [LayoutRect; 4],
}

impl Md3Paginator {
    /// Creates the paginator with the `pagination` pagination.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(pagination: Pagination) -> Self {
        Self {
            id: WidgetId::next(),
            pagination,
            sizes: vec![10, 25, 50, 100],
            locale: Locale::default(),
            text: PaginatorText::default(),
            custom_text: false,
            strings: UiStrings::of(Locale::default()),
            focus: 3,
            focused: false,
            hovered: None,
            item_style: iron_controls::widget_kit::style::StyleOverride::NONE,
            buttons_fade: iron_controls::widget_kit::state_fade::ItemFade::default(),
            part_ids: std::array::from_fn(|_| WidgetId::next()),
            metrics: UiMetrics::default(),
            on_change: None,
            changes: 0,
            retained: Retained::new(),
        }
    }

    with_id_builder!();
    crate::virtual_widgets::item_style_builders!(
        item_style,
        with_item_style,
        set_item_style,
        "the buttons (the page size selector and the page arrows)"
    );

    /// The part the keyboard is on while the focus shows.
    fn current_part(&self) -> Option<usize> {
        (self.focused && iron_engine_core::core::interaction::focus_visible()).then_some(self.focus)
    }

    /// The interaction state the style of part `i` follows.
    fn part_state(&self, i: usize) -> md3_design::app_style::InteractionState {
        crate::virtual_widgets::item_state(
            md3_design::app_style::InteractionState::REST,
            !self.enabled(i),
            self.hovered == Some(i),
            self.current_part() == Some(i),
        )
    }

    /// The part the style change follows: the hovered one, else the
    /// keyboard-current one.
    fn hot_part(&self) -> Option<(usize, md3_design::app_style::InteractionState)> {
        let i = self.hovered.or_else(|| self.current_part())?;
        Some((i, self.part_state(i)))
    }

    /// The state style of part `i`, `height` dp tall.
    fn part_mix(
        &self,
        theme: &ThemeManager,
        i: usize,
        height: f32,
    ) -> iron_controls::widget_kit::state_fade::StateMix {
        self.buttons_fade.mix(
            theme,
            md3_design::app_style::StyleSlot::PageButton,
            &self.item_style,
            height,
            i,
            || self.part_state(i),
        )
    }

    /// Sizes offered by the selector (the current size is added if missing).
    pub fn with_page_sizes(mut self, sizes: impl IntoIterator<Item = usize>) -> Self {
        let mut sizes: Vec<usize> = sizes.into_iter().filter(|s| *s > 0).collect();
        if !sizes.contains(&self.pagination.page_size()) {
            sizes.push(self.pagination.page_size());
        }
        sizes.sort_unstable();
        sizes.dedup();
        self.sizes = sizes;
        self
    }

    /// Sets the locale used for numbers and default texts.
    pub fn with_locale(mut self, locale: Locale) -> Self {
        self.locale = locale;
        self
    }

    /// Replaces the paginator texts.
    pub fn with_text(mut self, text: PaginatorText) -> Self {
        self.text = text;
        self.custom_text = true;
        self
    }

    /// Sets the callback invoked on every change made by the user.
    pub fn with_on_change(mut self, callback: impl Fn(Pagination) + 'static) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Current pagination.
    pub fn pagination(&self) -> Pagination {
        self.pagination
    }

    /// Page sizes offered by the selector.
    pub fn page_sizes(&self) -> &[usize] {
        &self.sizes
    }

    /// Changes made by the user so far (the owner compares to synchronize).
    /// Number of changes made by the user so far.
    pub fn change_count(&self) -> u64 {
        self.changes
    }

    /// Updates the total item count, keeping the page valid.
    pub fn set_total(&mut self, total: usize) {
        self.pagination.set_total(total);
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
    }

    /// Goes to page `page`, clamped to the valid range.
    pub fn set_page(&mut self, page: usize) {
        self.pagination.set_page(page);
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
    }

    /// Changes the page size, keeping the first item visible.
    pub fn set_page_size(&mut self, size: usize) {
        let first = self.pagination.visible_range().start;
        let total = self.pagination.total_items();
        let mut next = Pagination::new(size, total);
        next.set_page(first / next.page_size());
        self.pagination = next;
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
    }

    /// Virtual id of a part (for tests and screen readers).
    pub fn part_id(&self, part: PaginatorPart) -> WidgetId {
        let i = PARTS.iter().position(|p| *p == part).unwrap_or(0);
        self.part_ids.get(i).copied().unwrap_or_else(WidgetId::next)
    }

    /// Paginator part with keyboard focus.
    pub fn focused_part(&self) -> PaginatorPart {
        let [first, ..] = PARTS;
        PARTS
            .get(self.focus.min(PARTS.len() - 1))
            .copied()
            .unwrap_or(first)
    }

    /// Range text: "1–25 of 50,000 rows".
    pub fn range_text(&self) -> String {
        let number = NumberFormat::for_locale(self.locale).with_fraction_digits(0, 0);
        let total = self.pagination.total_items();
        let range = self.pagination.visible_range();
        let noun = match self.locale.plural(total as f64) {
            PluralCategory::One => self.txt(|t| &t.row_one, |s| s.row_one),
            _ => self.txt(|t| &t.row_other, |s| s.row_other),
        };
        if total == 0 {
            return fill(self.strings.paginator_zero_template, &[noun]);
        }
        let start = number.format((range.start + 1) as f64);
        let end = number.format(range.end as f64);
        let all = number.format(total as f64);
        fill(
            self.strings.paginator_range_template,
            &[
                start.as_str(),
                end.as_str(),
                self.txt(|t| &t.of, |s| s.of_word),
                all.as_str(),
                noun,
            ],
        )
    }

    fn enabled(&self, part: usize) -> bool {
        let p = &self.pagination;
        match PARTS.get(part) {
            Some(PaginatorPart::PageSize) => self.sizes.len() > 1,
            Some(PaginatorPart::First | PaginatorPart::Previous) => p.page() > 0,
            Some(PaginatorPart::Next | PaginatorPart::Last) => p.page() + 1 < p.page_count(),
            None => false,
        }
    }

    /// Activates a part; `true` if the pagination changed.
    pub fn activate(&mut self, part: PaginatorPart) -> bool {
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        let before = self.pagination;
        match part {
            PaginatorPart::PageSize => {
                let current = self.pagination.page_size();
                let next = self
                    .sizes
                    .iter()
                    .copied()
                    .find(|s| *s > current)
                    .or_else(|| self.sizes.first().copied())
                    .unwrap_or(current);
                self.set_page_size(next);
            }
            PaginatorPart::First => {
                self.pagination.set_page(0);
            }
            PaginatorPart::Previous => {
                self.pagination.previous_page();
            }
            PaginatorPart::Next => {
                self.pagination.next_page();
            }
            PaginatorPart::Last => {
                let last = self.pagination.page_count() - 1;
                self.pagination.set_page(last);
            }
        }
        let changed = self.pagination != before;
        if changed {
            self.changes += 1;
            if let Some(cb) = self.on_change.clone() {
                cb(self.pagination);
            }
        }
        changed
    }

    fn geometry(&self, rect: LayoutRect) -> Geometry {
        let style = self.metrics.type_style(TypeRole::BodySmall);
        let button = self.metrics.components().paginator.button;
        let y = rect.y + (rect.height - button) * 0.5;
        let mut x = rect.x + rect.width - 8.0;
        let mut buttons = [LayoutRect::default(); 4];
        for slot in buttons.iter_mut().rev() {
            x -= button;
            *slot = LayoutRect::new(x, y, button, button);
        }
        let range_w = styled_text_width(&self.range_text(), &style);
        x -= 24.0 + range_w;
        let range_x = x;
        let size_text = self.pagination.page_size().to_string();
        let size_w = styled_text_width(&size_text, &style) + 8.0 + 24.0;
        x -= 32.0 + size_w;
        let size = LayoutRect::new(x, y, size_w, button);
        let label_w = styled_text_width(
            self.txt(|t| &t.rows_per_page, |s| s.paginator_rows_per_page),
            &style,
        );
        let label_x = x - 8.0 - label_w;
        Geometry {
            label_x: (label_x >= rect.x).then_some(label_x),
            size,
            range_x,
            buttons,
        }
    }

    fn part_rects(&self, rect: LayoutRect) -> [LayoutRect; 5] {
        let g = self.geometry(rect);
        [
            g.size,
            g.buttons[0],
            g.buttons[1],
            g.buttons[2],
            g.buttons[3],
        ]
    }

    fn step(&self, delta: isize) -> Option<usize> {
        let n = PARTS.len() as isize;
        let mut i = self.focus as isize;
        for _ in 0..n {
            i += delta;
            if i < 0 || i >= n {
                return None;
            }
            if self.enabled(i as usize) {
                return Some(i as usize);
            }
        }
        None
    }

    fn fix_focus(&mut self) {
        if !self.enabled(self.focus) {
            if let Some(i) = (0..PARTS.len()).find(|i| self.enabled(*i)) {
                self.focus = i;
            }
        }
    }

    /// Paginator text: the one from `with_text` or the one from the theme locale.
    fn txt<'a>(
        &'a self,
        pick: fn(&'a PaginatorText) -> &'a str,
        key: fn(&UiStrings) -> &'static str,
    ) -> &'a str {
        if self.custom_text {
            pick(&self.text)
        } else {
            key(self.strings)
        }
    }

    fn label_of(&self, part: PaginatorPart) -> &str {
        match part {
            PaginatorPart::PageSize => {
                self.txt(|t| &t.rows_per_page, |s| s.paginator_rows_per_page)
            }
            PaginatorPart::First => self.txt(|t| &t.first, |s| s.paginator_first_page),
            PaginatorPart::Previous => self.txt(|t| &t.previous, |s| s.paginator_previous_page),
            PaginatorPart::Next => self.txt(|t| &t.next, |s| s.paginator_next_page),
            PaginatorPart::Last => self.txt(|t| &t.last, |s| s.paginator_last_page),
        }
    }
}

impl Widget for Md3Paginator {
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn focus_ring(
        &self,
        _rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // `render_overlay` paints the focus ring around the focused part.
        iron_engine_core::core::widget::FocusRing::Own
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        self.metrics = ctx.ui_metrics;
        let strings = ctx.strings();
        if !std::ptr::eq(self.strings, strings) {
            self.strings = strings;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        if self.buttons_fade.sync(
            md3_design::app_style::StyleSlot::PageButton,
            &self.item_style,
            ctx,
        ) {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        let mut style = FlexDivStyle::row().with_width(CssValue::Percent(100.0));
        style.height = CssValue::Dp(self.metrics.row_height(56.0, 20.0, 8.0));
        style.flex_shrink = 0.0;
        // The height (all the layout reads) is part of `style`.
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
        let s = theme.scheme();
        let part_hover = theme.state_layers().hover;
        // Top divider.
        let line = LayoutRect::new(rect.x, rect.y, rect.width, 1.0);
        out.push(GpuPrimitiveInstance {
            bounds: line.to_array(),
            clip_bounds: clip.intersect(line).to_array(),
            bg_color: s.outline_variant.to_linear_f32_rgba(),
            ..Default::default()
        });
        for (i, r) in self.part_rects(rect).iter().enumerate() {
            let mix = self.part_mix(theme, i, r.height);
            if crate::virtual_widgets::item_is_styled(&mix, &self.item_style) {
                let hovered = self.hovered == Some(i) && self.enabled(i);
                out.push(crate::virtual_widgets::styled_item(
                    theme,
                    md3_design::app_style::StyleSlot::PageButton,
                    &self.item_style,
                    &mix,
                    *r,
                    clip.intersect(*r),
                    crate::virtual_widgets::ItemRest {
                        selected: false,
                        radii: [r.height * 0.5; 4],
                        fill: s.on_surface_variant.with_alpha(0),
                        layer: (s.on_surface_variant, if hovered { part_hover } else { 0.0 }),
                    },
                ));
            } else if self.hovered == Some(i) && self.enabled(i) {
                out.push(GpuPrimitiveInstance {
                    bounds: r.to_array(),
                    clip_bounds: clip.intersect(*r).to_array(),
                    corner_radii: [r.height * 0.5; 4],
                    state_color: state_layer(s.on_surface_variant, part_hover),
                    ..Default::default()
                });
            }
        }
    }
    /// Orders its own chrome above its content.
    fn is_stacking_context(&self) -> bool {
        true
    }
    /// The focus ring stays in the base layer: a sibling painted later
    /// (a panel over the paginator) covers it.
    fn render_raised(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        // Focus-visible.
        if !self.focused || !iron_engine_core::core::interaction::focus_visible() {
            return;
        }
        if let Some(r) = self.part_rects(rect).get(self.focus) {
            out.push(
                iron_controls::widget_kit::expressive_support::focus_ring_instance(
                    *r,
                    clip,
                    md3_design::tokens::CornerRole::Full,
                    theme,
                ),
            );
        }
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let style = self.metrics.type_style(TypeRole::BodySmall);
        let g = self.geometry(rect);
        let clip = clip.intersect(rect);
        if let Some(x) = g.label_x {
            out.push(styled_label_command(
                self.txt(|t| &t.rows_per_page, |s| s.paginator_rows_per_page),
                x,
                rect,
                &style,
                s.on_surface_variant,
                clip,
            ));
        }
        let size_mix = self.part_mix(theme, 0, g.size.height);
        out.push(styled_label_command(
            &self.pagination.page_size().to_string(),
            g.size.x + 8.0,
            rect,
            &style,
            size_mix.content(s.on_surface),
            clip,
        ));
        out.push(TextDrawCommand::vector_path(
            DROP_PATH,
            g.size.x + g.size.width - 24.0,
            g.size.y + (g.size.height - 24.0) * 0.5,
            24,
            size_mix.content(s.on_surface_variant).to_linear_f32_rgba(),
            clip.to_array(),
        ));
        out.push(styled_label_command(
            &self.range_text(),
            g.range_x,
            rect,
            &style,
            s.on_surface_variant,
            clip,
        ));
        for (i, (r, path)) in g
            .buttons
            .iter()
            .zip([FIRST_PATH, PREV_PATH, NEXT_PATH, LAST_PATH])
            .enumerate()
        {
            let color = if self.enabled(i + 1) {
                s.on_surface_variant
            } else {
                iron_controls::widget_kit::expressive_support::disabled_content_with(
                    s.on_surface,
                    &theme.state_layers(),
                )
            };
            let color = self.part_mix(theme, i + 1, r.height).content(color);
            out.push(TextDrawCommand::vector_path(
                path,
                r.x + 8.0,
                r.y + 8.0,
                24,
                color.to_linear_f32_rgba(),
                clip.to_array(),
            ));
        }
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.buttons_fade.set_reduced_motion(reduced);
    }
    fn tick(&mut self, dt: f32) -> bool {
        let hot = if self.buttons_fade.is_styled() {
            self.hot_part()
        } else {
            None
        };
        let fading = self.buttons_fade.tick(|| hot, dt);
        if fading {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        fading
    }
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Focus, hover and the pagination itself are painted state.
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        match event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                self.fix_focus();
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                EventResponse::Handled
            }
            DomEventKind::KeyDown { key_code, .. } => {
                let target = match KeyCode::from_vk(key_code) {
                    Some(KeyCode::ArrowLeft) => self.step(-1),
                    Some(KeyCode::ArrowRight) => self.step(1),
                    Some(KeyCode::Home) => (0..PARTS.len()).find(|i| self.enabled(*i)),
                    Some(KeyCode::End) => (0..PARTS.len()).rev().find(|i| self.enabled(*i)),
                    Some(KeyCode::Enter | KeyCode::Space) => {
                        let part = self.focused_part();
                        self.activate(part);
                        self.fix_focus();
                        return EventResponse::Consumed;
                    }
                    _ => return EventResponse::Ignored,
                };
                match target {
                    Some(i) => {
                        self.focus = i;
                        EventResponse::Consumed
                    }
                    None => EventResponse::Handled,
                }
            }
            DomEventKind::Click => {
                let hit = self
                    .part_rects(rect)
                    .iter()
                    .position(|r| r.contains_point(event.client_x, event.client_y));
                match hit {
                    Some(i) if self.enabled(i) => {
                        self.focus = i;
                        if let Some(&part) = PARTS.get(i) {
                            self.activate(part);
                        }
                        self.fix_focus();
                        EventResponse::Consumed
                    }
                    _ => EventResponse::Ignored,
                }
            }
            DomEventKind::PointerMove { .. } => {
                let hit = self
                    .part_rects(rect)
                    .iter()
                    .position(|r| r.contains_point(event.client_x, event.client_y));
                if hit != self.hovered {
                    self.hovered = hit;
                    return EventResponse::Handled;
                }
                EventResponse::Ignored
            }
            DomEventKind::PointerLeave if self.hovered.is_some() => {
                self.hovered = None;
                EventResponse::Handled
            }
            DomEventKind::AccessibilityItem { target, activate } => {
                let Some(i) = self.part_ids[..5].iter().position(|id| *id == target) else {
                    return EventResponse::Ignored;
                };
                if !self.enabled(i) {
                    return EventResponse::Ignored;
                }
                self.focus = i;
                if activate {
                    if let Some(&part) = PARTS.get(i) {
                        self.activate(part);
                    }
                    self.fix_focus();
                }
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }
    fn update_layout_boxes(&mut self, _boxes: &LayoutBoxes) {}
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Navigation, rect)
            .with_label(self.txt(|t| &t.navigation, |s| s.paginator_navigation))
            .with_focusable(true)
            .with_focused(self.focused);
        if self.focused {
            node.active_descendant = self.part_ids.get(self.focus).copied();
        }
        Some(node)
    }
    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let rects = self.part_rects(rect);
        let mut nodes: Vec<AccessibleNode> = PARTS
            .iter()
            .enumerate()
            .filter_map(|(i, part)| {
                let role = if *part == PaginatorPart::PageSize {
                    AccessibilityRole::ComboBox
                } else {
                    AccessibilityRole::Button
                };
                let id = *self.part_ids.get(i)?;
                let part_rect = *rects.get(i)?;
                let mut node = AccessibleNode::new(id, role, part_rect)
                    .with_label(self.label_of(*part))
                    .with_disabled(!self.enabled(i))
                    .with_focusable(self.enabled(i));
                if *part == PaginatorPart::PageSize {
                    node = node.with_value(self.pagination.page_size().to_string());
                }
                Some(node)
            })
            .collect();
        let g = self.geometry(rect);
        if let Some(&range_id) = self.part_ids.get(5) {
            nodes.push(
                AccessibleNode::new(
                    range_id,
                    AccessibilityRole::StaticText,
                    LayoutRect::new(g.range_x, rect.y, g.buttons[0].x - g.range_x, rect.height),
                )
                .with_label(self.range_text()),
            );
        }
        nodes
    }
}
