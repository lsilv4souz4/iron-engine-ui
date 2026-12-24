//! Stateful pages with a virtualized layout/render window. Pages remain owned by
//! the library while outside that window, preserving widget IDs and local state.
//! Eager pages retain local state; lazy providers retain only a bounded widget cache.
use crate::prelude::*;
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, RetainedContainer};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::time::Instant;
use iron_engine_core::{
    core::{
        accessibility::{AccessibilityRole, AccessibleNode, AccessibleScroll},
        reactive::DisposableSubscription,
    },
    js::events::{DomEvent, DomEventKind},
    layout::LayoutEngine,
};
use md3_design::motion::{DragAxis, DragGate, DragGateState, Inertia, SpringPreset, SpringSolver};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Debug, Clone)]
/// Navigation controller of the carousel.
pub struct CarouselController {
    selected: Signal<usize>,
    reduced: Signal<bool>,
}
impl Default for CarouselController {
    fn default() -> Self {
        Self {
            selected: Signal::new(0),
            reduced: Signal::new(false),
        }
    }
}
impl CarouselController {
    /// Index of the selected page.
    pub fn selected(&self) -> usize {
        self.selected.get()
    }
    /// Selects the page at index `index`.
    pub fn select(&self, index: usize) {
        self.selected.set_if_changed(index);
    }
    /// Sets whether transitions should reduce motion.
    pub fn set_reduced_motion(&self, reduced: bool) {
        self.reduced.set_if_changed(reduced);
    }
}
/// Page where a fling released at `offset` (pages) with `velocity`
/// (pages/s) comes to rest: the [`DecaySolver`] stop point (exponential
/// friction, as Compose `exponentialDecay`), rounded to the nearest page and
/// clamped to `0..pages`.
fn fling_target_page(offset: f64, velocity: f32, pages: usize) -> usize {
    let last = pages.saturating_sub(1) as f64;
    let rest = Inertia::rest(offset, velocity);
    if rest.is_finite() {
        rest.round().clamp(0.0, last) as usize
    } else {
        offset.round().clamp(0.0, last) as usize
    }
}
/// Distance a press travels before the carousel takes it as a drag.
const DRAG_SLOP: f32 = 8.0;
type Wake = Rc<RefCell<Option<std::sync::Arc<dyn Fn() + Send + Sync>>>>;
#[derive(Debug)]
struct Gesture {
    start: [f32; 2],
    offset: f32,
    last_x: f32,
    last_time: Instant,
    dragging: bool,
    velocity: f32,
}
/// Lazy content owns its data/model separately from recycled widgets. `release`
/// lets a provider persist state before an evicted page is dropped. IDs remain
/// stable while a page is mounted/cached; providers may supply keyed IDs on rebuild.
pub trait CarouselPageProvider {
    /// Number of pages.
    fn len(&self) -> usize;
    /// Whether there are no pages.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Builds the widget of the page at index `index`.
    fn build(&mut self, index: usize) -> Box<dyn Widget>;
    /// Releases the page that left the visible area.
    fn release(&mut self, _index: usize, _page: Box<dyn Widget>) {}
}
struct FactoryProvider<F> {
    len: usize,
    build: F,
}
impl<F: FnMut(usize) -> Box<dyn Widget>> CarouselPageProvider for FactoryProvider<F> {
    fn len(&self) -> usize {
        self.len
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        (self.build)(index)
    }
}
enum Pages {
    Eager(Vec<Option<Box<dyn Widget>>>),
    Lazy {
        provider: Box<dyn CarouselPageProvider>,
        cache: std::collections::HashMap<usize, Box<dyn Widget>>,
        lru: std::collections::VecDeque<usize>,
        capacity: usize,
    },
}
impl Pages {
    fn len(&self) -> usize {
        match self {
            Self::Eager(p) => p.len(),
            Self::Lazy { provider, .. } => provider.len(),
        }
    }
    fn take(&mut self, index: usize) -> Option<Box<dyn Widget>> {
        if index >= self.len() {
            return None;
        }
        match self {
            Self::Eager(p) => p.get_mut(index).and_then(Option::take),
            Self::Lazy {
                provider,
                cache,
                lru,
                ..
            } => {
                lru.retain(|i| *i != index);
                Some(
                    cache
                        .remove(&index)
                        .unwrap_or_else(|| provider.build(index)),
                )
            }
        }
    }
    fn put(&mut self, index: usize, page: Box<dyn Widget>) {
        match self {
            Self::Eager(p) => {
                if let Some(slot) = p.get_mut(index) {
                    *slot = Some(page);
                }
            }
            Self::Lazy {
                provider,
                cache,
                lru,
                capacity,
            } => {
                if index >= provider.len() {
                    provider.release(index, page);
                    return;
                }
                cache.insert(index, page);
                lru.retain(|i| *i != index);
                lru.push_back(index);
                while cache.len() > *capacity {
                    if let Some(old) = lru.pop_front() {
                        if let Some(page) = cache.remove(&old) {
                            provider.release(old, page);
                        }
                    } else {
                        break;
                    }
                }
            }
        }
    }
    fn cached(&self) -> usize {
        match self {
            Self::Eager(p) => p.iter().filter(|p| p.is_some()).count(),
            Self::Lazy { cache, .. } => cache.len(),
        }
    }
    fn release_cached(&mut self) {
        if let Self::Lazy {
            provider,
            cache,
            lru,
            ..
        } = self
        {
            for (index, page) in cache.drain() {
                provider.release(index, page);
            }
            lru.clear();
        }
    }
}
impl Drop for Pages {
    fn drop(&mut self) {
        self.release_cached();
    }
}

/// Material 3 style page carousel.
pub struct Md3Carousel {
    /// The motion policy last taken from the layout engine.
    motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    id: WidgetId,
    strings: &'static UiStrings,
    controller: CarouselController,
    pages: Pages,
    visible: Vec<Box<dyn Widget>>,
    indices: Vec<usize>,
    style: FlexDivStyle,
    page_width: f32,
    gap: f32,
    width: f32,
    width_initialized: bool,
    spring: SpringSolver,
    origin: usize,
    pinch_range: Option<[f32; 2]>,
    system_reduced_motion: bool,
    pinch_start: Option<(f32, f64)>,
    rect: Cell<LayoutRect>,
    gesture: Option<Gesture>,
    suppress_click: bool,
    dirty: Rc<Cell<bool>>,
    wake: Wake,
    subscriptions: Vec<DisposableSubscription>,
    buttons: [WidgetId; 2],
    /// Horizontal wheel accumulated up to the threshold and gesture
    /// lock (a trackpad gesture switches at most one page).
    wheel: WheelPager,
    /// Text direction of the last layout (RTL swaps Left/Right).
    rtl: bool,
    /// Retained layout. The pages (`visible`) are children; the width, the
    /// origin and the window of pages are in the layout key (the slide
    /// fraction is a paint offset).
    retained: RetainedContainer,
    /// The layout key of the last layout.
    laid_key: Cell<Option<u64>>,
}

/// Accumulator of the carousel's horizontal wheel.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct WheelPager {
    accumulated: f32,
    latched: bool,
    idle: f32,
}

impl WheelPager {
    /// Accumulated horizontal displacement that switches page (one host wheel
    /// notch is worth 40 dp).
    const THRESHOLD_DP: f32 = 40.0;
    /// Silence that ends the gesture and releases the lock.
    const IDLE_SECONDS: f32 = 0.15;

    /// Returns -1/+1 when the gesture crosses the threshold for the first time.
    fn feed(&mut self, delta_x: f32) -> Option<i32> {
        self.idle = 0.0;
        if self.latched {
            return None;
        }
        self.accumulated += delta_x;
        if self.accumulated.abs() < Self::THRESHOLD_DP {
            return None;
        }
        let step = if self.accumulated < 0.0 { 1 } else { -1 };
        self.accumulated = 0.0;
        self.latched = true;
        Some(step)
    }

    /// Advances the logical clock; returns whether a gesture is still in progress.
    fn tick(&mut self, dt: f32) -> bool {
        if !self.latched && self.accumulated == 0.0 {
            return false;
        }
        if dt.is_finite() && dt > 0.0 {
            self.idle += dt;
        }
        if self.idle > Self::IDLE_SECONDS {
            *self = Self::default();
            return false;
        }
        true
    }
}
impl std::fmt::Debug for Md3Carousel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Carousel")
            .field("id", &self.id)
            .field("pages", &self.page_count())
            .field("visible", &self.indices)
            .finish_non_exhaustive()
    }
}
impl Md3Carousel {
    /// Creates the carousel with the pages and the controller.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(pages: Vec<Box<dyn Widget>>, controller: CarouselController) -> Self {
        let initial = controller.selected().min(pages.len().saturating_sub(1)) as f32;
        let dirty = Rc::new(Cell::new(true));
        let wake: Wake = Rc::new(RefCell::new(None));
        let retained = RetainedContainer::new();
        let notify = {
            let dirty = dirty.clone();
            let wake = wake.clone();
            let marks: DirtyFlags = retained.handle();
            move || {
                dirty.set(true);
                marks.mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
                if let Some(notify) = wake.borrow().as_ref() {
                    notify();
                }
            }
        };
        let subscriptions = vec![
            controller.selected.subscribe_disposable(notify.clone()),
            controller.reduced.subscribe_disposable(notify),
        ];
        Self {
            motion_seen: Default::default(),
            id: WidgetId::next(),
            strings: UiStrings::of(Locale::default()),
            controller,
            pages: Pages::Eager(pages.into_iter().map(Some).collect()),
            visible: vec![],
            indices: vec![],
            style: FlexDivStyle::row()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Dp(240.0)),
            page_width: 240.0,
            gap: 12.0,
            width: 0.0,
            width_initialized: false,
            spring: SpringSolver::new(initial, SpringPreset::DefaultSpatial),
            origin: 0,
            pinch_range: None,
            system_reduced_motion: false,
            pinch_start: None,
            rect: Cell::new(LayoutRect::default()),
            gesture: None,
            suppress_click: false,
            dirty,
            wake,
            subscriptions,
            buttons: std::array::from_fn(|_| WidgetId::next()),
            wheel: WheelPager::default(),
            rtl: false,
            retained,
            laid_key: Cell::new(None),
        }
    }

    /// Something the layout reads changed: wakes the `tick` and marks the layout.
    fn touch(&mut self) {
        self.dirty.set(true);
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Everything the layout reads that is neither in the style nor in the context.
    /// Not the slide position: the pages are laid out at whole pages
    /// from `origin`, and the fraction is a paint offset
    /// (`child_paint_offset`). Only the window of mounted pages is.
    fn layout_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.page_width.to_bits().hash(&mut hasher);
        self.gap.to_bits().hash(&mut hasher);
        self.width.to_bits().hash(&mut hasher);
        self.origin.hash(&mut hasher);
        self.first_mounted().hash(&mut hasher);
        self.rtl.hash(&mut hasher);
        self.page_count().hash(&mut hasher);
        hasher.finish()
    }

    /// First page of the mounted window for the current position.
    fn first_mounted(&self) -> usize {
        let offset = self.scroll_offset().max(0.0);
        (offset.floor() as usize)
            .saturating_sub(1)
            .min(self.page_count())
    }

    /// The slide moved: a repaint, and a layout only when the window
    /// of mounted pages changes (`layout_clean` compares the key).
    fn slid(&mut self) {
        self.dirty.set(true);
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
    }

    /// The spring rests on the page the controller selects.
    fn at_rest(&self) -> bool {
        (self.spring.position - self.local_index(self.selected())).abs() < 1e-4
            && self.spring.velocity.abs() < 1e-4
    }

    with_id_builder!();

    /// Bounds of the screen reader's previous and next buttons. The
    /// carousel draws no buttons, so they are touch-target squares
    /// (48 dp) at the edges the pages come from: previous at the start
    /// edge, next at the end edge (swapped in RTL), vertically centered.
    /// Before, both reported the whole carousel.
    fn nav_button_rects(&self, rect: LayoutRect) -> [LayoutRect; 2] {
        let side = crate::widgets::MIN_TOUCH_TARGET_DP
            .min(rect.width * 0.5)
            .min(rect.height);
        let y = rect.y + (rect.height - side) * 0.5;
        let start = LayoutRect::new(rect.x, y, side, side);
        let end = LayoutRect::new(rect.x + rect.width - side, y, side, side);
        if self.rtl {
            [end, start]
        } else {
            [start, end]
        }
    }
    /// Horizontal wheel over the carousel or over a page
    /// that ignored it. Accumulates up to the threshold; dozens of trackpad events
    /// become a single page switch per gesture.
    fn wheel_page(&mut self, event: &DomEvent) -> Option<EventResponse> {
        let DomEventKind::Wheel { delta_x, delta_y } = event.kind else {
            return None;
        };
        if delta_x.abs() <= delta_y.abs() || delta_x.abs() <= 0.0 {
            return None;
        }
        // In RTL the later pages are to the left, so the wheel's
        // horizontal direction is reversed.
        let delta_x = if self.rtl { -delta_x } else { delta_x };
        if let Some(step) = self.wheel.feed(delta_x) {
            let selected = self.selected();
            self.select(if step > 0 {
                selected + 1
            } else {
                selected.saturating_sub(1)
            });
        }
        Some(EventResponse::Consumed)
    }
    /// Sets the width of each page.
    pub fn with_page_width(mut self, width: f32) -> Self {
        if width.is_finite() {
            self.page_width = width.clamp(48.0, 4096.0);
            self.retained.mark(Dirty::ALL);
        }
        self
    }
    /// Opt-in pinch adjusts page density around the gesture anchor. Touchpad
    /// pinch requires a real backend event; Windows winit only supplies raw touch.
    pub fn with_pinch_zoom(mut self, minimum: f32, maximum: f32) -> Self {
        if minimum.is_finite()
            && maximum.is_finite()
            && minimum >= 48.0
            && maximum >= minimum
            && maximum <= 4096.0
        {
            self.pinch_range = Some([minimum, maximum]);
        }
        self
    }
    /// Width of each page.
    pub fn page_width(&self) -> f32 {
        self.page_width
    }
    fn pinch_event(&mut self, event: &DomEvent) -> Option<EventResponse> {
        use iron_engine_core::js::events::GesturePhase;
        if matches!(event.kind, DomEventKind::PointerCancel | DomEventKind::Blur) {
            if let Some((width, position)) = self.pinch_start.take() {
                self.page_width = width;
                self.origin = position.floor() as usize;
                self.spring.position = (position - self.origin as f64) as f32;
                self.spring.set_target(self.local_index(self.selected()));
                self.touch();
                return Some(EventResponse::Consumed);
            }
        }
        let DomEventKind::Pinch {
            scale, x, phase, ..
        } = event.kind
        else {
            return None;
        };
        let [minimum, maximum] = self.pinch_range?;
        if !scale.is_finite() || scale <= 0.0 || !x.is_finite() {
            return Some(EventResponse::Ignored);
        }
        match phase {
            GesturePhase::Started => {
                self.gesture = None;
                self.suppress_click = true;
                self.pinch_start = Some((self.page_width, self.scroll_offset()));
                self.spring.velocity = 0.0;
            }
            GesturePhase::Moved => {
                self.pinch_start?;
                let anchor = (x - self.rect.get().x).clamp(0.0, self.width);
                let page = self.scroll_offset() + anchor as f64 / self.stride() as f64;
                self.page_width = (self.page_width * scale).clamp(minimum, maximum);
                let next = (page - anchor as f64 / self.stride() as f64)
                    .clamp(0.0, self.page_count().saturating_sub(1) as f64);
                self.origin = next.floor() as usize;
                self.spring.position = (next - self.origin as f64) as f32;
                self.spring.velocity = 0.0;
                self.touch();
            }
            GesturePhase::Ended => {
                self.pinch_start.take()?;
                self.select(self.scroll_offset().round() as usize);
                self.spring.set_target(self.local_index(self.selected()));
                self.touch();
            }
            GesturePhase::Cancelled => {
                if let Some((width, position)) = self.pinch_start.take() {
                    self.page_width = width;
                    self.origin = position.floor() as usize;
                    self.spring.position = (position - self.origin as f64) as f32;
                    self.spring.set_target(self.local_index(self.selected()));
                    self.touch();
                }
            }
        }
        Some(EventResponse::Consumed)
    }
    /// Sets the height of the carousel.
    pub fn with_height(mut self, height: f32) -> Self {
        if height.is_finite() {
            self.style.height = CssValue::Dp(height.clamp(48.0, 4096.0));
            self.retained.mark(Dirty::ALL);
        }
        self
    }
    /// Indices of the visible pages.
    pub fn visible_indices(&self) -> &[usize] {
        &self.indices
    }
    /// Current position of the carousel, in fractional pages.
    pub fn position(&self) -> f32 {
        self.scroll_offset() as f32
    }
    /// Absolute page offset; the solver is rebased locally to preserve precision
    /// in large collections instead of multiplying large absolute pixel positions.
    pub fn scroll_offset(&self) -> f64 {
        self.origin as f64 + self.spring.position as f64
    }
    fn local_index(&self, index: usize) -> f32 {
        (index as f64 - self.origin as f64) as f32
    }
    /// Under reduced motion: the spring jumps to the selected page (no
    /// gesture going), marking the layout only when it moved.
    fn jump_to_selection(&mut self) {
        if self.gesture.is_some() || self.pinch_start.is_some() {
            return;
        }
        let before = (self.origin, self.spring.position.to_bits());
        self.spring.set_target(self.local_index(self.selected()));
        self.spring.position = self.spring.target;
        self.spring.velocity = 0.0;
        self.rebase();
        if before != (self.origin, self.spring.position.to_bits()) {
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }
    fn rebase(&mut self) {
        let raw = self.scroll_offset();
        let absolute = raw.clamp(0.0, self.page_count().saturating_sub(1) as f64);
        if self.spring.position.abs() < 1024.0 && raw == absolute {
            return;
        }
        if raw != absolute {
            self.spring.velocity = 0.0;
        }
        let next = absolute.floor() as usize;
        let shift = (next as f64 - self.origin as f64) as f32;
        self.origin = next;
        self.spring.position = (absolute - next as f64) as f32;
        self.spring.target = self.local_index(self.selected());
        if let Some(gesture) = &mut self.gesture {
            gesture.offset -= shift;
        }
    }
    /// Number of pages.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }
    /// Number of live widgets, including the visible window and retained cache.
    pub fn retained_page_count(&self) -> usize {
        self.visible.len() + self.pages.cached()
    }
    /// Creates pages on demand. Evicted local widget state belongs in an external
    /// model or a CarouselPageProvider::release implementation.
    pub fn lazy(
        count: usize,
        controller: CarouselController,
        build: impl FnMut(usize) -> Box<dyn Widget> + 'static,
    ) -> Self {
        Self::with_provider(FactoryProvider { len: count, build }, controller)
    }
    /// Sets the on-demand page provider.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_provider(
        provider: impl CarouselPageProvider + 'static,
        controller: CarouselController,
    ) -> Self {
        let initial = controller.selected().min(provider.len().saturating_sub(1));
        let mut carousel = Self::new(vec![], controller);
        carousel.pages = Pages::Lazy {
            provider: Box::new(provider),
            cache: Default::default(),
            lru: Default::default(),
            capacity: 8,
        };
        carousel.origin = initial;
        carousel.spring.position = 0.0;
        carousel.spring.set_target(0.0);
        carousel
    }
    /// Retention beyond the visible window; capped to 4096 cached pages.
    pub fn with_lazy_cache_capacity(mut self, capacity: usize) -> Self {
        if let Pages::Lazy { capacity: cap, .. } = &mut self.pages {
            *cap = capacity.min(4096);
        }
        self
    }
    /// Discards the cached on-demand pages, so they are rebuilt.
    pub fn invalidate_lazy_pages(&mut self) {
        if matches!(self.pages, Pages::Lazy { .. }) {
            for (index, page) in self.indices.drain(..).zip(self.visible.drain(..)) {
                self.pages.put(index, page);
            }
            self.pages.release_cached();
            self.touch();
            if let Some(wake) = self.wake.borrow().as_ref() {
                wake();
            }
        }
    }
    fn selected(&self) -> usize {
        self.controller
            .selected()
            .min(self.page_count().saturating_sub(1))
    }
    fn stride(&self) -> f32 {
        self.page_width.min(self.width.max(48.0)) + self.gap
    }
    fn select(&mut self, index: usize) {
        self.controller
            .select(index.min(self.page_count().saturating_sub(1)));
    }
    fn mount_visible(&mut self) {
        let mut previous: std::collections::HashMap<_, _> =
            self.indices.drain(..).zip(self.visible.drain(..)).collect();
        let first = self.first_mounted();
        let count = (self.width / self.stride()).ceil() as usize + 4;
        let end = first.saturating_add(count).min(self.page_count());
        for index in first..end {
            if let Some(mut page) = previous.remove(&index).or_else(|| self.pages.take(index)) {
                if let Some(wake) = self.wake.borrow().as_ref() {
                    page.set_wakeup_notifier(wake.clone());
                }
                page.set_reduced_motion(self.system_reduced_motion);
                self.indices.push(index);
                self.visible.push(page);
            }
        }
        for (index, page) in previous {
            self.pages.put(index, page);
        }
    }
    fn gesture_event(&mut self, event: &DomEvent) -> Option<EventResponse> {
        match event.kind {
            DomEventKind::PointerDown { x, y, button: 0 } => {
                self.suppress_click = false;
                self.gesture = Some(Gesture {
                    start: [x, y],
                    offset: self.spring.position,
                    last_x: x,
                    last_time: Instant::now(),
                    dragging: false,
                    velocity: 0.0,
                });
                None
            }
            DomEventKind::PointerMove { x, y } => {
                let stride = self.stride();
                let maximum = self.local_index(self.page_count().saturating_sub(1));
                let minimum = self.local_index(0);
                let Some(gesture) = &mut self.gesture else {
                    return None;
                };
                let dx = x - gesture.start[0];
                let dy = y - gesture.start[1];
                // In RTL a drag to the right goes forward.
                let forward = if self.rtl { -1.0 } else { 1.0 };
                let gate = DragGate::dominant(DragAxis::X, DRAG_SLOP).classify(dx, dy);
                if !gesture.dragging && gate == DragGateState::Rejected {
                    self.gesture = None;
                    return None;
                }
                if gate == DragGateState::Dragging {
                    gesture.dragging = true;
                }
                if !gesture.dragging {
                    return None;
                }
                let now = Instant::now();
                let dt = now
                    .saturating_duration_since(gesture.last_time)
                    .as_secs_f32();
                if dt > 0.0001 {
                    gesture.velocity =
                        (-(x - gesture.last_x) * forward / stride / dt).clamp(-20.0, 20.0);
                }
                gesture.last_x = x;
                gesture.last_time = now;
                self.spring.position =
                    (gesture.offset - dx * forward / stride).clamp(minimum, maximum);
                self.spring.velocity = gesture.velocity;
                self.slid();
                Some(EventResponse::Consumed)
            }
            DomEventKind::PointerUp { button: 0, .. } => {
                let gesture = self.gesture.take()?;
                if !gesture.dragging {
                    return None;
                }
                let projected =
                    fling_target_page(self.scroll_offset(), gesture.velocity, self.page_count());
                self.select(projected);
                self.spring.set_target(self.local_index(projected));
                self.suppress_click = true;
                Some(EventResponse::Consumed)
            }
            DomEventKind::PointerCancel
            | DomEventKind::Blur
            | DomEventKind::KeyDown {
                key_code: iron_controls::widget_kit::expressive_support::KEY_ESCAPE,
                ..
            } => {
                if self.gesture.take().is_some_and(|g| g.dragging) {
                    self.spring.set_target(self.local_index(self.selected()));
                    self.touch();
                    return Some(EventResponse::Consumed);
                }
                None
            }
            DomEventKind::Click if self.suppress_click => {
                self.suppress_click = false;
                Some(EventResponse::Consumed)
            }
            _ => None,
        }
    }
}
impl Widget for Md3Carousel {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.clean(&self.visible) && self.laid_key.get() == Some(self.layout_key())
    }
    /// The fraction of the slide, as a paint offset of the pages.
    fn child_paint_offset(&self) -> (f32, f32) {
        let slide = self.spring.position * self.stride();
        // In RTL the later pages are to the left: sliding forward moves right.
        (if self.rtl { slide } else { -slide }, 0.0)
    }
    /// Idle when nothing was marked, the controller did not change, the spring rests on
    /// the selected page, no gesture is going and the pages are idle.
    fn tick_idle(&self) -> bool {
        !self.dirty.get()
            && self.gesture.is_none()
            && self.pinch_start.is_none()
            && self.wheel == WheelPager::default()
            && self.at_rest()
            && self.retained.idle(&self.visible)
    }
    /// The carousel draws nothing of its own (its pages draw); the
    /// rectangle the gestures use is taken in `update_layout_boxes`, so a
    /// tick of the pages does not mark the carousel for repaint.
    fn paints_self(&self) -> bool {
        false
    }
    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        if let Some(rect) = boxes.get(&self.id) {
            self.rect.set(*rect);
        }
        for page in &mut self.visible {
            page.update_layout_boxes(boxes);
        }
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_focusable(&self) -> bool {
        self.page_count() != 0
    }
    fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        *self.wake.borrow_mut() = Some(wakeup.clone());
        for page in &mut self.visible {
            page.set_wakeup_notifier(wakeup.clone());
        }
    }
    fn active_capture_widget(&self) -> Option<WidgetId> {
        if self.pinch_start.is_some() {
            return Some(self.id);
        }
        self.gesture
            .as_ref()
            .filter(|g| g.dragging)
            .map(|_| self.id)
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        &self.visible
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.visible
    }
    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let new_width = boxes.get(&self.id).map_or(self.width, |rect| rect.width);
        let changed = (new_width - self.width).abs() > 0.01;
        if changed {
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        self.width = new_width;
        let child = self
            .visible
            .iter_mut()
            .fold(false, |changed, page| page.prepare_layout(boxes) | changed);
        changed || child
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        context: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        iron_controls::widget_kit::expressive_support::sync_spring(
            &mut self.spring,
            SpringPreset::DefaultSpatial,
            &context.motion,
        );
        self.rtl = context.is_rtl();
        self.strings = context.strings();
        // Only a change of the engine's policy is applied here (the
        // tree pushes it too). Under reduced motion a page asked between the
        // tick and this layout is still shown now: the spring jumps here,
        // without ticking the pages from layout.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        if engine.reduced_motion == Some(true) {
            self.jump_to_selection();
        }
        if !self.width_initialized {
            self.width = context.viewport_width;
            self.width_initialized = true;
        }
        let key = self.layout_key();
        self.laid_key.set(Some(key));
        if self.retained.clean(&self.visible) {
            if let Some(node) = self.retained.recall(engine, context, &self.style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.mount_visible();
        let stride = self.stride();
        let width = self.page_width.min(self.width.max(0.0));
        let mut nodes = vec![];
        for (index, page) in self.indices.iter().zip(&mut self.visible) {
            let node = page.laid_out(engine, context);
            if let Some(mut style) = engine.node_style(node) {
                style.position_type = iron_engine_core::layout::PositionType::Absolute;
                // In RTL page 0 sits at the right edge and the next
                // pages follow to its left.
                style.inset.set(
                    if self.rtl {
                        iron_engine_core::layout::Edge::Right
                    } else {
                        iron_engine_core::layout::Edge::Left
                    },
                    iron_engine_core::layout::Length::Points(
                        ((*index as f64 - self.origin as f64) * stride as f64) as f32,
                    ),
                );
                style.inset.set(
                    iron_engine_core::layout::Edge::Top,
                    iron_engine_core::layout::Length::Points(0.0),
                );
                style.size.width = iron_engine_core::layout::Length::Points(width);
                style.size.height = iron_engine_core::layout::Length::Percent(100.0);
                let _ = engine.set_style(node, style);
            }
            nodes.push(node);
        }
        let parent = engine
            .create_flex_node(&self.style, context)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(parent, &nodes);
        let style = self.style.clone();
        self.retained
            .record(engine, start, parent, context, &style, key)
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.retained.mark(Dirty::PAINT);
        self.system_reduced_motion = reduced;
        for page in &mut self.visible {
            page.set_reduced_motion(reduced);
        }
    }
    fn tick(&mut self, dt: f32) -> bool {
        let changed = self.dirty.replace(false);
        let before = (self.origin, self.spring.position.to_bits());
        let dragging = self.gesture.is_some() || self.pinch_start.is_some();
        if !dragging {
            self.spring.set_target(self.local_index(self.selected()));
        }
        let active = if (self.controller.reduced.get() || self.system_reduced_motion) && !dragging {
            let before = self.spring.position;
            self.spring.position = self.spring.target;
            self.spring.velocity = 0.0;
            before != self.spring.position
        } else if !dragging && dt.is_finite() && dt > 0.0 {
            self.spring.step(dt)
        } else {
            false
        };
        self.rebase();
        if changed || active || before != (self.origin, self.spring.position.to_bits()) {
            // The pages move by the paint offset; a new origin or
            // window of pages is a new layout key (see `layout_clean`).
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        let child = iron_engine_core::core::dirty::tick_children(&mut self.visible, dt);
        let wheel = self.wheel.tick(dt);
        changed || active || child || wheel
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    /// The list of pages, a viewport that scrolls sideways: the pages past its
    /// edges are what it can scroll to.
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let last = self.page_count().saturating_sub(1) as f64;
        let stride = f64::from(self.stride());
        let at = self.scroll_offset().clamp(0.0, last);
        // Measured from the left: in RTL the first page is the rightmost.
        let x = if self.rtl { last - at } else { at };
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::List, rect)
            .with_label(self.strings.carousel_label)
            .with_value(format!(
                "{} / {}",
                if self.page_count() == 0 {
                    0
                } else {
                    self.selected() + 1
                },
                self.page_count()
            ))
            .with_focusable(self.is_focusable());
        if last > 0.0 {
            node = node.with_scroll(AccessibleScroll {
                x: (x * stride) as f32,
                x_max: (last * stride) as f32,
                ..Default::default()
            });
        }
        Some(node)
    }
    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let bounds = self.nav_button_rects(rect);
        self.buttons
            .iter()
            .zip(bounds)
            .enumerate()
            .map(|(i, (id, bounds))| {
                AccessibleNode::new(*id, AccessibilityRole::Button, bounds)
                    .with_label(if i == 0 {
                        self.strings.carousel_prev_item
                    } else {
                        self.strings.carousel_next_item
                    })
                    .with_focusable(true)
                    .with_disabled(
                        self.page_count() == 0
                            || if i == 0 {
                                self.selected() == 0
                            } else {
                                self.selected() + 1 >= self.page_count()
                            },
                    )
            })
            .collect()
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        fn owns(widget: &dyn Widget, target: WidgetId) -> bool {
            widget.id() == target
                || widget
                    .children()
                    .iter()
                    .any(|child| owns(child.as_ref(), target))
        }
        if !owns(self, target) {
            return EventResponse::Ignored;
        }
        let mut forwarded_move = None;
        if target != self.id
            && matches!(
                event.kind,
                DomEventKind::Pinch { .. } | DomEventKind::PointerMove { .. }
            )
        {
            for page in &mut self.visible {
                if owns(page.as_ref(), target) {
                    let response = page.dispatch_event_to_target(target, event, rect);
                    if response != EventResponse::Ignored
                        && (matches!(event.kind, DomEventKind::Pinch { .. })
                            || page.active_capture_widget().is_some())
                    {
                        self.gesture = None;
                        return response;
                    }
                    if matches!(event.kind, DomEventKind::PointerMove { .. }) {
                        forwarded_move = Some(response);
                    }
                    break;
                }
            }
        }
        if let Some(response) = self.pinch_event(event) {
            return response;
        }
        if let Some(response) = self.gesture_event(event) {
            if matches!(event.kind, DomEventKind::PointerMove { .. }) {
                let cancel = DomEvent::new(DomEventKind::PointerCancel);
                for page in &mut self.visible {
                    page.dispatch_event_to_target(target, &cancel, rect);
                }
            }
            return response;
        }
        if target == self.id {
            return self.handle_event(event, rect);
        }
        if let Some(response) = forwarded_move {
            return response;
        }
        for page in &mut self.visible {
            let response = page.dispatch_event_to_target(target, event, rect);
            if response != EventResponse::Ignored {
                return response;
            }
        }
        self.wheel_page(event).unwrap_or(EventResponse::Ignored)
    }
    fn handle_event(&mut self, event: &DomEvent, _: LayoutRect) -> EventResponse {
        if let Some(response) = self.wheel_page(event) {
            return response;
        }
        let selected = self.selected();
        // In RTL, Left advances the page.
        let (prev_key, next_key) = if self.rtl { (39, 37) } else { (37, 39) };
        // The page keys move as in a sideways scroll view, down to the right;
        // assistive technology scrolls with them. At an end they pass on.
        let (page_prev, page_next) = if self.rtl {
            (vk::PageDown, vk::PageUp)
        } else {
            (vk::PageUp, vk::PageDown)
        };
        let index = match event.kind {
            DomEventKind::KeyDown {
                key_code,
                ctrl: false,
                alt: false,
                ..
            } if key_code == prev_key => selected.saturating_sub(1),
            DomEventKind::KeyDown {
                key_code,
                ctrl: false,
                alt: false,
                ..
            } if key_code == next_key => selected.saturating_add(1),
            DomEventKind::KeyDown {
                key_code,
                ctrl: false,
                alt: false,
                ..
            } if key_code == page_prev && selected > 0 => selected - 1,
            DomEventKind::KeyDown {
                key_code,
                ctrl: false,
                alt: false,
                ..
            } if key_code == page_next && selected + 1 < self.page_count() => selected + 1,
            DomEventKind::KeyDown {
                key_code: vk::Home, ..
            } => 0,
            DomEventKind::KeyDown {
                key_code: vk::End, ..
            } => self.page_count().saturating_sub(1),
            DomEventKind::AccessibilityItem {
                target,
                activate: true,
            } if target == self.buttons[0] => selected.saturating_sub(1),
            DomEventKind::AccessibilityItem {
                target,
                activate: true,
            } if target == self.buttons[1] => selected.saturating_add(1),
            _ => return EventResponse::Ignored,
        };
        self.select(index);
        EventResponse::Consumed
    }
}
impl Drop for Md3Carousel {
    fn drop(&mut self) {
        for (index, page) in self.indices.drain(..).zip(self.visible.drain(..)) {
            self.pages.put(index, page);
        }
        self.subscriptions.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use md3_design::motion::DecaySolver;

    #[cfg_attr(feature = "inspector", track_caller)]
    fn carousel(pages: usize) -> Md3Carousel {
        let pages = (0..pages)
            .map(|_| Box::new(FlexContainer::col()) as Box<dyn Widget>)
            .collect();
        Md3Carousel::new(pages, CarouselController::default()).with_page_width(200.0)
    }

    /// Releasing a drag at 6 pages/s stops at the `DecaySolver` point
    /// (~1.4 pages past the release point → page 2), not at the old fixed projection
    /// (`velocity · 0.12` = 0.72 → page 1).
    #[test]
    fn fling_release_selects_the_decay_rest_page() {
        let mut c = carousel(12);
        let _ = c.gesture_event(&DomEvent::new(DomEventKind::PointerDown {
            x: 300.0,
            y: 50.0,
            button: 0,
        }));
        let _ = c.gesture_event(&DomEvent::new(DomEventKind::PointerMove {
            x: 290.0,
            y: 50.0,
        }));
        if let Some(g) = &mut c.gesture {
            g.velocity = 6.0;
        }
        let start = c.scroll_offset();
        let _ = c.gesture_event(&DomEvent::new(DomEventKind::PointerUp {
            x: 290.0,
            y: 50.0,
            button: 0,
        }));
        let rest = start + f64::from(DecaySolver::new(0.0, 6.0).target());
        assert_eq!(rest.round() as usize, 2);
        assert_eq!(c.selected(), 2);
    }

    #[test]
    fn fling_target_is_clamped_and_finite() {
        assert_eq!(fling_target_page(0.0, -20.0, 12), 0);
        assert_eq!(fling_target_page(10.0, 20.0, 12), 11);
        assert_eq!(fling_target_page(3.0, 0.0, 12), 3);
        assert_eq!(fling_target_page(3.0, f32::NAN, 12), 3);
        assert_eq!(fling_target_page(0.0, 5.0, 0), 0);
    }
}
