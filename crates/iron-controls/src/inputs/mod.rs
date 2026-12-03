//! # Text Fields and Inputs with HTML5 Validation
//!
//! Md3TextField (Outlined and Filled variants), Md3InputGroup and Md3Select,
//! with measurement and allocation in the layout engine.

mod input_group;
mod select;
mod sensitivity;
mod text_field;

pub use input_group::Md3InputGroup;
pub use select::Md3Select;
pub use sensitivity::zeroize_string;
pub use text_field::{KeyFilter, Md3TextField, TextFieldVariant, TrailingAction};

use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::widget::WidgetId;
use iron_engine_core::text::layout::{wrap_lines, TextLayout};

/// Caret, selection anchor and IME composition of the focused field, by id
/// (one slot: only one field has focus).
#[derive(Debug, Clone, Default)]
// Shared with iron-components.
#[doc(hidden)]
pub struct FocusedEdit {
    // Shared with iron-components.
    #[doc(hidden)]
    pub caret: usize,
    // Shared with iron-components.
    #[doc(hidden)]
    pub anchor: Option<usize>,
    // Shared with iron-components.
    #[doc(hidden)]
    pub preedit: Option<String>,
}

thread_local! {
    static FOCUSED_CARET: std::cell::RefCell<Option<(WidgetId, FocusedEdit)>> =
        const { std::cell::RefCell::new(None) };
}

// Shared with iron-components.
#[doc(hidden)]
pub fn remember_caret(id: WidgetId, caret: usize, anchor: Option<usize>, preedit: Option<&str>) {
    let edit = FocusedEdit {
        caret,
        anchor,
        preedit: preedit.map(str::to_owned),
    };
    FOCUSED_CARET.with(|slot| *slot.borrow_mut() = Some((id, edit)));
}

// Shared with iron-components.
#[doc(hidden)]
pub fn recall_caret(id: WidgetId) -> Option<FocusedEdit> {
    FOCUSED_CARET.with(|slot| {
        slot.borrow()
            .as_ref()
            .filter(|(slot_id, _)| *slot_id == id)
            .map(|(_, edit)| edit.clone())
    })
}

/// A text editor recreated by a rebuild (same id) while the interaction
/// manager keeps it focused: `true` once, at its first layout, so it takes
/// the focus back (and the caret of [`recall_caret`]). `fresh` starts `true`.
// Shared with iron-components.
#[doc(hidden)]
pub fn adopts_rebuilt_focus(fresh: &mut bool, id: WidgetId) -> bool {
    let adopts = std::mem::replace(fresh, false)
        && iron_engine_core::core::interaction::focused_widget_hint() == Some(id);
    if adopts {
        iron_engine_core::core::interaction::note_focus_adopted(id);
    }
    adopts
}

type TextCallback = std::rc::Rc<dyn Fn(&str)>;
type HostWake = std::sync::Arc<dyn Fn() + Send + Sync>;

/// Height of a text field for a width (shared by the field's height
/// closure and [`Md3InputGroup`]). `label_inside` is the Filled/grouped
/// layout (no label slot above the body); `support` is the supporting or
/// error text and `counter` the widest counter text.
// Shared with iron-components.
#[doc(hidden)]
pub fn support_row_height(
    metrics: iron_engine_core::core::metrics::UiMetrics,
    support: Option<&str>,
    counter: Option<&str>,
    width: f32,
) -> f32 {
    let style = metrics.type_style(TypeRole::BodySmall);
    let counter_w = counter.map_or(0.0, |c| TextLayout::shape(c, style.size).width + 16.0);
    let lines = support.filter(|s| !s.is_empty()).map_or(0, |s| {
        wrap_lines(s, style.size, (width - 32.0 - counter_w).max(1.0)).len()
    });
    if lines == 0 && counter.is_none() {
        0.0
    } else {
        metrics.text_height(4.0 + 16.0 * lines.max(1) as f32)
    }
}

/// Body height of a field: 56 dp in the MD3 default; the label-inside
/// layout also fits a 16 dp label line over the 24 dp input line.
/// Line height of an inline input (the chip height).
pub(crate) const INLINE_LINE_HEIGHT: f32 = 32.0;

// Shared with iron-components.
#[doc(hidden)]
pub fn field_body_height(
    metrics: iron_engine_core::core::metrics::UiMetrics,
    label_inside: bool,
) -> f32 {
    let line = if label_inside { 40.0 } else { 24.0 };
    let padding = if label_inside { 8.0 } else { 16.0 };
    metrics.row_height(metrics.components().control.field_height, line, padding)
}
