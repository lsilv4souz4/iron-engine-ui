//! Reusable modal viewport: real widget content, overlay, input isolation and focus scope.
use crate::prelude::*;
use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::{
    core::{
        dirty::{Dirty, DirtyFlags, Retained, RetainedContainer},
        interaction::{KeyboardFocusScope, WidgetHitBox},
        subtree::SubtreeLayout,
        widget::tick_child,
    },
    js::events::{DomEvent, DomEventKind},
    layout::LayoutEngine,
};
use std::cell::Cell;

pub(crate) use super::overlay_core::is_hover;
use super::{overlay_core, PanelEntrance};

#[derive(Debug, Clone)]
/// Controller that opens and closes a modal.
pub struct ModalController(Signal<bool>);
impl Default for ModalController {
    fn default() -> Self {
        Self(Signal::new(false))
    }
}
impl ModalController {
    /// Creates a closed controller.
    pub fn new() -> Self {
        Self::default()
    }
    /// Opens the modal.
    pub fn open(&self) {
        self.0.set_if_changed(true);
    }
    /// Closes the modal.
    pub fn close(&self) {
        self.0.set_if_changed(false);
    }
    /// Whether the modal is open.
    pub fn is_open(&self) -> bool {
        self.0.get()
    }
}
/// Why a modal closed itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalDismissReason {
    /// Escape key, the close button (X) or the host's "dismiss active modal" request.
    Escape,
    /// Click on the scrim outside the dialog (light dismiss).
    ClickOutside,
}

/// Where keyboard focus lands when the modal opens. A focusable descendant
/// marked with `with_autofocus(true)` takes precedence over both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InitialFocus {
    /// The first focusable action of the content (default).
    #[default]
    FirstAction,
    /// The dialog itself: no action is focused, so Space or Enter right after
    /// opening activate nothing. Tab still reaches the actions.
    Dialog,
}

/// Callback of [`Md3Modal::with_confirm_dismiss`].
#[derive(Clone)]
struct ConfirmHook(std::rc::Rc<dyn Fn(ModalDismissReason) -> bool>);
impl std::fmt::Debug for ConfirmHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ConfirmHook")
    }
}

/// Callback of [`Md3Modal::with_on_dismiss`].
#[derive(Clone)]
struct DismissHook(std::rc::Rc<dyn Fn(ModalDismissReason)>);
impl std::fmt::Debug for DismissHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DismissHook")
    }
}

#[derive(Debug)]
/// Modal dialog with a scrim, optional title and content.
pub struct Md3Modal {
    /// The motion policy last taken from the layout engine.
    motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    reveal: InteractiveTransition,
    entrance: PanelEntrance,
    reduced_motion: bool,
    wake_binding: iron_engine_core::core::reactive::WidgetWakeBinding,
    id: WidgetId,
    base: Box<dyn Widget>,
    content: Box<dyn Widget>,
    layout: SubtreeLayout,
    controller: ModalController,
    viewport: Cell<LayoutRect>,
    title: Option<String>,
    /// The dialog's supporting text, the dialog node's description.
    description: Option<String>,
    strings: &'static UiStrings,
    /// Sizes of the theme, taken at the last layout.
    metrics: UiMetrics,
    width: f32,
    height: f32,
    was_open: bool,
    light_dismiss: bool,
    /// Distance from the top of the viewport (`None` centers).
    top: Option<f32>,
    /// Stage 15: retained layout. Opening/closing, an event handled in the content,
    /// an animation of the content or a layout mark on a descendant
    /// set the mark; the opening animation (opacity only) does not redo the layout.
    retained: Retained,
    /// Marks the modal when the controller opens or closes it, so the
    /// containers above, which remember an idle and clean subtree until
    /// something is marked, visit it again.
    open_watch: Watch,
    /// Open or not at the last layout.
    laid_out_open: Cell<Option<bool>>,
    /// Whether the content carried a layout mark, with the mark
    /// counter it was read at (`(marks, marked)`): no new mark, same answer.
    /// Dropped by every layout (a layout clears marks without counting).
    content_marked: Cell<Option<(u64, bool)>>,
    /// Notified when the modal closes itself.
    on_dismiss: Option<DismissHook>,
    /// Asked before closing itself (Escape, Back, click outside): `false`
    /// keeps the dialog open (unsaved changes, for instance).
    confirm: Option<ConfirmHook>,
    /// Height follows the content between (min, max).
    height_range: Option<(f32, f32)>,
    /// Height fitted to the content at the last layout.
    fitted_height: Cell<Option<f32>>,
    /// (content width, min, max) the fitted height was found
    /// under; the same key lets the next layout start from it.
    fit_key: Cell<Option<(f32, f32, f32)>>,
    initial_focus: InitialFocus,
    /// Open order among modals: the last opened is on top.
    stamp: iron_engine_core::core::modal_order::ModalStamp,
    /// Predictive Back progress (0 to 1): the dialog shrinks to 90 %.
    back: f32,
    /// Inner column of the scroll view: its height is the content's natural one.
    scroll_inner: WidgetId,
    /// The close button asked to close; served after its event.
    close_requested: std::rc::Rc<Cell<bool>>,
    /// The content column carries the close button row (on by default).
    close_button: bool,
    /// Required decision: nothing but the content's own actions closes it.
    required: bool,
    /// Per-instance changes over the theme's `Dialog` slot.
    style: iron_controls::widget_kit::style::StyleOverride,
}

/// Scrollable content with the close button row drawn above it. The row
/// comes last in the children (a reversed column), so focus starts in the
/// content and Tab reaches the close button after the dialog's actions. The
/// row is `close_row` dp tall (the theme's `modal` group).
#[cfg_attr(feature = "inspector", track_caller)]
fn dialog_column(
    scroll: Md3ScrollView,
    close: Option<(&'static UiStrings, std::rc::Rc<Cell<bool>>)>,
    close_row: f32,
) -> FlexContainer {
    let mut column = FlexContainer::col();
    column.style.direction = iron_engine_core::layout::FlexDirection::ColumnReverse;
    column.style.width = CssValue::Percent(100.0);
    column.style.height = CssValue::Percent(100.0);
    let mut scroll = scroll;
    scroll.style.flex_grow = 1.0;
    scroll.style.flex_shrink = 1.0;
    column.add_child(scroll);
    if let Some((strings, requested)) = close {
        let mut row = FlexContainer::row();
        row.style.width = CssValue::Percent(100.0);
        row.style.height = CssValue::Dp(close_row);
        row.style.flex_shrink = 0.0;
        row.style.justify_content = Some(iron_engine_core::layout::JustifyContent::FlexEnd);
        row.add_child(
            super::icon_button::Md3IconButton::new(md3_icons::Md3IconPaths::CLOSE, strings.close)
                .with_tooltip(strings.close)
                .with_on_click(move || requested.set(true)),
        );
        column.add_child(row);
    }
    column
}

/// Some descendant of `widget` (itself included) carries a layout mark.
fn layout_marked(widget: &dyn Widget) -> bool {
    widget
        .dirty_flags()
        .is_some_and(|flags| flags.is_dirty(Dirty::LAYOUT))
        || widget
            .children()
            .iter()
            .any(|child| layout_marked(child.as_ref()))
}
impl Md3Modal {
    /// Requests the focus for the first target of the content marked with
    /// `with_autofocus(true)`, if any. The request applies after the
    /// layout, past the focus trap's own choice of the first action (or of
    /// the dialog itself).
    ///
    /// The search asks every widget for its
    /// [`autofocus_target`](Widget::autofocus_target) alone: the target is
    /// what takes the focus, and it need not be the widget that names it (a
    /// range slider names its first thumb, a number field its text field).
    /// A target that is a widget of the content must be focusable itself; a
    /// target that is no widget there is a virtual part (a thumb) and
    /// counts.
    fn request_marked_focus(&self) {
        let mut targets = Vec::new();
        let mut focusable = std::collections::HashMap::new();
        iron_engine_core::core::widget::walk_semantic(self.content.as_ref(), &mut |w| {
            focusable.insert(w.id(), w.is_focusable());
            if let Some(target) = w.autofocus_target() {
                targets.push(target);
            }
        });
        let marked = targets
            .into_iter()
            .find(|target| focusable.get(target).copied().unwrap_or(true));
        if let Some(id) = marked {
            iron_engine_core::core::interaction::request_focus_after_layout(id);
        }
    }

    /// [`layout_marked`] of the content, walked once per mark: the
    /// open modal answered every `layout_clean` by walking its whole content.
    fn content_layout_marked(&self) -> bool {
        let now = iron_engine_core::core::dirty::marks();
        if let Some((seen, marked)) = self.content_marked.get() {
            if seen == now {
                return marked;
            }
        }
        let marked = layout_marked(self.content.as_ref());
        self.content_marked.set(Some((now, marked)));
        marked
    }

    /// Creates a modal whose visibility is driven by `controller`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(
        base: impl Widget + 'static,
        content: impl Widget + 'static,
        controller: ModalController,
    ) -> Self {
        let mut content = content;
        apply_dialog_spacing(&mut content);
        let scroll = Md3ScrollView::new(content);
        let scroll_inner = scroll.children().first().map_or(scroll.id(), |c| c.id());
        let strings = UiStrings::of(Locale::default());
        let close_requested = std::rc::Rc::new(Cell::new(false));
        let metrics = UiMetrics::default();
        let content = dialog_column(
            scroll,
            Some((strings, close_requested.clone())),
            metrics.components().modal.close_row,
        );
        let retained = Retained::new();
        let open = controller.0;
        let open_watch = Watch::new(move || {
            let _ = open.get();
        })
        .marking(retained.flags().clone(), Dirty::LAYOUT | Dirty::PAINT);
        Self {
            motion_seen: Default::default(),
            reveal: InteractiveTransition::new(0.0, SpringPreset::DefaultEffects),
            entrance: PanelEntrance::Own,
            reduced_motion: false,
            wake_binding: Default::default(),
            id: WidgetId::next(),
            base: Box::new(base),
            content: Box::new(content),
            layout: SubtreeLayout::default(),
            controller,
            viewport: Cell::new(LayoutRect::default()),
            title: None,
            description: None,
            strings,
            metrics,
            width: 560.0,
            height: 400.0,
            was_open: false,
            light_dismiss: true,
            top: None,
            retained,
            open_watch,
            laid_out_open: Cell::new(None),
            content_marked: Cell::new(None),
            on_dismiss: None,
            height_range: None,
            fitted_height: Cell::new(None),
            fit_key: Cell::new(None),
            initial_focus: InitialFocus::default(),
            confirm: None,
            stamp: iron_engine_core::core::modal_order::ModalStamp::new(),
            back: 0.0,
            scroll_inner,
            close_requested,
            close_button: true,
            required: false,
            style: iron_controls::widget_kit::style::StyleOverride::NONE,
        }
    }
    /// Explicit changes over the theme's `Dialog` slot for this component
    /// (corner, fill, border, material, elevation).
    pub fn style(&self) -> &iron_controls::widget_kit::style::StyleOverride {
        &self.style
    }
    /// Per-instance style: what it sets replaces the theme's value for
    /// this component only; the rest follows the theme. The surface has
    /// no interaction state: state patches in `style` change nothing.
    #[must_use]
    pub fn with_style(mut self, style: iron_controls::widget_kit::style::StyleOverride) -> Self {
        self.style = style;
        self
    }
    /// Changes the per-instance style and repaints, only if it changed.
    pub fn set_style(&mut self, style: iron_controls::widget_kit::style::StyleOverride) {
        if self.style != style {
            self.style = style;
            self.retained.mark(
                iron_engine_core::core::dirty::Dirty::LAYOUT
                    | iron_engine_core::core::dirty::Dirty::PAINT,
            );
        }
    }
    /// Shows or hides the close button (X) at the top end of the dialog.
    /// On by default, as in the main design systems; a required decision
    /// ([`with_required_decision`](Self::with_required_decision)) hides it.
    pub fn with_close_button(mut self, enabled: bool) -> Self {
        self.close_button = enabled;
        self.sync_close_row();
        self
    }
    /// Required decision: the dialog only closes through its own actions
    /// (the controller). A click outside, the close button, Escape and the
    /// system Back are refused, and the close button is hidden. Use it when
    /// the user must choose before going on.
    pub fn with_required_decision(mut self, required: bool) -> Self {
        self.required = required;
        self.sync_close_row();
        self
    }
    /// Whether the close button is shown.
    pub fn has_close_button(&self) -> bool {
        self.close_button && !self.required
    }
    /// Takes the theme's height of the close button row.
    fn sync_close_row_height(&mut self, metrics: UiMetrics) {
        self.metrics = metrics;
        let height = CssValue::Dp(metrics.components().modal.close_row);
        // Looked at without the mutable access, which counts as a change of
        // the child: at rest nothing is touched and the frame is skipped.
        let stale = self
            .content
            .downcast_ref::<FlexContainer>()
            .and_then(|column| column.children.get(1))
            .and_then(|c| c.downcast_ref::<FlexContainer>())
            .is_some_and(|row| row.style.height != height);
        if !stale {
            return;
        }
        let Some(column) = self.content.as_any_mut().downcast_mut::<FlexContainer>() else {
            return;
        };
        let Some(row) = column
            .children
            .get_mut(1)
            .and_then(|c| c.as_any_mut().downcast_mut::<FlexContainer>())
        else {
            return;
        };
        if row.style.height != height {
            row.style.height = height;
            self.retained.mark(Dirty::LAYOUT);
        }
    }
    /// Adds or removes the close button row to match the settings.
    fn sync_close_row(&mut self) {
        let want = self.has_close_button();
        let Some(column) = self.content.as_any_mut().downcast_mut::<FlexContainer>() else {
            return;
        };
        let has = column.children.len() > 1;
        if want && !has {
            let requested = self.close_requested.clone();
            let probe = dialog_column(
                Md3ScrollView::new(FlexContainer::col()),
                Some((self.strings, requested)),
                self.metrics.components().modal.close_row,
            );
            if let Some(row) = probe.children.into_iter().nth(1) {
                column.children.push(row);
            }
        } else if !want && has {
            column.children.truncate(1);
        }
        self.retained.mark(Dirty::LAYOUT);
    }
    /// Builds the modal over an already boxed base (the dialog host
    /// wraps whatever tree it currently holds).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_base_box(
        base: Box<dyn Widget>,
        content: impl Widget + 'static,
        controller: ModalController,
    ) -> Self {
        let mut modal = Self::new(FlexContainer::new(FlexDivStyle::col()), content, controller);
        modal.base = base;
        modal
    }
    /// Open, or still animating its exit.
    pub fn is_visible(&self) -> bool {
        self.visible()
    }
    /// Hands the base back (leaving an empty placeholder), so a host
    /// can unwrap a closed dialog without rebuilding its tree.
    pub fn take_base(&mut self) -> Box<dyn Widget> {
        self.retained.mark(Dirty::LAYOUT);
        std::mem::replace(
            &mut self.base,
            Box::new(FlexContainer::new(FlexDivStyle::col())),
        )
    }
    /// Sets the title.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }
    /// Sets the dialog's supporting text: what a screen reader reads after
    /// the title (the dialog node's description). Not painted; the
    /// content shows it.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
    /// Updates the accessibility title; no work if unchanged.
    pub(crate) fn set_title(&mut self, title: &str) {
        if self.title.as_deref() != Some(title) {
            self.title = Some(title.to_owned());
            self.retained.mark(Dirty::PAINT);
        }
    }
    /// Sets the width and height of the dialog.
    pub fn with_size(mut self, width: f32, height: f32) -> Self {
        if width.is_finite() && height.is_finite() {
            self.width = width.max(48.0);
            self.height = height.max(48.0);
        }
        self
    }
    with_id_builder!();
    /// Called with the reason when the modal closes itself (Escape or
    /// a click outside with light dismiss). Closing through the controller
    /// does not call it.
    pub fn with_on_dismiss(mut self, callback: impl Fn(ModalDismissReason) + 'static) -> Self {
        self.on_dismiss = Some(DismissHook(std::rc::Rc::new(callback)));
        self
    }
    /// Asked before the dialog closes itself (Escape, the system Back or a
    /// click outside); returning `false` keeps it open, for unsaved changes.
    /// Closing through the controller is not asked. Same contract as the
    /// sheets' `with_confirm_state_change`.
    pub fn with_confirm_dismiss(
        mut self,
        confirm: impl Fn(ModalDismissReason) -> bool + 'static,
    ) -> Self {
        self.confirm = Some(ConfirmHook(std::rc::Rc::new(confirm)));
        self
    }
    /// The dialog height follows its content (plus the 16 dp insets),
    /// clamped to `min..=max` dp; the width stays the one of `with_size`.
    pub fn with_height_range(mut self, min: f32, max: f32) -> Self {
        if min.is_finite() && max.is_finite() {
            let min = min.max(48.0);
            self.height_range = Some((min, max.max(min)));
        }
        self
    }
    /// Current dialog height: fitted to the content or the fixed one.
    pub fn dialog_height(&self) -> f32 {
        self.fitted_height.get().unwrap_or(self.height)
    }
    fn dismiss(&mut self, reason: ModalDismissReason) {
        if self.required {
            return;
        }
        if self
            .confirm
            .as_ref()
            .is_some_and(|confirm| !(confirm.0)(reason))
        {
            return;
        }
        self.controller.close();
        if let Some(hook) = self.on_dismiss.clone() {
            (hook.0)(reason);
        }
    }
    /// Natural height of the content inside the scroll view, as laid out.
    fn natural_content_height(&self, r: LayoutRect) -> Option<f32> {
        let mut boxes = LayoutBoxes::default();
        self.layout
            .collect(self.content.as_ref(), r, r, &mut Vec::new(), &mut boxes);
        let row = if self.has_close_button() {
            self.metrics.components().modal.close_row
        } else {
            0.0
        };
        boxes.get(&self.scroll_inner).map(|b| b.height + row)
    }
    /// Places the dialog `top` dp below the top of the viewport
    /// (never past the centered position) instead of centering it.
    pub fn with_top_offset(mut self, top: Option<f32>) -> Self {
        self.top = top.filter(|t| t.is_finite()).map(|t| t.max(0.0));
        self
    }
    /// Sets whether tapping outside the dialog closes it (on by default).
    pub fn with_light_dismiss(mut self, enabled: bool) -> Self {
        self.light_dismiss = enabled;
        self
    }
    /// Chooses where focus goes when the modal opens.
    pub fn with_initial_focus(mut self, focus: InitialFocus) -> Self {
        self.initial_focus = focus;
        self
    }
    /// How the dialog comes in and leaves (builder): its own way, in place or out
    /// of an element of the page (see [`PanelEntrance`]).
    #[must_use]
    pub fn with_entrance(mut self, entrance: PanelEntrance) -> Self {
        self.entrance = entrance;
        self
    }
    /// Enables or disables the animated reveal.
    pub fn with_animated_reveal(mut self, enabled: bool) -> Self {
        self.reveal.set_enabled(enabled);
        self
    }
    fn visible(&self) -> bool {
        self.controller.is_open() || self.reveal.value() > 0.0
    }
    fn rect(&self, viewport: LayoutRect) -> LayoutRect {
        let width = self.width.min((viewport.width - 32.0).max(0.0));
        let height = self.dialog_height().min((viewport.height - 32.0).max(0.0));
        let centered = (viewport.height - height) * 0.5;
        let y = match self.top {
            Some(top) => top.min(centered.max(0.0)),
            None => centered,
        };
        LayoutRect::new(
            viewport.x + (viewport.width - width) * 0.5,
            viewport.y + y,
            width,
            height,
        )
    }
    /// The card as laid out in `viewport`, and the scale a predictive Back
    /// gives it (1.0 at rest, 0.9 at the end of the gesture).
    fn card(&self, viewport: LayoutRect) -> (LayoutRect, f32) {
        let progress = if self.controller.is_open() {
            self.back
        } else {
            0.0
        };
        (self.rect(viewport), 1.0 - 0.1 * progress)
    }
    /// Where the card is drawn and how opaque: the entrance, and the
    /// predictive Back.
    fn card_pose(&self, viewport: LayoutRect) -> (Affine2, f32) {
        let (r, s) = self.card(viewport);
        let (pose, opacity) = self
            .entrance
            .pose(r, self.reveal.value(), self.reduced_motion);
        if s < 1.0 {
            let shrunk = Affine2::scale(s, s).around(r.x + r.width * 0.5, r.y + r.height * 0.5);
            (shrunk.then(pose), opacity)
        } else {
            (pose, opacity)
        }
    }
    /// The card as painted: the laid-out card shrunk around its centre by the
    /// predictive Back. The paint transform and the focus ring both use it.
    fn card_rect(&self, viewport: LayoutRect) -> LayoutRect {
        let (card, s) = self.card(viewport);
        LayoutRect::new(
            card.x + card.width * (1.0 - s) * 0.5,
            card.y + card.height * (1.0 - s) * 0.5,
            card.width * s,
            card.height * s,
        )
    }
    fn content_rect(&self, viewport: LayoutRect) -> LayoutRect {
        self.rect(viewport).inset(16.0, 16.0)
    }
    fn owns(widget: &dyn Widget, id: WidgetId) -> bool {
        iron_engine_core::core::widget::find_widget(widget, id).is_some()
    }
    /// A modal opened later sits in the wrapped page: it is on top, whatever
    /// its place in the tree, and takes the pointer, Escape, Back and focus.
    fn base_on_top(&self) -> bool {
        self.base.top_modal_stamp() > self.modal_stamp()
    }
}

/// Material 3 dialog spacing for a plain column (one with no style
/// of its own): 24 dp insets (16 from the dialog, 8 here; the close button
/// row already clears the top), 16 dp between blocks, and the trailing
/// actions, a row of buttons or one button, aligned to the end. Content with
/// its own style, or that is not a column, is left as the caller built it.
fn apply_dialog_spacing(content: &mut dyn Widget) {
    let Some(column) = content.as_any_mut().downcast_mut::<FlexContainer>() else {
        return;
    };
    if column.style != FlexDivStyle::col() {
        return;
    }
    column.style = FlexDivStyle::col()
        .with_gap(16.0)
        .with_padding(0.0, 8.0, 8.0, 8.0);
    let is_button = |w: &dyn Widget| w.as_any().is::<Md3Button>();
    let Some(last) = column.children.last_mut() else {
        return;
    };
    if is_button(last.as_ref()) {
        // One trailing button: put it in an end-aligned row of its own.
        let Some(button) = column.children.pop() else {
            return;
        };
        let mut row = FlexContainer::new(actions_row_style());
        row.children.push(button);
        column.children.push(Box::new(row));
    } else if let Some(row) = last.as_any_mut().downcast_mut::<FlexContainer>() {
        let actions = row.style.direction == iron_engine_core::layout::FlexDirection::Row
            && !row.children.is_empty()
            && row.children.iter().all(|c| is_button(c.as_ref()));
        if actions {
            if row.style.justify_content.is_none() {
                row.style.justify_content = Some(iron_engine_core::layout::JustifyContent::FlexEnd);
            }
            if row.style.width == CssValue::Auto {
                row.style.width = CssValue::Percent(100.0);
            }
            if matches!(row.style.gap_col, CssValue::Px(g) | CssValue::Dp(g) if g == 0.0) {
                row.style.gap_col = CssValue::Dp(8.0);
                row.style.gap_row = CssValue::Dp(8.0);
            }
        }
    }
}

/// Row of dialog actions: full width, 8 dp apart, aligned to the end.
fn actions_row_style() -> FlexDivStyle {
    FlexDivStyle::row()
        .with_width(CssValue::Percent(100.0))
        .with_gap(8.0)
        .with_justify_content(iron_engine_core::layout::JustifyContent::FlexEnd)
}
impl Widget for Md3Modal {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        let open = self.controller.is_open();
        self.retained.is_clean()
            && self.laid_out_open.get() == Some(open)
            && self.base.retained_layout()
            && self.base.layout_clean()
            && !(self.visible() && self.content_layout_marked())
    }
    /// Idle when no open or close waits for `tick` (the controller
    /// marks the modal through `open_watch`), the reveal is still at the
    /// end it aims for, and the base, and the content while it shows, are
    /// idle.
    fn tick_idle(&self) -> bool {
        let open = self.controller.is_open();
        let target = if open { 1.0 } else { 0.0 };
        !self.retained.flags().needs_tick()
            && open == self.was_open
            && !self.reveal.is_active()
            && self.reveal.target() == target
            && self.base.dirty_flags().is_some()
            && self.base.tick_idle()
            && (!self.visible()
                || (self.content.dirty_flags().is_some() && self.content.tick_idle()))
    }
    fn requires_ordered_paint(&self) -> bool {
        self.visible() || self.base.requires_ordered_paint()
    }
    fn request_keyboard_reveal(&mut self, target: WidgetId) -> bool {
        if self.controller.is_open() && !self.base_on_top() {
            self.content.request_keyboard_reveal(target)
        } else {
            self.base.request_keyboard_reveal(target)
        }
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn active_capture_widget(&self) -> Option<WidgetId> {
        if self.controller.is_open() && !self.base_on_top() {
            self.content.active_capture_widget()
        } else {
            self.base.active_capture_widget()
        }
    }
    fn predictive_back(&mut self, progress: Option<f32>) -> bool {
        if !self.controller.is_open() || self.base_on_top() {
            return self.base.predictive_back(progress);
        }
        if self.content.predictive_back(progress) {
            return true;
        }
        self.back = progress
            .filter(|p| p.is_finite())
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        true
    }
    fn dismiss_active_modal(&mut self) -> bool {
        if !self.controller.is_open() || self.base_on_top() {
            return self.base.dismiss_active_modal();
        }
        // A committed (or refused) predictive Back ends its preview.
        self.back = 0.0;
        if !self.content.dismiss_active_modal() {
            self.dismiss(ModalDismissReason::Escape);
        }
        true
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        self.reveal.set_motion(&ctx.motion);
        self.sync_close_row_height(ctx.ui_metrics);
        let strings = ctx.strings();
        if !std::ptr::eq(strings, self.strings) {
            self.strings = strings;
            // The close button takes the name and hint of the new language.
            if let Some(column) = self.content.as_any_mut().downcast_mut::<FlexContainer>() {
                column.children.truncate(1);
            }
            self.sync_close_row();
        }
        self.layout.set_context(ctx);
        // This layout clears the content's marks without counting.
        self.content_marked.set(None);
        // Only a change of the engine's policy is applied here.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        self.viewport.set(LayoutRect::new(
            0.0,
            0.0,
            ctx.viewport_width,
            ctx.viewport_height,
        ));
        let style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0));
        let key = RetainedContainer::children_key(std::slice::from_ref(&self.base));
        if self.layout_clean() {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        // Opening: a descendant marked `with_autofocus(true)` takes the
        // initial focus over `initial_focus` (asked after the content's layout).
        let opening = self.controller.is_open() && self.laid_out_open.get() != Some(true);
        self.laid_out_open.set(Some(self.controller.is_open()));
        let start = engine.slot_cursor();
        if self.visible() {
            let viewport = LayoutRect::new(0.0, 0.0, ctx.viewport_width, ctx.viewport_height);
            // Lay out at the largest height, read the content's
            // natural height, then settle on the fitted one. With no
            // range, the asked height is the minimum and the dialog grows to
            // its content within the window, so nothing scrolls behind a
            // frame while there is room on screen.
            let (min, max) = self
                .height_range
                .unwrap_or((self.height, self.height.max(viewport.height - 32.0)));
            // The content's natural height (its column in the scroll
            // view does not grow or shrink) does not depend on the dialog
            // height, only on the width. Under the same width and range the
            // last fitted height is laid out first: a content that keeps its
            // height is laid out once, and only a new height (or the first
            // fit) lays it out again. Before, every pass laid the content
            // out at the largest height and then at the fitted one.
            let key = (self.content_rect(viewport).width, min, max);
            let first = self
                .fitted_height
                .get()
                .filter(|_| self.fit_key.get() == Some(key))
                .unwrap_or(max);
            self.fit_key.set(Some(key));
            self.fitted_height.set(Some(first));
            let r = self.content_rect(viewport);
            self.layout.layout(&mut self.content, r.width, r.height);
            let natural = self.natural_content_height(r);
            let fitted = natural.map_or(
                if self.height_range.is_some() {
                    max
                } else {
                    min
                },
                |natural| (natural + 32.0).clamp(min, max),
            );
            self.fitted_height.set(Some(fitted));
            if fitted != first {
                let r = self.content_rect(viewport);
                self.layout.layout(&mut self.content, r.width, r.height);
            }
        }
        if opening && self.visible() {
            self.request_marked_focus();
        }
        // The content's layout above cleared its marks.
        self.content_marked.set(None);
        let child = self.base.laid_out(engine, ctx);
        let parent = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(parent, &[child]);
        self.retained
            .record(engine, start, parent, ctx, &style, key)
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        std::slice::from_ref(&self.base)
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        std::slice::from_mut(&mut self.base)
    }
    /// Base and content of the modal (even when closed), for generic lookups.
    fn visit_children_mut<'a>(&'a mut self, visit: &mut dyn FnMut(&'a mut (dyn Widget + 'static))) {
        visit(self.base.as_mut());
        visit(self.content.as_mut());
    }
    fn semantic_children(&self) -> Vec<&dyn Widget> {
        // A modal opened later in the page covers this one: the
        // semantic tree shows it (its own content), not this dialog's.
        if self.controller.is_open() && !self.base_on_top() {
            vec![self.content.as_ref()]
        } else {
            vec![self.base.as_ref()]
        }
    }
    fn keyboard_focus_scope(&self) -> Option<KeyboardFocusScope> {
        // A modal opened later in the wrapped page is on top and traps focus.
        if !self.controller.is_open() || self.base_on_top() {
            return self.base.keyboard_focus_scope();
        }
        // The reusable trap (an inner scope of the content wins).
        Some(overlay_core::trap_scope(
            self.id,
            self.content.as_ref(),
            self.initial_focus == InitialFocus::Dialog,
        ))
    }
    fn is_focusable(&self) -> bool {
        self.controller.is_open() && self.initial_focus == InitialFocus::Dialog
    }
    /// The ring of the focused dialog goes around the card it paints (the
    /// `Dialog` slot's rectangle and corners, shrunk like the card under a
    /// predictive Back), not around `rect`, the window its scrim covers
    /// (IMM-V5). The card is placed in the window viewport it was painted
    /// in, like `render_overlay`.
    fn focus_ring(
        &self,
        _rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        iron_engine_core::core::widget::FocusRing::slot(
            theme,
            self.card_rect(self.viewport.get()),
            md3_design::app_style::StyleSlot::Dialog,
        )
    }
    fn overlay_uses_window_viewport(&self) -> bool {
        true
    }
    fn overlay_is_modal(&self) -> bool {
        self.visible()
    }
    fn modal_stamp(&self) -> u64 {
        self.stamp.track(self.controller.is_open())
    }
    fn accessibility_node(
        &self,
        r: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
        if !self.controller.is_open() {
            return None;
        }
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Dialog, r)
                .with_modal(true)
                .with_label(
                    self.title
                        .clone()
                        .unwrap_or_else(|| self.strings.dialog.to_owned()),
                )
                .with_description(self.description.clone()),
        )
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn ordered_paint(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        if overlay && self.visible() {
            if let Some(scene) = self.layout.paint(
                self.content.as_ref(),
                self.content_rect(clip),
                self.rect(clip),
                theme,
                false,
            ) {
                let own = primitives
                    .get(..primitives.len().saturating_sub(scene.primitives.len()))
                    .unwrap_or_default();
                // Predictive Back: the scrim stays, the dialog shrinks to
                // 90 % around its centre. An entrance moves it too.
                let (matrix, opacity) = self.card_pose(clip);
                let shrunk = matrix != Affine2::IDENTITY;
                let (scrim, panel) = if shrunk {
                    own.split_at(own.len().min(1))
                } else {
                    (own.get(..0).unwrap_or_default(), own)
                };
                let mut commands = Vec::new();
                iron_engine_core::scene::paint::append_paint(&mut commands, scrim, &[]);
                if !scrim.is_empty() {
                    out.push(iron_engine_core::scene::paint::PaintCommand::Transform {
                        matrix: Affine2::IDENTITY,
                        clip,
                        opacity: self.reveal.value(),
                        commands: std::mem::take(&mut commands),
                    });
                }
                iron_engine_core::scene::paint::append_paint(&mut commands, panel, &[]);
                commands.extend(scene.commands.iter().cloned());
                out.push(iron_engine_core::scene::paint::PaintCommand::Transform {
                    matrix,
                    clip,
                    opacity,
                    commands,
                });
                return;
            }
        }
        iron_engine_core::scene::paint::append_paint(out, primitives, text);
    }
    fn render_overlay(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.viewport.set(clip);
        if !self.visible() {
            return;
        }
        // M3 scrim role at 32 %; the dialog container is the `Dialog` slot of
        // the theme (corners, fill, border, material, elevation).
        let scheme = theme.scheme();
        let mut scrim = overlay_core::scrim(clip, 0.32);
        let [sr, sg, sb, _] = scheme.scrim.to_linear_f32_rgba();
        scrim.bg_color = [sr, sg, sb, 0.32];
        out.push(scrim);
        let r = self.rect(clip);
        let resolved = iron_controls::widget_kit::style::resolve(
            theme,
            md3_design::app_style::StyleSlot::Dialog,
            &self.style,
            r.height,
        );
        out.push(iron_controls::widget_kit::style::paint_surface(
            theme, &resolved, r, clip, 1.0,
        ));
        if let Some(scene) = self.layout.paint(
            self.content.as_ref(),
            self.content_rect(clip),
            r,
            theme,
            true,
        ) {
            out.extend(scene.primitives.iter().copied());
        }
    }
    fn render_overlay_text(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.visible() {
            if let Some(scene) = self.layout.paint(
                self.content.as_ref(),
                self.content_rect(clip),
                self.rect(clip),
                theme,
                false,
            ) {
                out.extend(scene.text.iter().cloned());
            }
        }
    }
    fn collect_overlay_hit_boxes(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        boxes: &mut LayoutBoxes,
    ) {
        if !self.controller.is_open() {
            return;
        }
        self.viewport.set(clip);
        hits.push(WidgetHitBox {
            geometry: None,
            id: self.id,
            rect: clip,
            clip,
            z_layer: u32::MAX / 2,
            is_focusable: self.initial_focus == InitialFocus::Dialog,
        });
        let start = hits.len();
        self.layout.collect(
            self.content.as_ref(),
            self.content_rect(clip),
            self.rect(clip),
            hits,
            boxes,
        );
        for hit in hits.iter_mut().skip(start) {
            hit.z_layer = hit.z_layer.saturating_add(u32::MAX / 2 + 1);
        }
        iron_engine_core::core::widget::place_hit_boxes(
            self.card_pose(clip).0,
            clip,
            hits.get_mut(start..).unwrap_or_default(),
        );
    }
    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        self.base.update_layout_boxes(boxes);
        if self.controller.is_open() {
            let mut embedded = LayoutBoxes::default();
            self.layout.collect(
                self.content.as_ref(),
                self.content_rect(self.viewport.get()),
                self.rect(self.viewport.get()),
                &mut Vec::new(),
                &mut embedded,
            );
            self.content.update_layout_boxes(&embedded);
        }
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        r: LayoutRect,
    ) -> EventResponse {
        if self.controller.is_open() {
            if target == self.id {
                return self.handle_event(event, r);
            }
            if Self::owns(self.content.as_ref(), target) {
                // Only a response that changed something can have moved the
                // dialog's content: an ignored hover costs no layout.
                let local = event.placed(self.card_pose(self.viewport.get()).0);
                let response = self.content.dispatch_event_to_target(target, &local, r);
                if self.close_requested.replace(false) {
                    self.dismiss(ModalDismissReason::Escape);
                }
                if response != EventResponse::Ignored {
                    self.layout.invalidate();
                    // Focus moving into the dialog (it does on open) only
                    // repaints; anything else may resize the content.
                    if !matches!(event.kind, DomEventKind::Focus | DomEventKind::Blur) {
                        self.retained.mark(Dirty::LAYOUT);
                    }
                }
                return response;
            }
            // A modal opened later inside the page is on top and
            // gets its events; otherwise the page under the scrim is inert.
            let stamp = self.modal_stamp();
            return overlay_core::route_under_modal(self.base.as_mut(), stamp, target, event, r);
        }
        if Self::owns(self.content.as_ref(), target) {
            return overlay_core::route_closed_content(self.content.as_mut(), target, event, r);
        }
        self.base.dispatch_event_to_target(target, event, r)
    }
    fn handle_event(&mut self, event: &DomEvent, _: LayoutRect) -> EventResponse {
        if !self.controller.is_open() {
            return EventResponse::Ignored;
        }
        // Moving over the scrim or the dialog's own surface changes nothing
        // visible: no frame. Blocking comes from the hit box, not from
        // consuming the move.
        if is_hover(event) {
            return EventResponse::Ignored;
        }
        if overlay_core::is_escape(event) {
            self.dismiss(ModalDismissReason::Escape);
        } else if self.light_dismiss
            && !self.required
            && overlay_core::light_dismiss(
                event,
                overlay_core::DismissOn::Click,
                &[self.rect(self.viewport.get())],
            )
        {
            self.dismiss(ModalDismissReason::ClickOutside);
        }
        EventResponse::Consumed
    }
    fn handle_global_shortcut(&mut self, event: &DomEvent, boxes: &LayoutBoxes) -> EventResponse {
        if self.controller.is_open() {
            EventResponse::Consumed
        } else {
            self.base.handle_global_shortcut(event, boxes)
        }
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        self.reveal.set_reduced_motion(reduced);
        self.reveal
            .set_target(if self.controller.is_open() { 1.0 } else { 0.0 });
        self.layout.set_reduced_motion(reduced);
        self.base.set_reduced_motion(reduced);
        self.content.set_reduced_motion(reduced);
    }
    fn tick(&mut self, dt: f32) -> bool {
        let open = self.controller.is_open();
        self.reveal.set_target(if open { 1.0 } else { 0.0 });
        let moving = self.reveal.tick(dt);
        let changed = open != self.was_open;
        self.was_open = open;
        // Opening/closing relayouts through `laid_out_open`; a content widget
        // whose tick changes its size marks itself (`layout_marked`).
        let _ = self.open_watch.take();
        let base = tick_child(self.base.as_mut(), dt);
        let content = open && tick_child(self.content.as_mut(), dt);
        base | content | changed | moving
    }
    fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.wake_binding.bind(&self.controller.0, wakeup.clone());
        self.base.set_wakeup_notifier(wakeup.clone());
        self.content.set_wakeup_notifier(wakeup);
    }
    fn collect_layout_diagnostics(
        &self,
        out: &mut Vec<(
            WidgetId,
            iron_engine_core::layout::engine::LayoutStabilization,
        )>,
    ) {
        self.base.collect_layout_diagnostics(out);
        if self.controller.is_open() {
            out.push((self.id, self.layout.status()));
            self.content.collect_layout_diagnostics(out);
        }
    }
}
