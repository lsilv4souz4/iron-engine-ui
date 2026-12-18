//! # Spectrum color picker
//!
//! `Md3SpectrumPicker` is the "free" color picker of applications (like those of
//! image editors and browsers): the user chooses any color.
//!
//! From top to bottom:
//!
//! 1. Saturation (x) and brightness (y) square for the current hue, in HSV.
//! 2. Hue bar (0 to 360°).
//! 3. Opacity bar, optional ([`Md3SpectrumPicker::with_alpha`]).
//! 4. Swatch (initial color and current color) and hexadecimal field.
//! 5. R, G and B fields (0 to 255), optional.
//! 6. Preset colors and recent colors.
//!
//! The state is stored in HSV: the hue is not lost when saturation or
//! brightness reach zero. The gradients are vector scenes with a linear
//! gradient ([`PaintCommand::Vector`]), recorded again only when the hue,
//! color (opacity bar), size or theme change. At rest there is no
//! work: nothing animates and `tick` only runs when the recents list changes.
//!
//! Keyboard: arrows move the focused marker (Shift = larger step); in the
//! square, left/right change saturation and up/down brightness.
//!
//! ```
//! use iron_components::widgets::spectrum_picker::Md3SpectrumPicker;
//! use md3_design::color::Argb;
//!
//! let picker = Md3SpectrumPicker::new(Argb::from_rgb(0x21, 0x96, 0xF3))
//!     .with_alpha(true)
//!     .with_on_change(|c| println!("{}", c.to_hex()));
//! assert_eq!(picker.color(), Argb::from_rgb(0x21, 0x96, 0xF3));
//! ```

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode, AccessibleRange};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::graph::Signal;
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::Watch;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    EventResponse, FlexContainer, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{frame_scale_factor, CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::layout::NodeId;
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::{
    Canvas2D, CanvasColor, GradientStop, PaintCommand, Path2D, VectorHandle, VectorPaint,
    VectorScene,
};
use md3_design::color::Argb;

use iron_controls::inputs::Md3TextField;
use iron_controls::number_field::Md3NumberField;

/// Most recent colors kept.
const RECENT_MAX: usize = 8;
const SQUARE_HEIGHT: f32 = 168.0;
const BAR_HEIGHT: f32 = 24.0;
const TRACK_HEIGHT: f32 = 14.0;
const THUMB_RADIUS: f32 = 9.0; // geometry: spectrum thumb
/// 36 dp swatches 12 dp apart sit on a 48 dp pitch: each keeps a 48 dp
/// touch target between its neighbours.
const SWATCH: f32 = 36.0;
const SWATCH_GAP: f32 = 12.0;
pub(super) const CHECKER: f32 = 6.0;
const PREVIEW: f32 = 48.0;

/// Default palette: 16 common colors.
const DEFAULT_PRESETS: [u32; 16] = [
    0xFF000000, 0xFFFFFFFF, 0xFF9E9E9E, 0xFFF44336, 0xFFE91E63, 0xFF9C27B0, 0xFF673AB7, 0xFF3F51B5,
    0xFF2196F3, 0xFF00BCD4, 0xFF009688, 0xFF4CAF50, 0xFFCDDC39, 0xFFFFEB3B, 0xFFFF9800, 0xFF795548,
];

/// What a picker with a fixed id hands to the instance a rebuild puts
/// in its place (the app rebuilds on every `on_change`, even mid-drag).
#[derive(Debug, Clone, PartialEq)]
struct Carry {
    picker: WidgetId,
    /// Color of the last user change, and its HSV (the hue survives gray).
    color: Argb,
    hsv: Hsv,
    /// Part being dragged: its new instance keeps following the pointer.
    dragging: Option<WidgetId>,
    /// Hex text the user is typing, when it reads as `color`.
    typed: Option<String>,
}

iron_thread_store::thread_store! {
    static CARRY: RefCell<Option<Carry>> = const { RefCell::new(None) };
}

fn carry_of(picker: WidgetId) -> Option<Carry> {
    CARRY.with(|c| c.borrow().clone().filter(|c| c.picker == picker))
}

fn update_carry(picker: WidgetId, color: Argb, hsv: Hsv, edit: impl FnOnce(&mut Carry)) {
    CARRY.with(|slot| {
        let mut slot = slot.borrow_mut();
        let carry = slot.get_or_insert_with(|| Carry {
            picker,
            color,
            hsv,
            dragging: None,
            typed: None,
        });
        if carry.picker != picker {
            *carry = Carry {
                picker,
                color,
                hsv,
                dragging: None,
                typed: None,
            };
        }
        edit(carry);
    });
}

/// State shared among the parts of the picker.
struct Core {
    hsv: Hsv,
    alpha: f64,
    original: Argb,
    show_alpha: bool,
    presets: Vec<Argb>,
    recent: Option<Signal<Vec<Argb>>>,
    /// The user changed the color since the last `sync`.
    changed: bool,
    /// The user confirmed the color (released, clicked a swatch, Enter).
    confirm: bool,
    /// The change came from the hex field (do not rewrite the typed text).
    from_text: bool,
    /// Marks of the painted parts, to repaint together.
    flags: Vec<DirtyFlags>,
    strings: &'static UiStrings,
    /// Id fixed with [`Md3SpectrumPicker::with_id`]: the state is carried
    /// to a rebuilt instance.
    fixed: Option<WidgetId>,
}

impl Core {
    fn rgb(&self) -> (u8, u8, u8) {
        hsv_to_rgb(self.hsv)
    }
    fn alpha_byte(&self) -> u8 {
        (self.alpha * 255.0).round().clamp(0.0, 255.0) as u8
    }
    fn argb(&self) -> Argb {
        let (r, g, b) = self.rgb();
        Argb::from_argb(self.alpha_byte(), r, g, b)
    }
    fn hue_color(&self) -> Argb {
        let (r, g, b) = hsv_to_rgb(Hsv {
            h: self.hsv.h,
            s: 1.0,
            v: 1.0,
        });
        Argb::from_rgb(r, g, b)
    }
    fn touch(&self) {
        for flags in &self.flags {
            flags.mark(Dirty::PAINT);
        }
    }
    /// User change in HSV/opacity. Returns whether it changed.
    fn user_set(&mut self, hsv: Hsv, alpha: f64) -> bool {
        let hsv = Hsv {
            h: hsv.h.clamp(0.0, 360.0),
            s: hsv.s.clamp(0.0, 1.0),
            v: hsv.v.clamp(0.0, 1.0),
        };
        let alpha = alpha.clamp(0.0, 1.0);
        if hsv == self.hsv && alpha == self.alpha {
            return false;
        }
        self.hsv = hsv;
        self.alpha = alpha;
        self.changed = true;
        self.from_text = false;
        self.touch();
        true
    }
    /// User change coming from a ready-made color (hex, RGB, swatch).
    fn user_set_argb(&mut self, color: Argb) -> bool {
        let hsv = rgb_to_hsv(color.r(), color.g(), color.b(), self.hsv);
        let alpha = if self.show_alpha {
            color.a() as f64 / 255.0
        } else {
            self.alpha
        };
        let before = self.argb();
        let changed = self.user_set(hsv, alpha);
        // Same color with a different HSV (e.g. hue of a gray) does not notify.
        if changed && self.argb() == before {
            self.changed = false;
        }
        changed
    }
    fn program_set(&mut self, color: Argb) {
        self.hsv = rgb_to_hsv(color.r(), color.g(), color.b(), self.hsv);
        self.alpha = color.a() as f64 / 255.0;
        self.touch();
    }
}

type Shared = Rc<RefCell<Core>>;

macro_rules! debug_part {
    ($($ty:ident),*) => {$(
        impl std::fmt::Debug for $ty {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($ty)).field("id", &self.id).finish_non_exhaustive()
            }
        }
    )*};
}

// ---------------------------------------------------------------------------
// O seletor
// ---------------------------------------------------------------------------

/// What the child fields left for the picker to apply.
#[derive(Default)]
struct Pending {
    typed: Cell<bool>,
    submitted: Cell<bool>,
    rgb: [Cell<Option<f64>>; 3],
}

type ColorCallback = Rc<dyn Fn(Argb)>;

/// Spectrum color picker (see the module).
pub struct Md3SpectrumPicker {
    /// The widest the picker gets.
    max_width: iron_engine_core::css::MaxWidth,
    inner: FlexContainer,
    shared: Shared,
    pending: Rc<Pending>,
    hex_id: WidgetId,
    rgb_ids: [WidgetId; 3],
    rgb_inputs: bool,
    on_change: Option<ColorCallback>,
    strings: &'static UiStrings,
}

impl std::fmt::Debug for Md3SpectrumPicker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3SpectrumPicker")
            .field("color", &self.color().to_hex_with_alpha())
            .finish_non_exhaustive()
    }
}

impl Default for Md3SpectrumPicker {
    fn default() -> Self {
        Self::new(Argb::from_rgb(0x21, 0x96, 0xF3))
    }
}

fn find_mut<T: Widget + 'static>(widget: &mut dyn Widget, id: WidgetId) -> Option<&mut T> {
    if widget.id() == id {
        return widget.downcast_mut::<T>();
    }
    widget
        .children_mut()
        .iter_mut()
        .find_map(|child| find_mut::<T>(child.as_mut(), id))
}

fn grow(child: impl Widget + 'static) -> FlexContainer {
    let mut style = FlexDivStyle::col()
        .with_flex_grow(1.0)
        .with_width(CssValue::Dp(0.0));
    style.flex_shrink = 1.0;
    style.min_width = CssValue::Dp(0.0);
    FlexContainer::new(style).with_child(child)
}

impl Md3SpectrumPicker {
    /// Creates the picker with the initial color (the opacity of the color is kept).
    pub fn new(color: Argb) -> Self {
        let strings = UiStrings::of(Locale::default());
        let initial = rgb_to_hsv(
            color.r(),
            color.g(),
            color.b(),
            Hsv {
                h: 0.0,
                s: 0.0,
                v: 0.0,
            },
        );
        let shared = Rc::new(RefCell::new(Core {
            hsv: initial,
            alpha: color.a() as f64 / 255.0,
            original: color,
            show_alpha: false,
            presets: DEFAULT_PRESETS.iter().map(|c| Argb(*c)).collect(),
            recent: None,
            changed: false,
            confirm: false,
            from_text: false,
            flags: Vec::new(),
            strings,
            fixed: None,
        }));
        let mut picker = Self {
            max_width: iron_engine_core::css::MaxWidth::dp(320.0),
            inner: FlexContainer::col(),
            shared,
            pending: Rc::new(Pending::default()),
            hex_id: WidgetId::next(),
            rgb_ids: [WidgetId::next(); 3],
            rgb_inputs: true,
            on_change: None,
            strings,
        };
        picker.rebuild();
        picker
    }

    /// Shows the opacity bar and uses `#RRGGBBAA` in the hex field.
    pub fn with_alpha(mut self, alpha: bool) -> Self {
        self.shared.borrow_mut().show_alpha = alpha;
        self.rebuild();
        self
    }

    /// Shows the R, G and B fields (default `true`).
    pub fn with_rgb_inputs(mut self, show: bool) -> Self {
        self.rgb_inputs = show;
        self.rebuild();
        self
    }

    /// Replaces the preset colors.
    pub fn with_presets(mut self, presets: Vec<Argb>) -> Self {
        self.shared.borrow_mut().presets = presets;
        self.rebuild();
        self
    }

    /// Recent colors list, in both directions: the picker puts the confirmed
    /// color at the front (without repeating, at most 8).
    pub fn with_recent(mut self, recent: Signal<Vec<Argb>>) -> Self {
        self.shared.borrow_mut().recent = Some(recent);
        self.rebuild();
        self
    }

    /// Fixed id (for example `WidgetId::from_key`). The parts get ids
    /// derived from it, and an app that rebuilds the picker on every
    /// `on_change` (a region that redraws when its model changes) keeps the
    /// drag in progress, the hue of a gray and the hex text being typed. Call
    /// it after the other builders.
    pub fn with_id(mut self, id: WidgetId) -> Self {
        {
            let mut core = self.shared.borrow_mut();
            core.fixed = Some(id);
            if let Some(carry) = carry_of(id).filter(|c| c.color == core.argb()) {
                core.hsv = carry.hsv;
            }
        }
        self.rebuild();
        self
    }

    /// Called on every user change (during a drag, continuously).
    pub fn with_on_change(mut self, callback: impl Fn(Argb) + 'static) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Current color, with opacity.
    pub fn color(&self) -> Argb {
        self.shared.borrow().argb()
    }

    /// Hue (`0..=360`), saturation and brightness (`0..=1`).
    pub fn hsv(&self) -> (f64, f64, f64) {
        let hsv = self.shared.borrow().hsv;
        (hsv.h, hsv.s, hsv.v)
    }

    /// Replaces the color without calling `on_change` (it also becomes the "initial" color of the swatch).
    pub fn set_color(&mut self, color: Argb) {
        {
            let mut core = self.shared.borrow_mut();
            core.program_set(color);
            core.original = color;
        }
        self.write_hex();
        self.write_rgb();
    }

    /// Widget id.
    pub fn id(&self) -> WidgetId {
        self.inner.id()
    }

    /// Text of the hexadecimal field.
    pub fn hex_text(&self) -> String {
        self.inner
            .children()
            .iter()
            .find_map(|c| iron_engine_core::core::widget::find_widget(c.as_ref(), self.hex_id))
            .and_then(|w| w.downcast_ref::<Md3TextField>())
            .map(|f| f.value().to_owned())
            .unwrap_or_default()
    }

    /// Error of the hexadecimal field (text that is not a color).
    pub fn hex_error(&self) -> Option<String> {
        self.inner
            .children()
            .iter()
            .find_map(|c| iron_engine_core::core::widget::find_widget(c.as_ref(), self.hex_id))
            .and_then(|w| w.downcast_ref::<Md3TextField>())
            .and_then(|f| f.validation_error().map(str::to_owned))
    }

    /// Whether the opacity bar is visible.
    pub fn has_alpha(&self) -> bool {
        self.shared.borrow().show_alpha
    }

    fn rebuild(&mut self) {
        let (show_alpha, hex, fixed) = {
            let core = self.shared.borrow();
            (
                core.show_alpha,
                hex_of(core.argb(), core.show_alpha),
                core.fixed,
            )
        };
        let id = |key: &str| fixed.map_or_else(WidgetId::next, |p| WidgetId::from_key((p.0, key)));
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_padding_all(16.0)
            .with_gap(12.0);
        self.max_width.apply(&mut style);
        style.min_width = CssValue::Dp(280.0);
        style.flex_shrink = 0.0;
        let mut inner = FlexContainer::new(style);
        if let Some(picker) = fixed {
            inner = inner.with_id(picker);
        }
        let mut flags = Vec::new();
        let mut parts = vec![Part::Square, Part::Hue];
        if show_alpha {
            parts.push(Part::Alpha);
        }
        for part in parts {
            let control = Control::new(part, self.shared.clone());
            flags.push(control.retained.handle());
            inner.add_child(control);
        }
        // Amostra + hex.
        let preview = Preview {
            id: id("preview"),
            shared: self.shared.clone(),
            retained: Retained::new(),
        };
        flags.push(preview.retained.handle());
        let typed = self.pending.clone();
        let submitted = self.pending.clone();
        let mut field = Md3TextField::new(self.strings.color_picker_hex)
            .with_id(id("hex"))
            .with_on_change(move |_| typed.typed.set(true))
            .with_on_submit(move |_| submitted.submitted.set(true));
        field.set_value(hex);
        // Rebuilt while the user types ("#336" already reads as a
        // color), the field keeps the typed text instead of "#333366".
        let color = self.shared.borrow().argb();
        if let Some(typed) = fixed
            .and_then(carry_of)
            .and_then(|c| c.typed)
            .filter(|t| parse_hex(t, show_alpha) == Some(color))
        {
            field.set_value(typed);
        }
        field.set_cursor_pos(field.value().len());
        self.hex_id = field.id;
        let mut row_style = FlexDivStyle::row().with_gap(12.0);
        row_style.align_items = Some(iron_engine_core::layout::AlignItems::Center);
        inner.add_child(
            FlexContainer::new(row_style)
                .with_child(preview)
                .with_child(grow(field)),
        );
        if self.rgb_inputs {
            let (r, g, b) = self.shared.borrow().rgb();
            let mut row = FlexContainer::new(FlexDivStyle::row().with_gap(8.0));
            for (i, (label, value)) in [("R", r), ("G", g), ("B", b)].into_iter().enumerate() {
                let pending = self.pending.clone();
                let field = Md3NumberField::new(label, value as f64)
                    .with_range(0.0, 255.0)
                    .with_buttons(false)
                    .with_on_change(move |v| {
                        if let Some(cell) = pending.rgb.get(i) {
                            cell.set(Some(v));
                        }
                    });
                if let Some(id) = self.rgb_ids.get_mut(i) {
                    *id = field.id();
                }
                row.add_child(grow(field));
            }
            inner.add_child(row);
        }
        let swatches = Swatches::new(self.shared.clone());
        flags.push(swatches.retained.handle());
        inner.add_child(swatches);
        self.shared.borrow_mut().flags = flags;
        self.inner = inner;
    }

    fn write_hex(&mut self) {
        let (color, alpha) = {
            let core = self.shared.borrow();
            (core.argb(), core.show_alpha)
        };
        let id = self.hex_id;
        if let Some(field) = find_mut::<Md3TextField>(&mut self.inner, id) {
            field.set_value(hex_of(color, alpha));
            field.set_cursor_pos(field.value().len());
            field.set_selection_anchor(None);
            field.set_validation_error(None);
            field.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    fn write_rgb(&mut self) {
        if !self.rgb_inputs {
            return;
        }
        let (r, g, b) = self.shared.borrow().rgb();
        for (id, value) in self.rgb_ids.into_iter().zip([r, g, b]) {
            if let Some(field) = find_mut::<Md3NumberField>(&mut self.inner, id) {
                if field.value() != value as f64 {
                    field.set_value(value as f64);
                }
            }
        }
    }

    /// Applies what the child callbacks and parts left behind.
    fn sync(&mut self) {
        let show_alpha = self.shared.borrow().show_alpha;
        if self.pending.typed.replace(false) {
            let id = self.hex_id;
            let text = find_mut::<Md3TextField>(&mut self.inner, id)
                .map(|f| f.value().to_owned())
                .unwrap_or_default();
            let parsed = parse_hex(&text, show_alpha);
            if let Some(color) = parsed {
                let mut core = self.shared.borrow_mut();
                core.user_set_argb(color);
                core.from_text = true;
            }
            let message = parsed.is_none().then(|| {
                let format = if show_alpha { "#RRGGBBAA" } else { "#RRGGBB" };
                format!("{}: {format}", self.strings.color_picker_hex)
            });
            if let Some(field) = find_mut::<Md3TextField>(&mut self.inner, id) {
                field.set_validation_error(message);
            }
        }
        if self.pending.submitted.replace(false) && self.hex_error().is_none() {
            self.shared.borrow_mut().confirm = true;
            self.write_hex();
        }
        let rgb: Vec<Option<f64>> = self.pending.rgb.iter().map(Cell::take).collect();
        if rgb.iter().any(Option::is_some) {
            let mut core = self.shared.borrow_mut();
            let current = core.argb();
            let channel = |i: usize, old: u8| {
                rgb.get(i)
                    .copied()
                    .flatten()
                    .map_or(old, |v| v.round().clamp(0.0, 255.0) as u8)
            };
            let next = Argb::from_argb(
                current.a(),
                channel(0, current.r()),
                channel(1, current.g()),
                channel(2, current.b()),
            );
            core.user_set_argb(next);
            core.confirm = true;
        }
        let (changed, confirm, from_text, color, recent) = {
            let mut core = self.shared.borrow_mut();
            let changed = std::mem::take(&mut core.changed);
            let confirm = std::mem::take(&mut core.confirm);
            let from_text = std::mem::take(&mut core.from_text);
            (changed, confirm, from_text, core.argb(), core.recent)
        };
        let (fixed, hsv) = {
            let core = self.shared.borrow();
            (core.fixed, core.hsv)
        };
        if let (Some(picker), true) = (fixed, changed) {
            let typed = from_text.then(|| self.hex_text());
            update_carry(picker, color, hsv, |carry| {
                carry.color = color;
                carry.hsv = hsv;
                carry.typed = typed;
            });
        }
        if changed {
            if !from_text {
                self.write_hex();
            }
            self.write_rgb();
            if let Some(callback) = self.on_change.clone() {
                callback(color);
            }
        }
        if confirm {
            if let Some(recent) = recent {
                recent.update(|list| {
                    list.retain(|c| *c != color);
                    list.insert(0, color);
                    list.truncate(RECENT_MAX);
                });
            }
        }
    }
}

impl Widget for Md3SpectrumPicker {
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
    fn tick(&mut self, dt: f32) -> bool {
        let active = iron_engine_core::core::widget::tick_child(&mut self.inner, dt);
        self.sync();
        active
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let strings = ctx.strings();
        if !std::ptr::eq(strings, self.strings) {
            self.strings = strings;
            self.shared.borrow_mut().strings = strings;
            let id = self.hex_id;
            if let Some(field) = find_mut::<Md3TextField>(&mut self.inner, id) {
                field.set_label(strings.color_picker_hex.to_owned());
                field.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
            }
        }
        self.inner.layout(engine, ctx)
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        out.push(shape(
            rect,
            clip.intersect(rect),
            12.0,
            theme.scheme().surface_container_low,
            Argb::TRANSPARENT,
            0.0,
        ));
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.inner.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.inner.children_mut()
    }
    fn visit_semantic_children<'a>(
        &'a self,
        visit: &mut dyn FnMut(&'a dyn Widget) -> std::ops::ControlFlow<()>,
    ) {
        self.inner.visit_semantic_children(visit);
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let response = self.inner.handle_event(event, rect);
        self.sync();
        response
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        let response = self.inner.dispatch_event_to_target(target, event, rect);
        self.sync();
        response
    }
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let core = self.shared.borrow();
        Some(
            AccessibleNode::new(self.id(), AccessibilityRole::Group, rect)
                .with_label(core.strings.color_picker_label)
                .with_value(hex_of(core.argb(), core.show_alpha)),
        )
    }
}

impl Md3SpectrumPicker {
    with_max_width_builder!(
        /// The widest the picker gets, in dp. The default is 320;
        /// `None` lets it take all the room its container gives.
        field max_width, then rebuild
    );
}

#[cfg(test)]
mod tests;

mod control;
mod hsv;
mod paint;
mod preview;
mod swatches;
use control::*;
use hsv::*;
use paint::*;
use preview::*;
use swatches::*;
