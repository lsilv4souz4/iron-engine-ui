//! `Md3Inplace`, text that becomes a field when edited in place.
//!
//! At rest it shows the text as a button (`BodyLarge`, with a pencil) whose accessible
//! name is "Edit &lt;text&gt;" (localized). Click or Enter/Space open an
//! [`Md3TextField`] with the value. Enter confirms (`with_on_commit`), Esc cancels
//! and restores the previous text. After confirming or cancelling, focus returns
//! to the display button (requested via `request_focus`); on opening, focus goes to the
//! field.
//!
//! The swapped content is the only child; the widget takes the id of the current
//! content, as `Md3ScrollView` does with its view. No timers: the
//! swap happens inside the event that requested it.
use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_core::core::accessibility::AccessibleNode;
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, RetainedContainer};
use iron_engine_core::core::interaction::request_focus;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use crate::widgets::actions::{ButtonVariant, Md3Button};
use crate::widgets::inputs::Md3TextField;

/// Pencil (Material Symbols `edit`), as an SVG path: the edit sign.
const EDIT_ICON: &str = md3_icons::Md3IconPaths::EDIT;
// Esc key (DOM key code).
use iron_controls::widget_kit::expressive_support::KEY_ESCAPE;

/// Intent recorded by the callbacks and consumed after the event.
#[derive(Debug)]
enum Outcome {
    Edit,
    Commit(String),
}

type CommitHook = Rc<dyn Fn(&str)>;

/// Editable in-place text: shows the text and switches to edit mode.
pub struct Md3Inplace {
    content: Vec<Box<dyn Widget>>,
    text: String,
    editing: bool,
    outcome: Rc<RefCell<Option<Outcome>>>,
    on_commit: Option<CommitHook>,
    retained: RetainedContainer,
    strings: &'static UiStrings,
}

impl std::fmt::Debug for Md3Inplace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Inplace")
            .field("text", &self.text)
            .field("editing", &self.editing)
            .finish_non_exhaustive()
    }
}

impl Md3Inplace {
    /// Creates the widget with the displayed text.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(display_text: impl Into<String>) -> Self {
        let mut this = Self {
            content: Vec::new(),
            text: display_text.into(),
            editing: false,
            outcome: Rc::new(RefCell::new(None)),
            on_commit: None,
            retained: RetainedContainer::new(),
            strings: UiStrings::of(Locale::default()),
        };
        this.content = vec![this.display()];
        this
    }

    /// Called with the confirmed text (Enter). Not called on cancel.
    pub fn with_on_commit(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_commit = Some(Rc::new(callback));
        self
    }

    /// Confirmed text (or the initial one).
    pub fn text(&self) -> &str {
        &self.text
    }

    /// `true` while the field is open.
    pub fn is_editing(&self) -> bool {
        self.editing
    }

    /// Id of the element that has focus now (button or field).
    pub fn active_id(&self) -> WidgetId {
        self.content.first().map_or(WidgetId(0), |child| child.id())
    }

    fn display(&self) -> Box<dyn Widget> {
        let outcome = self.outcome.clone();
        let button = Md3Button::new(self.text.clone(), ButtonVariant::Text)
            .with_icon(EDIT_ICON)
            .with_on_click(move || *outcome.borrow_mut() = Some(Outcome::Edit));
        Box::new(DisplayButton {
            label: fill(self.strings.edit_template, &[&self.text]),
            text: self.text.clone(),
            template: self.strings.edit_template,
            inner: button,
        })
    }

    fn enter_edit(&mut self) {
        let outcome = self.outcome.clone();
        let field = Md3TextField::new(self.strings.edit_text_field)
            .with_value(self.text.clone())
            .with_on_submit(move |value| {
                *outcome.borrow_mut() = Some(Outcome::Commit(value.to_string()));
            });
        let id = field.id();
        self.content = vec![Box::new(field)];
        self.editing = true;
        self.retained.mark(Dirty::LAYOUT);
        request_focus(id);
    }

    fn leave_edit(&mut self) {
        self.content = vec![self.display()];
        self.editing = false;
        self.retained.mark(Dirty::LAYOUT);
        if let Some(child) = self.content.first() {
            request_focus(child.id());
        }
    }

    /// Applies the intent recorded by the callbacks and the unconsumed Esc.
    fn settle(&mut self, event: &DomEvent, response: EventResponse) -> EventResponse {
        let outcome = self.outcome.borrow_mut().take();
        match outcome {
            Some(Outcome::Edit) if !self.editing => self.enter_edit(),
            Some(Outcome::Commit(value)) if self.editing => {
                self.text = value;
                if let Some(hook) = self.on_commit.clone() {
                    hook(&self.text);
                }
                self.leave_edit();
            }
            _ => {
                let escape = matches!(
                    event.kind,
                    DomEventKind::KeyDown { key_code, .. } if key_code == KEY_ESCAPE
                );
                if self.editing && escape && response == EventResponse::Ignored {
                    self.leave_edit();
                    return EventResponse::Consumed;
                }
            }
        }
        response
    }
}

impl Widget for Md3Inplace {
    iron_engine_core::retained_container!(retained, content);

    fn id(&self) -> WidgetId {
        self.content.first().map_or(WidgetId(0), |child| child.id())
    }

    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        let strings = ctx.strings();
        if !std::ptr::eq(self.strings, strings) {
            self.strings = strings;
            self.retained.mark(Dirty::LAYOUT);
        }
        let style = FlexDivStyle::row();
        let key = RetainedContainer::children_key(&self.content);
        if self.retained.clean(&self.content) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let node = match self.content.first_mut() {
            Some(child) => child.laid_out(engine, ctx),
            None => engine.fallback_leaf_node(),
        };
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.content
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.content
    }

    fn render(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        _out: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let response = self
            .content
            .first_mut()
            .map_or(EventResponse::Ignored, |child| {
                child.handle_event(event, rect)
            });
        self.settle(event, response)
    }

    fn tick(&mut self, dt: f32) -> bool {
        iron_engine_core::core::dirty::tick_children(&mut self.content, dt)
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        if let Some(child) = self.content.first_mut() {
            child.set_reduced_motion(reduced);
        }
    }
}

/// Display button with the accessible name "Edit <text>" (localized).
struct DisplayButton {
    label: String,
    /// Displayed text and label template, to redo `label` when the locale changes.
    text: String,
    template: &'static str,
    inner: Md3Button,
}

impl std::fmt::Debug for DisplayButton {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DisplayButton")
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

impl Widget for DisplayButton {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        self.inner.dirty_flags()
    }

    fn retained_layout(&self) -> bool {
        self.inner.retained_layout()
    }

    fn layout_clean(&self) -> bool {
        self.inner.layout_clean()
    }

    fn tick_idle(&self) -> bool {
        self.inner.tick_idle()
    }

    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.inner.paint_effects()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.inner.cursor_at(point, rect)
    }

    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        let template = ctx.strings().edit_template;
        if !std::ptr::eq(self.template, template) {
            self.template = template;
            self.label = fill(template, &[&self.text]);
        }
        self.inner.laid_out(engine, ctx)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.inner.render(rect, clip, theme, out);
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        self.inner.render_text(rect, clip, theme, out);
    }

    fn is_focusable(&self) -> bool {
        self.inner.is_focusable()
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        self.inner.focus_ring(rect, theme)
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.inner.handle_event(event, rect)
    }

    fn tick(&mut self, dt: f32) -> bool {
        iron_engine_core::core::widget::tick_child(&mut self.inner, dt)
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.inner.set_reduced_motion(reduced);
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = self.inner.accessibility_node(rect)?;
        node.label = Some(self.label.clone());
        Some(node)
    }
}
