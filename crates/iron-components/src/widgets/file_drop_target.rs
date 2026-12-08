//! App-F2: `FileDropTarget`, a window-wide (or region-wide) file drop target.
//!
//! Wrap the root of the window (or any region) with it. It watches the file
//! drag events the host delivers to anything inside it (it is on the path of
//! every event, whatever widget is under the pointer), batches the files of
//! one gesture (native hosts deliver one `FileDrop` per file) and calls
//! [`FileDropTarget::with_on_drop`] once per gesture with a
//! [`FileDropBatch`]: accepted
//! files, files the extension filter turned down and the drop position. In
//! the browser the files carry their bytes instead of a real path.
//!
//! While files are dragged over it, an optional highlight ("drop here", from
//! `UiStrings::file_drop_here`) covers the region in the overlay layer using
//! the theme's primary-container tokens. Per-file events still reach the
//! widgets inside (`Md3FileDropZone`).
use crate::prelude::*;
use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, RetainedContainer};
use iron_engine_core::core::file_drop::{ExtensionFilter, FileDropBatch, FileDropBatcher};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::widget::TextDrawCommand;
use iron_engine_core::core::widget::tick_child;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::LayoutEngine;
use iron_engine_core::locale::UiStrings;
use std::cell::Cell;
use std::rc::Rc;

/// Callback of [`FileDropTarget::with_on_drop`].
#[derive(Clone)]
struct DropHook(Rc<dyn Fn(FileDropBatch)>);
impl std::fmt::Debug for DropHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DropHook")
    }
}

/// Window-wide file drop target wrapping one child.
#[derive(Debug)]
pub struct FileDropTarget {
    id: WidgetId,
    child: Box<dyn Widget>,
    style: FlexDivStyle,
    batcher: FileDropBatcher,
    on_drop: Option<DropHook>,
    highlight: bool,
    /// Files are being dragged over the region.
    hovering: bool,
    /// The last drop had only files the filter turned down.
    rejected_notice: bool,
    reveal: InteractiveTransition,
    rect: Cell<LayoutRect>,
    metrics: UiMetrics,
    last_batch: Option<FileDropBatch>,
    reduced_motion: Option<bool>,
    /// Retained layout. Every change of the highlight (a file drag,
    /// a drop, the notice cleared, the fade) marks the paint.
    retained: RetainedContainer,
}

impl FileDropTarget {
    /// Wraps `child`; the target fills its parent.
    pub fn new(child: impl Widget + 'static) -> Self {
        Self::from_box(Box::new(child))
    }
    /// Same as [`FileDropTarget::new`] with an already boxed child.
    pub fn from_box(child: Box<dyn Widget>) -> Self {
        Self {
            id: WidgetId::next(),
            child,
            style: FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0)),
            batcher: FileDropBatcher::default(),
            on_drop: None,
            highlight: true,
            hovering: false,
            rejected_notice: false,
            reveal: InteractiveTransition::new(0.0, SpringPreset::FastEffects),
            rect: Cell::new(LayoutRect::default()),
            metrics: UiMetrics::default(),
            last_batch: None,
            reduced_motion: None,
            retained: RetainedContainer::new(),
        }
    }
    with_id_builder!();
    /// Layout style of the region (default: fills the parent).
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.style = style;
        self
    }
    /// Accepts only these extensions (`["mp4", "mov"]`); others go to
    /// `batch.rejected`.
    pub fn with_extensions<S: AsRef<str>>(
        mut self,
        extensions: impl IntoIterator<Item = S>,
    ) -> Self {
        self.batcher.set_filter(ExtensionFilter::of(extensions));
        self
    }
    /// Shows (default) or hides the "drop here" highlight.
    pub fn with_highlight(mut self, enabled: bool) -> Self {
        self.highlight = enabled;
        self
    }
    /// Called once per drop gesture with all its files.
    pub fn with_on_drop(mut self, callback: impl Fn(FileDropBatch) + 'static) -> Self {
        self.on_drop = Some(DropHook(Rc::new(callback)));
        self
    }
    /// Old name of [`with_on_drop`](Self::with_on_drop).
    #[deprecated(since = "0.2.1", note = "use `with_on_drop`")]
    pub fn on_drop(self, callback: impl Fn(FileDropBatch) + 'static) -> Self {
        self.with_on_drop(callback)
    }
    /// Files are being dragged over the region.
    pub fn is_hovering(&self) -> bool {
        self.hovering
    }
    /// The last batch handed to `on_drop` (or collected without a callback).
    pub fn last_batch(&self) -> Option<&FileDropBatch> {
        self.last_batch.as_ref()
    }
    /// Batch waiting for the next `tick` (files of a gesture in progress).
    pub fn has_pending_drop(&self) -> bool {
        self.batcher.has_pending()
    }
    fn owns(&self, id: WidgetId) -> bool {
        id == self.id
            || iron_engine_core::core::widget::find_widget(self.child.as_ref(), id).is_some()
    }
    /// Reacts to a file event; `true` if something visible changed.
    fn observe(&mut self, event: &DomEvent) -> bool {
        match &event.kind {
            DomEventKind::FileDragEnter => {
                let changed = !self.hovering || self.rejected_notice;
                self.hovering = true;
                self.rejected_notice = false;
                changed
            }
            DomEventKind::FileDragLeave => std::mem::replace(&mut self.hovering, false),
            DomEventKind::FileDrop(path) => {
                self.batcher.push(path, (event.client_x, event.client_y));
                self.hovering = false;
                true
            }
            _ => false,
        }
    }
    fn showing(&self) -> bool {
        self.highlight && (self.hovering || self.rejected_notice)
    }
    fn text(&self, strings: &UiStrings) -> &'static str {
        if self.rejected_notice {
            strings.file_drop_rejected
        } else {
            strings.file_drop_here
        }
    }
}

impl Widget for FileDropTarget {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.clean(std::slice::from_ref(&self.child))
    }
    /// Idle with no drop waiting for `tick` (the batch of a gesture is
    /// handed over there) and the child idle.
    fn tick_idle(&self) -> bool {
        !self.batcher.has_pending() && self.retained.idle(std::slice::from_ref(&self.child))
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        self.metrics = ctx.ui_metrics;
        if let Some(reduced) = engine.reduced_motion {
            if self.reduced_motion != Some(reduced) {
                self.reduced_motion = Some(reduced);
                self.reveal.set_reduced_motion(reduced);
                self.retained.mark(Dirty::PAINT);
            }
        }
        let key = RetainedContainer::children_key(std::slice::from_ref(&self.child));
        if self.retained.clean(std::slice::from_ref(&self.child)) {
            if let Some(node) = self.retained.recall(engine, ctx, &self.style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&self.style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let child = self.child.layout(engine, ctx);
        let _ = engine.set_children(node, &[child]);
        self.retained
            .record(engine, start, node, ctx, &self.style, key)
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        std::slice::from_ref(&self.child)
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        std::slice::from_mut(&mut self.child)
    }
    fn paints_self(&self) -> bool {
        false
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn handle_event(&mut self, event: &DomEvent, _: LayoutRect) -> EventResponse {
        // The host's per-event reset reaches every widget through here.
        if matches!(event.kind, DomEventKind::FileDragLeave) && self.observe(event) {
            self.retained.mark(Dirty::PAINT);
            return EventResponse::Handled;
        }
        EventResponse::Ignored
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        r: LayoutRect,
    ) -> EventResponse {
        if !self.owns(target) {
            return EventResponse::Ignored;
        }
        let file_event = matches!(
            event.kind,
            DomEventKind::FileDragEnter | DomEventKind::FileDragLeave | DomEventKind::FileDrop(_)
        );
        let changed = if file_event {
            self.observe(event)
        } else if self.rejected_notice && !overlay_core_is_hover(event) {
            self.rejected_notice = false;
            true
        } else {
            false
        };
        if changed {
            self.retained.mark(Dirty::PAINT);
        }
        let response = if target == self.id {
            EventResponse::Ignored
        } else {
            self.child.dispatch_event_to_target(target, event, r)
        };
        if response == EventResponse::Ignored && changed {
            EventResponse::Handled
        } else {
            response
        }
    }
    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.rect.set(rect);
        let alpha = self.reveal.value();
        if alpha <= 0.0 {
            return;
        }
        let s = theme.scheme();
        let [r, g, b, _] = s.primary_container.to_linear_f32_rgba();
        let [br, bg, bb, _] = s.primary.to_linear_f32_rgba();
        out.push(GpuPrimitiveInstance {
            bounds: rect.inset(8.0, 8.0).to_array(),
            clip_bounds: clip.to_array(),
            corner_radii: iron_controls::widget_kit::style::corners(
                theme,
                md3_design::tokens::CornerRole::Large,
                0.0,
            ),
            bg_color: [r, g, b, 0.85 * alpha],
            border_color: [br, bg, bb, alpha],
            notch_data: [0.0, 0.0, 2.0, 0.0],
            ..Default::default()
        });
    }
    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let alpha = self.reveal.value();
        if alpha <= 0.0 {
            return;
        }
        let style = self.metrics.type_style(TypeRole::TitleLarge);
        let text = self.text(UiStrings::of_theme(theme));
        let width = iron_engine_core::text::layout::TextLayout::measure(text, &style);
        let [r, g, b, _] = theme.scheme().on_primary_container.to_linear_f32_rgba();
        out.push(TextDrawCommand::styled(
            text,
            rect.x + ((rect.width - width) * 0.5).max(16.0),
            rect.y + rect.height * 0.5 + baseline_offset(style.size),
            &style,
            [r, g, b, alpha],
            clip.intersect(rect).to_array(),
        ));
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = Some(reduced);
        self.reveal.set_reduced_motion(reduced);
        self.retained.mark(Dirty::PAINT);
        self.child.set_reduced_motion(reduced);
    }
    fn tick(&mut self, dt: f32) -> bool {
        let mut changed = false;
        if let Some(batch) = self.batcher.take() {
            self.rejected_notice = batch.files.is_empty() && !batch.rejected.is_empty();
            if let Some(hook) = self.on_drop.clone() {
                (hook.0)(batch.clone());
            }
            self.last_batch = Some(batch);
            changed = true;
        }
        self.reveal
            .set_target(if self.showing() { 1.0 } else { 0.0 });
        let before = self.reveal.value();
        let moving = self.reveal.tick(dt);
        if changed || moving || self.reveal.value() != before {
            // The highlight is drawn by this widget, which `paints_self`
            // does not claim: the scheduler does not mark it.
            self.retained.mark(Dirty::PAINT);
        }
        let child = tick_child(self.child.as_mut(), dt);
        child | changed | moving
    }
}

fn overlay_core_is_hover(event: &DomEvent) -> bool {
    super::overlay_core::is_hover(event)
}

#[cfg(test)]
mod deprecated_names {
    use super::*;

    #[test]
    #[allow(deprecated)]
    fn on_drop_is_with_on_drop() {
        let seen = Rc::new(Cell::new(0));
        let s = seen.clone();
        let target = FileDropTarget::new(FlexContainer::col()).on_drop(move |_| s.set(s.get() + 1));
        let hook = target.on_drop.as_ref().map(|h| h.0.clone());
        assert!(hook.is_some(), "the old name installs the callback");
        if let Some(hook) = hook {
            hook(FileDropBatch::default());
        }
        assert_eq!(seen.get(), 1);
    }
}
