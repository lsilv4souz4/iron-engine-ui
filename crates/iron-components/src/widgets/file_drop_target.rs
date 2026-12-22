//! App-F2: `FileDropTarget`, a window-wide (or region-wide) file drop target.
//!
//! Wrap the root of the window (or any region) with it. Files dragged in
//! from the operating system are a drag session with a [`FileDropBatch`]
//! payload (see `iron_engine_core::core::file_drop`): the target answers
//! the `DragOver` of anything inside it (it is on the path of every event,
//! whatever widget is under the pointer), so it takes the files wherever
//! they hover, unless a target inside takes them first (`Md3FileDropZone`,
//! an `Md3DropTarget` of files). It takes every batch, even one none of
//! whose files passes its filter, so that it can say so: on the drop it
//! calls [`FileDropTarget::with_on_drop`] once per gesture, at its next
//! tick, with the accepted files, the files the extension filter
//! ([`FileDropTarget::with_file_extensions`]) turned down and the drop
//! position, and a drop of refused files only shows the "not accepted"
//! notice. In the browser the files carry their bytes instead of a real
//! path. The callbacks have the shape of every target of files
//! (`Md3DropTarget`, `Md3FileDropZone`): `with_on_drop(Fn(&FileDropBatch,
//! DropInfo))`, `with_on_hover(Fn(bool))` and `is_over()`.
//!
//! The highlight lasts while the files hover: it goes at `DragLeave`, at
//! the drop, and at the next tick after the session ended without telling
//! the target.
//!
//! While files are dragged over it, an optional highlight ("drop here", from
//! `UiStrings::file_drop_here`) covers the region in the overlay layer using
//! the theme's primary-container tokens.
use crate::prelude::*;
use iron_controls::drag_drop::DropInfo;
use iron_controls::widget_kit::callback::Callback;
use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::core::coords::LogicalPoint;
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, RetainedContainer};
use iron_engine_core::core::drag_drop::{
    accept_drag, drag_active, drag_data, drag_effect, drag_source, DragEffect,
};
use iron_engine_core::core::file_drop::{ExtensionFilter, FileDropBatch};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::widget::tick_child;
use iron_engine_core::core::widget::TextDrawCommand;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::LayoutEngine;
use iron_engine_core::locale::UiStrings;
use std::cell::Cell;
use std::rc::Rc;

/// Callback of [`FileDropTarget::with_on_drop`].
type DropHook = Callback<dyn Fn(&FileDropBatch, DropInfo)>;

/// Window-wide file drop target wrapping one child.
#[derive(Debug)]
pub struct FileDropTarget {
    id: WidgetId,
    child: Box<dyn Widget>,
    style: FlexDivStyle,
    filter: ExtensionFilter,
    /// The files of the last drop, handed to `on_drop` at the next tick.
    pending: Option<(FileDropBatch, DropInfo)>,
    on_drop: DropHook,
    on_hover: Callback<dyn Fn(bool)>,
    highlight: bool,
    /// Files are being dragged over the region.
    over: bool,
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
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(child: impl Widget + 'static) -> Self {
        Self::from_box(Box::new(child))
    }
    /// Same as [`FileDropTarget::new`] with an already boxed child.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_box(child: Box<dyn Widget>) -> Self {
        Self {
            id: WidgetId::next(),
            child,
            style: FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0)),
            filter: ExtensionFilter::any(),
            pending: None,
            on_drop: Callback::none(),
            on_hover: Callback::none(),
            highlight: true,
            over: false,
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
    /// [`FileDropBatch::rejected`].
    pub fn with_file_extensions<S: AsRef<str>>(
        mut self,
        extensions: impl IntoIterator<Item = S>,
    ) -> Self {
        self.filter = ExtensionFilter::of(extensions);
        self
    }
    /// Shows (default) or hides the "drop here" highlight.
    pub fn with_highlight(mut self, enabled: bool) -> Self {
        self.highlight = enabled;
        self
    }
    /// Called once per drop gesture with all its files (sorted by
    /// [`with_file_extensions`](Self::with_file_extensions)) and where they
    /// were dropped, at the next tick: the shape of
    /// `Md3DropTarget::with_on_drop::<FileDropBatch>`.
    pub fn with_on_drop(mut self, callback: impl Fn(&FileDropBatch, DropInfo) + 'static) -> Self {
        self.on_drop.set(Rc::new(callback));
        self
    }
    /// Called with `true` when files come over the region and with `false`
    /// when they leave or are dropped.
    pub fn with_on_hover(mut self, callback: impl Fn(bool) + 'static) -> Self {
        self.on_hover.set(Rc::new(callback));
        self
    }
    /// Files are being dragged over the region.
    pub fn is_over(&self) -> bool {
        self.over
    }
    /// Files come over the region (`true`) or leave it; `true` when it
    /// changed.
    fn set_over(&mut self, over: bool) -> bool {
        if self.over == over {
            return false;
        }
        self.over = over;
        self.on_hover.call(over);
        true
    }
    /// The last batch handed to `on_drop` (or collected without a callback).
    pub fn last_batch(&self) -> Option<&FileDropBatch> {
        self.last_batch.as_ref()
    }
    /// Batch waiting for the next `tick` (the files of the last drop).
    pub fn has_pending_drop(&self) -> bool {
        self.pending.is_some()
    }
    fn owns(&self, id: WidgetId) -> bool {
        id == self.id
            || iron_engine_core::core::widget::find_widget(self.child.as_ref(), id).is_some()
    }
    /// The files of the drag in progress. Every batch: the refused files
    /// are reported at the drop.
    fn offered(&self) -> Option<FileDropBatch> {
        drag_data()?.get::<FileDropBatch>().cloned()
    }
    /// Hovered by a session that ended without a `DragLeave` (its host or
    /// the app ended it): the highlight must not outlive it.
    fn stale_hover(&self) -> bool {
        self.over && !drag_active()
    }
    /// A session event aimed at the target itself; `Some(changed)` when it
    /// is one, with whether something visible changed.
    fn told(&mut self, event: &DomEvent) -> Option<bool> {
        match &event.kind {
            DomEventKind::DragEnter => {
                self.offered()?;
                let changed = self.set_over(true) | self.rejected_notice;
                self.rejected_notice = false;
                Some(changed)
            }
            DomEventKind::DragLeave => Some(self.set_over(false)),
            DomEventKind::Drop => {
                let position = LogicalPoint::new(event.client_x, event.client_y);
                let mut batch = self.offered()?.filtered(&self.filter);
                batch.position = position;
                let info = DropInfo {
                    position,
                    effect: drag_effect().unwrap_or(DragEffect::Copy),
                    source: drag_source(),
                    keyboard: false,
                };
                self.pending = Some((batch, info));
                self.set_over(false);
                Some(true)
            }
            _ => None,
        }
    }
    /// `DragOver` from anywhere inside: the target takes files (a target
    /// inside that took them first wins).
    fn asked(&self) -> bool {
        self.offered().is_some() && {
            accept_drag(self.id, DragEffect::Copy);
            true
        }
    }
    fn showing(&self) -> bool {
        self.highlight && (self.over || self.rejected_notice)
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
    /// handed over there), no highlight left over from an ended session,
    /// and the child idle.
    fn tick_idle(&self) -> bool {
        self.pending.is_none()
            && !self.stale_hover()
            && self.retained.idle(std::slice::from_ref(&self.child))
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        self.reveal.set_motion(&ctx.motion);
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
        let child = self.child.laid_out(engine, ctx);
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
        if matches!(event.kind, DomEventKind::DragOver) {
            return if self.asked() {
                EventResponse::Handled
            } else {
                EventResponse::Ignored
            };
        }
        match self.told(event) {
            Some(changed) => {
                if changed {
                    self.retained.mark(Dirty::PAINT);
                }
                if matches!(event.kind, DomEventKind::Drop) {
                    EventResponse::Consumed
                } else {
                    EventResponse::Handled
                }
            }
            None => EventResponse::Ignored,
        }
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
        if target == self.id
            && matches!(
                event.kind,
                DomEventKind::DragOver
                    | DomEventKind::DragEnter
                    | DomEventKind::DragLeave
                    | DomEventKind::Drop
            )
        {
            return self.handle_event(event, r);
        }
        let changed = if self.rejected_notice
            && !overlay_core_is_hover(event)
            && !matches!(event.kind, DomEventKind::DragOver)
        {
            self.rejected_notice = false;
            true
        } else {
            false
        };
        if changed {
            self.retained.mark(Dirty::PAINT);
        }
        // A target inside answers first: the innermost one wins.
        let response = if target == self.id {
            EventResponse::Ignored
        } else {
            self.child.dispatch_event_to_target(target, event, r)
        };
        let asked = matches!(event.kind, DomEventKind::DragOver) && self.asked();
        if response == EventResponse::Ignored && (changed || asked) {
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
        if self.stale_hover() {
            self.set_over(false);
            changed = true;
        }
        if let Some((batch, info)) = self.pending.take() {
            self.rejected_notice = batch.files.is_empty() && !batch.rejected.is_empty();
            if let Some(callback) = self.on_drop.get().cloned() {
                callback(&batch, info);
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
