//! # Text Fields and Inputs with HTML5 Validation
//!
//! Md3TextField (Outlined and Filled variants), Md3InputGroup and Md3Select,
//! with measurement and allocation in the layout engine.

mod input_group;
mod select;
mod sensitivity;
mod text_field;

pub use crate::widget_kit::index_selection::SelectIndexError;
pub use input_group::Md3InputGroup;
pub use select::{Md3Select, SelectDensity, SelectItem, SelectOption};
pub use sensitivity::zeroize_string;
pub use text_field::{KeyFilter, Md3TextField, TextFieldVariant, TrailingAction};

use iron_engine_core::core::widget::WidgetId;

/// Caret, selection anchor and IME composition of the focused field, by id
/// (one slot: only one field has focus).
#[derive(Debug, Clone, Default)]
pub struct FocusedEdit {
    /// Caret position in characters.
    pub caret: usize,
    /// Selection anchor, when there is a selection.
    pub anchor: Option<usize>,
    /// IME composition in progress.
    pub preedit: Option<String>,
}

iron_thread_store::thread_store! {
    static FOCUSED_CARET: std::cell::RefCell<Option<(WidgetId, FocusedEdit)>> =
        const { std::cell::RefCell::new(None) };
}

/// Records the caret, anchor and IME composition of the field `id` that has focus.
pub fn remember_caret(id: WidgetId, caret: usize, anchor: Option<usize>, preedit: Option<&str>) {
    let edit = FocusedEdit {
        caret,
        anchor,
        preedit: preedit.map(str::to_owned),
    };
    FOCUSED_CARET.with(|slot| *slot.borrow_mut() = Some((id, edit)));
}

/// What [`remember_caret`] recorded for `id`, `None` when another field is the one recorded.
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

pub use crate::widget_kit::field_status::support_row_height;

/// Body height of a field: 56 dp in the MD3 default; the label-inside
pub(crate) const INLINE_LINE_HEIGHT: f32 = 32.0;

/// Body height of a field: 56 dp in the MD3 default; the label-inside
/// layout also fits a 16 dp label line over the 24 dp input line.
pub fn field_body_height(
    metrics: iron_engine_core::core::metrics::UiMetrics,
    label_inside: bool,
) -> f32 {
    let line = if label_inside { 40.0 } else { 24.0 };
    let padding = if label_inside {
        8.0
    } else {
        metrics.components().field.vertical_padding
    };
    metrics.row_height(metrics.components().control.field_height, line, padding)
}
