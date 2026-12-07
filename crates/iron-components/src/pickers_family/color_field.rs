//! # Color field
//!
//! `Md3ColorField` is an [`Md3TextField`] that shows the color as `#RRGGBB`, with
//! a color swatch at the start and a `palette` icon button at the end. The button
//! opens an [`Md3Popover`] with the [`Md3SpectrumPicker`] (default) or, with
//! [`ColorPickerKind::Tonal`], the [`Md3ColorPicker`] (with a hexadecimal field).
//!
//! - Choosing a color in the picker updates the text and calls `on_change`.
//! - Typing a valid hex (`#0af`, `00AAFF`, with or without `#`, 3 or 6
//!   digits) changes the color; invalid text shows an error and keeps the color.
//! - Keyboard: the button is an accessible node (Enter/Space through assistive
//!   technology); Alt+Down arrow in the field also opens it. On opening, focus
//!   enters the picker; Escape and a click outside close it and focus returns to the field.
//! - No work at rest: everything is synchronized in event dispatch.

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, Widget, WidgetId};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::color::Argb;

use crate::pickers_family::color_picker::Md3ColorPicker;
use crate::pickers_family::date_field::FieldRetained;
use crate::pickers_family::spectrum_picker::Md3SpectrumPicker;
use iron_controls::inputs::{Md3TextField, TrailingAction};
use iron_controls::popover::{Md3Popover, PopoverController, PopoverTrigger};

type ColorCallback = Rc<dyn Fn(Argb)>;

/// Which picker the popover of [`Md3ColorField`] holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorPickerKind {
    /// [`Md3SpectrumPicker`]: any color (saturation/brightness square, hue bar).
    #[default]
    Spectrum,
    /// [`Md3ColorPicker`]: Material 3 tonal swatches (HCT).
    Tonal,
}

/// State the child callbacks leave for the field to apply.
#[derive(Default)]
struct Pending {
    picked: Cell<Option<Argb>>,
    typed: Cell<bool>,
}

/// Reads `#RGB`, `#RRGGBB`, `RGB` or `RRGGBB` (surrounding spaces ignored).
pub fn parse_hex_color(text: &str) -> Option<Argb> {
    let digits = text.trim();
    let digits = digits.strip_prefix('#').unwrap_or(digits);
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    let channel = |shift: u32| ((value >> shift) & 0xFF) as u8;
    match digits.len() {
        6 => Some(Argb::from_rgb(channel(16), channel(8), channel(0))),
        3 => {
            let nib = |shift: u32| (((value >> shift) & 0xF) as u8) * 0x11;
            Some(Argb::from_rgb(nib(8), nib(4), nib(0)))
        }
        _ => None,
    }
}

thread_local! {
    /// Text the user is typing in a color field with a fixed id, for
    /// the instance a rebuild puts in its place ("#336" already reads as a
    /// color: the app rebuilds, and the field must not become "#333366").
    static TYPED: std::cell::RefCell<Option<(WidgetId, String)>> =
        const { std::cell::RefCell::new(None) };
}

/// Color text field with a picker in a popover (see the module).
pub struct Md3ColorField {
    popover: Md3Popover<Md3TextField>,
    picker_id: WidgetId,
    kind: ColorPickerKind,
    color: Argb,
    pending: Rc<Pending>,
    on_change: Option<ColorCallback>,
    strings: &'static UiStrings,
    controller: PopoverController,
    fixed: Option<WidgetId>,
    /// The controller is the field's own (the app gave none): the
    /// open picker is carried across a rebuild.
    own_controller: bool,
    marks: FieldRetained,
}

impl std::fmt::Debug for Md3ColorField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3ColorField")
            .field("color", &self.color.to_hex())
            .field("open", &self.popover.is_open())
            .finish()
    }
}

impl Md3ColorField {
    /// Creates the field with the label and the initial color.
    /// ```
    /// use iron_components::widgets::color_field::Md3ColorField;
    /// use md3_design::color::Argb;
    ///
    /// let field = Md3ColorField::new("Color", Argb::from_rgb(0x67, 0x50, 0xA4))
    ///     .with_on_change(|c| println!("{}", c.to_hex()));
    /// assert_eq!(field.text(), "#6750A4");
    /// ```
    pub fn new(label: impl Into<String>, color: Argb) -> Self {
        let mut field = Self::build(
            label.into(),
            color,
            ColorPickerKind::default(),
            PopoverController::new(),
            None,
        );
        field.own_controller = true;
        field.popover.mark_own_controller();
        field
    }

    /// Chooses the popover picker (default [`ColorPickerKind::Spectrum`]).
    pub fn with_picker(self, kind: ColorPickerKind) -> Self {
        if kind == self.kind {
            return self;
        }
        let (controller, fixed) = (self.controller.clone(), self.fixed);
        self.rebuilt(kind, controller, fixed)
    }

    /// Fixed id (for example `WidgetId::from_key`) for an app that
    /// rebuilds the field on every `on_change` (a region that redraws when
    /// its model changes). The new instance keeps the focus, the hex text
    /// being typed and, in the spectrum, the drag in progress. Keep the popover
    /// open across rebuilds with [`with_controller`](Self::with_controller).
    pub fn with_id(self, id: WidgetId) -> Self {
        let (kind, controller) = (self.kind, self.controller.clone());
        self.rebuilt(kind, controller, Some(id))
    }

    /// Opens and closes the picker through `controller`. An app that
    /// keeps the controller outside the part it rebuilds keeps the picker
    /// open: with [`with_id`](Self::with_id), the rebuilt field takes the
    /// open popover over without animating it again or moving the focus.
    pub fn with_controller(mut self, controller: PopoverController) -> Self {
        let (kind, fixed) = (self.kind, self.fixed);
        self.own_controller = false;
        self.rebuilt(kind, controller, fixed)
    }

    /// Controller that opens and closes the picker.
    pub fn controller(&self) -> &PopoverController {
        &self.controller
    }

    fn rebuilt(
        self,
        kind: ColorPickerKind,
        controller: PopoverController,
        fixed: Option<WidgetId>,
    ) -> Self {
        let label = self.popover.anchor().label().to_owned();
        let own = self.own_controller;
        let mut next = Self::build(label, self.color, kind, controller, fixed);
        next.on_change = self.on_change;
        if own {
            next.own_controller = true;
            next.popover.mark_own_controller();
        }
        next
    }

    /// Picker used in the popover.
    pub fn picker_kind(&self) -> ColorPickerKind {
        self.kind
    }

    fn build(
        label: String,
        color: Argb,
        kind: ColorPickerKind,
        controller: PopoverController,
        fixed: Option<WidgetId>,
    ) -> Self {
        let pending = Rc::new(Pending::default());
        let strings = UiStrings::of(Locale::default());
        let open = controller.clone();
        let typed = pending.clone();
        let mut field = Md3TextField::new(label)
            // Empty icon: reserves the leading slot, the swatch is painted there.
            .with_leading_icon("")
            .with_trailing_icon(
                md3_icons::Md3IconPaths::PALETTE,
                strings.color_picker_open,
                move || open.open(),
            )
            .with_on_change(move |_| typed.typed.set(true));
        if let Some(id) = fixed {
            field = field.with_id(id);
        }
        field.set_value(color.to_hex());
        // Rebuilt while the user types, the typed text stays.
        if let Some(text) = fixed.and_then(typed_text_of) {
            if parse_hex_color(&text) == Some(color) {
                field.set_value(text);
            }
        }
        field.set_cursor_pos(field.value().len());
        let picked = pending.clone();
        let picker_key = fixed.map(|id| WidgetId::from_key((id.0, "color-picker")));
        let (content, picker_id): (Box<dyn Widget>, WidgetId) = match kind {
            ColorPickerKind::Spectrum => {
                let mut picker = Md3SpectrumPicker::new(color)
                    .with_on_change(move |c| picked.picked.set(Some(c)));
                if let Some(id) = picker_key {
                    picker = picker.with_id(id);
                }
                let id = picker.id();
                (Box::new(picker), id)
            }
            ColorPickerKind::Tonal => {
                let mut picker = Md3ColorPicker::new(color)
                    .with_hex_input(true)
                    .with_hue_chroma_controls(true)
                    .with_on_color_changed(move |hct| picked.picked.set(Some(hct.argb())));
                if let Some(id) = picker_key {
                    picker.id = id;
                }
                let id = picker.id;
                (Box::new(picker), id)
            }
        };
        let mut popover = Md3Popover::from_boxed_fixed(field, content, fixed)
            .with_trigger(PopoverTrigger::Manual)
            .with_controller(controller.clone())
            .with_label(strings.color_picker_open);
        if fixed.is_some() {
            popover = popover.adopt_open();
        }
        Self {
            popover,
            picker_id,
            kind,
            color,
            pending,
            on_change: None,
            strings,
            controller,
            fixed,
            own_controller: false,
            marks: FieldRetained::new(),
        }
    }

    /// Called when the user changes the color (picker or valid text).
    pub fn with_on_change(mut self, callback: impl Fn(Argb) + 'static) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Current color.
    pub fn color(&self) -> Argb {
        self.color
    }

    /// Changes the color without calling `on_change`.
    pub fn set_color(&mut self, color: Argb) {
        self.marks.mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        self.color = color;
        self.write_text();
        self.push_to_picker();
    }

    /// Current text of the field.
    pub fn text(&self) -> &str {
        self.popover.anchor().value()
    }

    /// Current error message (text that is not a color).
    pub fn error_text(&self) -> Option<&str> {
        self.popover.anchor().error_text()
    }

    /// Whether the picker is open.
    pub fn is_open(&self) -> bool {
        self.popover.is_open()
    }

    /// Opens the picker (like the icon button).
    pub fn open(&mut self) {
        self.marks.mark(Dirty::PAINT | Dirty::TEXT);
        self.popover.anchor_mut().activate_trailing();
    }

    /// Closes the picker.
    pub fn close(&self) {
        self.marks.mark(Dirty::PAINT | Dirty::TEXT);
        self.popover.close();
    }

    /// Inner text field.
    pub fn text_field(&self) -> &Md3TextField {
        self.popover.anchor()
    }

    /// Inner tonal picker (with [`ColorPickerKind::Tonal`]; lives in the
    /// popover, even when closed).
    pub fn picker_mut(&mut self) -> Option<&mut Md3ColorPicker> {
        self.find_child::<Md3ColorPicker>()
    }

    /// Inner spectrum picker (with [`ColorPickerKind::Spectrum`]).
    pub fn spectrum_mut(&mut self) -> Option<&mut Md3SpectrumPicker> {
        self.find_child::<Md3SpectrumPicker>()
    }

    fn find_child<T: Widget + 'static>(&mut self) -> Option<&mut T> {
        let id = self.picker_id;
        let mut found: Option<&mut T> = None;
        self.popover.visit_children_mut(&mut |child| {
            if found.is_none() {
                found = find_picker::<T>(child, id);
            }
        });
        found
    }

    /// Id of the inner picker.
    pub fn picker_id(&self) -> WidgetId {
        self.picker_id
    }

    fn write_text(&mut self) {
        self.marks.mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        if let Some(id) = self.fixed {
            TYPED.with(|t| {
                let mut t = t.borrow_mut();
                if t.as_ref().is_some_and(|(owner, _)| *owner == id) {
                    *t = None;
                }
            });
        }
        let field = self.popover.anchor_mut();
        field.set_value(self.color.to_hex());
        field.set_cursor_pos(field.value().len());
        field.set_selection_anchor(None);
        field.set_error_text(None);
        field.set_validity(Default::default());
    }

    fn push_to_picker(&mut self) {
        let color = self.color;
        if let Some(picker) = self.picker_mut() {
            if picker.current_hct.argb() != color {
                picker.set_color(color);
            }
        }
        if let Some(picker) = self.spectrum_mut() {
            if picker.color() != color {
                picker.set_color(color);
            }
        }
    }

    fn change(&mut self, color: Argb) {
        if color == self.color {
            return;
        }
        self.marks.mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        self.color = color;
        if let Some(callback) = self.on_change.clone() {
            callback(color);
        }
    }

    /// Applies what the child callbacks left behind.
    fn sync(&mut self) {
        if let Some(color) = self.pending.picked.take() {
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
            self.pending.typed.set(false);
            self.change(color);
            self.write_text();
        }
        if self.pending.typed.replace(false) {
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
            match parse_hex_color(self.popover.anchor().value()) {
                Some(color) => {
                    self.popover.anchor_mut().set_error_text(None);
                    if let Some(id) = self.fixed {
                        let text = self.popover.anchor().value().to_owned();
                        TYPED.with(|t| *t.borrow_mut() = Some((id, text)));
                    }
                    self.change(color);
                    self.push_to_picker();
                }
                None => {
                    let message = format!("{}: #RRGGBB", self.strings.color_picker_hex);
                    self.popover.anchor_mut().set_error_text(Some(message));
                }
            }
        }
    }

    /// Alt+Down on the field opens; blur normalizes a valid text.
    fn field_key(&mut self, event: &DomEvent) -> Option<EventResponse> {
        self.marks.mark(Dirty::PAINT | Dirty::TEXT);
        match event.kind {
            DomEventKind::KeyDown { alt: true, .. }
                if KeyCode::from_event(event) == Some(KeyCode::ArrowDown) =>
            {
                self.open();
                Some(EventResponse::Consumed)
            }
            DomEventKind::Blur if self.popover.anchor().error_text().is_none() => {
                // write_text also lets the typed text go.
                self.write_text();
                None
            }
            _ => None,
        }
    }
}

fn typed_text_of(id: WidgetId) -> Option<String> {
    TYPED.with(|t| {
        t.borrow()
            .as_ref()
            .filter(|(owner, _)| *owner == id)
            .map(|(_, text)| text.clone())
    })
}

fn find_picker<T: Widget + 'static>(widget: &mut dyn Widget, id: WidgetId) -> Option<&mut T> {
    if widget.id() == id {
        return widget.downcast_mut::<T>();
    }
    widget
        .children_mut()
        .iter_mut()
        .find_map(|child| find_picker::<T>(child.as_mut(), id))
}

impl Widget for Md3ColorField {
    popover_field_widget!();
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.popover.render(rect, clip, theme, out);
        // Swatch in the leading slot: the value itself, outlined by a theme role.
        let body = self.popover.anchor().body_rect(rect);
        let size = 20.0;
        let swatch = LayoutRect::new(
            rect.x + 14.0,
            body.y + (body.height - size) * 0.5,
            size,
            size,
        );
        let scheme = theme.scheme();
        out.push(GpuPrimitiveInstance {
            bounds: swatch.to_array(),
            clip_bounds: clip.intersect(body).to_array(),
            corner_radii: iron_controls::widget_kit::style::corners(
                theme,
                md3_design::tokens::CornerRole::ExtraSmall,
                0.0,
            ),
            bg_color: self.color.to_linear_f32_rgba(),
            border_color: scheme.outline.to_linear_f32_rgba(),
            notch_data: [0.0, 0.0, 1.0, 0.0],
            ..Default::default()
        });
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        let strings = ctx.strings();
        if !std::ptr::eq(strings, self.strings) {
            self.strings = strings;
            let icon = match self.popover.anchor().trailing_action() {
                Some(TrailingAction::Icon { icon, .. }) => Some(*icon),
                _ => None,
            };
            if let Some(icon) = icon {
                self.popover
                    .anchor_mut()
                    .set_trailing_action(Some(TrailingAction::Icon {
                        icon,
                        label: strings.color_picker_open.to_owned(),
                    }));
            }
            self.popover.set_label(strings.color_picker_open);
        }
        self.marks.layout(&mut self.popover, engine, ctx)
    }
    fn tick(&mut self, dt: f32) -> bool {
        let active = iron_engine_core::core::widget::tick_child(&mut self.popover, dt);
        self.sync();
        self.marks.track(active)
    }
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.marks.mark(Dirty::PAINT | Dirty::TEXT);
        if let Some(response) = self.field_key(event) {
            return response;
        }
        let response = self.popover.handle_event(event, rect);
        self.sync();
        response
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        self.marks.mark(Dirty::PAINT | Dirty::TEXT);
        if target == self.popover.id() {
            if let Some(response) = self.field_key(event) {
                return response;
            }
        }
        let response = self.popover.dispatch_event_to_target(target, event, rect);
        self.sync();
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn rect() -> LayoutRect {
        LayoutRect::new(0.0, 0.0, 320.0, 56.0)
    }

    fn typed(field: &mut Md3ColorField, text: &str) {
        let id = field.id();
        field.dispatch_event_to_target(
            id,
            &DomEvent::new(DomEventKind::AccessibilitySetValue(text.into())),
            rect(),
        );
    }

    #[test]
    fn parses_short_and_long_hex() {
        assert_eq!(parse_hex_color("#0af"), Some(Argb::from_rgb(0, 0xAA, 0xFF)));
        assert_eq!(
            parse_hex_color("00AAFF"),
            Some(Argb::from_rgb(0, 0xAA, 0xFF))
        );
        assert_eq!(parse_hex_color("zz"), None);
        assert_eq!(parse_hex_color("#12345"), None);
        assert_eq!(parse_hex_color("+12"), None);
    }

    #[test]
    fn icon_opens_the_picker() {
        let mut field = Md3ColorField::new("Color", Argb::from_rgb(1, 2, 3));
        assert!(!field.is_open());
        let id = field.id();
        let trailing = field.text_field().trailing_action_id();
        let response = field.dispatch_event_to_target(
            id,
            &DomEvent::new(DomEventKind::AccessibilityItem {
                target: trailing,
                activate: true,
            }),
            rect(),
        );
        assert_eq!(response, EventResponse::Consumed);
        assert!(field.is_open());
        assert!(field.has_open_popup() || field.is_open());
        let picker = field.picker_id();
        let shows = field
            .semantic_children()
            .iter()
            .any(|w| iron_engine_core::core::widget::find_widget(*w, picker).is_some());
        assert!(shows, "the picker appears in the semantic tree when opened");
    }

    #[test]
    fn alt_down_opens_the_picker() {
        let mut field = Md3ColorField::new("Color", Argb::from_rgb(1, 2, 3));
        let id = field.id();
        let key = DomEvent::new(DomEventKind::KeyDown {
            key_code: 40,
            shift: false,
            ctrl: false,
            alt: true,
        });
        field.dispatch_event_to_target(id, &key, rect());
        assert!(field.is_open());
    }

    #[test]
    fn choosing_in_the_picker_updates_text_and_callback() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let mut field = Md3ColorField::new("Color", Argb::from_rgb(1, 2, 3))
            .with_picker(ColorPickerKind::Tonal)
            .with_on_change(move |c| log.borrow_mut().push(c));
        field.open();
        let chosen = field.picker_mut().map(|p| p.set_hex("#3366CC"));
        assert_eq!(chosen, Some(true));
        field.tick(0.0);
        let picked = field.color();
        assert_eq!(
            field.picker_mut().map(|p| p.current_hct.argb()),
            Some(picked)
        );
        assert_ne!(picked, Argb::from_rgb(1, 2, 3));
        assert_eq!(field.text(), picked.to_hex());
        assert!(field.text().starts_with('#') && field.text().len() == 7);
        assert_eq!(seen.borrow().as_slice(), &[picked]);
    }

    #[test]
    fn typing_valid_hex_updates_color_and_picker() {
        let mut field = Md3ColorField::new("Color", Argb::from_rgb(1, 2, 3))
            .with_picker(ColorPickerKind::Tonal);
        typed(&mut field, "#0af");
        assert_eq!(field.color(), Argb::from_rgb(0, 0xAA, 0xFF));
        assert_eq!(field.error_text(), None);
        typed(&mut field, "00AAFF");
        assert_eq!(field.color(), Argb::from_rgb(0, 0xAA, 0xFF));
        typed(&mut field, "112233");
        assert_eq!(field.color(), Argb::from_rgb(0x11, 0x22, 0x33));
        let picker = field.picker_mut().map(|p| p.current_hct.argb());
        assert_eq!(picker.map(|c| c.to_hex()), Some("#112233".to_string()));
    }

    #[test]
    fn invalid_text_shows_error_and_keeps_color() {
        let calls = Rc::new(Cell::new(0));
        let count = calls.clone();
        let old = Argb::from_rgb(1, 2, 3);
        let mut field =
            Md3ColorField::new("Color", old).with_on_change(move |_| count.set(count.get() + 1));
        typed(&mut field, "zz");
        assert_eq!(field.color(), old);
        assert!(field.error_text().is_some());
        assert_eq!(calls.get(), 0);
    }

    #[test]
    fn spectrum_is_the_default_picker() {
        let mut field = Md3ColorField::new("Color", Argb::from_rgb(1, 2, 3));
        assert_eq!(field.picker_kind(), ColorPickerKind::Spectrum);
        assert!(field.picker_mut().is_none());
        typed(&mut field, "#3366CC");
        let picker = field.spectrum_mut().map(|p| p.color());
        assert_eq!(picker, Some(Argb::from_rgb(0x33, 0x66, 0xCC)));
    }

    #[test]
    fn set_color_is_silent() {
        let calls = Rc::new(Cell::new(0));
        let count = calls.clone();
        let mut field = Md3ColorField::new("Color", Argb::from_rgb(1, 2, 3))
            .with_on_change(move |_| count.set(count.get() + 1));
        field.set_color(Argb::from_rgb(0xFF, 0, 0));
        assert_eq!(field.text(), "#FF0000");
        assert_eq!(calls.get(), 0);
    }
}
