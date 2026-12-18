//! Shared by the text-input tests of every component crate (included with
//! `#[path]`, next to `interaction_contract.rs`): what every text widget
//! keeps about the traits it reports to the host.

#![allow(dead_code)]

use iron_engine_core::core::text_input::{
    AutofillHint, Capitalization, EnterAction, KeyboardKind, TextInputTraits,
};
use iron_engine_core::core::widget::Widget;
use iron_engine_core::js::events::DomEventKind;

use super::interaction_contract::Bench;

/// Builds a text widget.
pub type MakeText = Box<dyn Fn() -> Box<dyn Widget>>;

/// One row of the table: a text widget as an app builds it, the same widget
/// with every override set ([`overridden!`]) and the traits it derives.
pub struct TextCase {
    pub name: &'static str,
    pub make: MakeText,
    pub make_overridden: MakeText,
    pub derived: TextInputTraits,
}

/// `$widget` with every text-input builder set to a value no widget derives.
#[macro_export]
macro_rules! overridden {
    ($widget:expr) => {
        $widget
            .with_keyboard(::iron_engine_core::core::text_input::KeyboardKind::Phone)
            .with_autofill(::iron_engine_core::core::text_input::AutofillHint::Phone)
            .with_enter_action(::iron_engine_core::core::text_input::EnterAction::Next)
            .with_capitalization(::iron_engine_core::core::text_input::Capitalization::Words)
            .with_autocorrect(true)
    };
}

/// A row of the table from one expression that builds the widget.
#[macro_export]
macro_rules! text_case {
    ($name:literal, $derived:expr, $widget:expr) => {
        $crate::support::text_input_contract::TextCase {
            name: $name,
            make: Box::new(|| Box::new($widget)),
            make_overridden: Box::new(|| Box::new($crate::overridden!($widget))),
            derived: $derived,
        }
    };
}

/// What [`overridden!`] makes of `derived`: the five fields an app may set
/// are replaced; several lines and secrecy stay the widget's own.
pub fn overridden_from(derived: TextInputTraits) -> TextInputTraits {
    TextInputTraits {
        keyboard: KeyboardKind::Phone,
        autofill: Some(AutofillHint::Phone),
        enter: EnterAction::Next,
        capitalization: Capitalization::Words,
        autocorrect: true,
        multiline: derived.multiline,
        secret: derived.secret,
    }
}

/// The traits the host would read: the root's, or those of the part of it
/// that takes the text (the inline input of a chips field).
pub fn traits_of(widget: &dyn Widget) -> Option<TextInputTraits> {
    widget.text_input_traits().or_else(|| {
        widget
            .children()
            .iter()
            .find_map(|child| traits_of(child.as_ref()))
    })
}

/// The ids of the focusable widgets under `widget`, itself included.
fn focusable_ids(widget: &dyn Widget, out: &mut Vec<iron_engine_core::core::widget::WidgetId>) {
    if widget.is_focusable() {
        out.push(widget.id());
    }
    for child in widget.children() {
        focusable_ids(child.as_ref(), out);
    }
}

/// A wrapper whose text part is a node of its own reports the traits of
/// that part once it has the focus, and nothing before.
pub fn forwards_the_traits_inside(name: &str, widget: Box<dyn Widget>, expected: TextInputTraits) {
    let mut bench = Bench::new(widget);
    assert_eq!(traits_of(bench.root.as_ref()), None, "{name}: unfocused");
    let mut ids = Vec::new();
    focusable_ids(bench.root.as_ref(), &mut ids);
    assert!(!ids.is_empty(), "{name}: something inside takes the focus");
    let focus = iron_engine_core::js::events::DomEvent::new(DomEventKind::Focus);
    for id in ids {
        bench.root.dispatch_event_to_target(id, &focus, bench.rect);
    }
    assert_eq!(
        traits_of(bench.root.as_ref()),
        Some(expected),
        "{name}: focused"
    );
}

/// Unfocused a text widget reports nothing; focused it reports `expected`;
/// blurred it reports nothing again.
pub fn reports_while_editing(
    name: &str,
    make: &dyn Fn() -> Box<dyn Widget>,
    expected: TextInputTraits,
) {
    let mut bench = Bench::new(make());
    assert_eq!(traits_of(bench.root.as_ref()), None, "{name}: unfocused");
    bench.kind(DomEventKind::Focus);
    assert_eq!(
        traits_of(bench.root.as_ref()),
        Some(expected),
        "{name}: focused"
    );
    bench.kind(DomEventKind::Blur);
    assert_eq!(traits_of(bench.root.as_ref()), None, "{name}: blurred");
}

/// The contract of one row: the derived traits while editing, and every
/// override on top of them.
pub fn keeps_the_text_input_contract(case: &TextCase) {
    reports_while_editing(case.name, &*case.make, case.derived);
    let name = format!("{} with overrides", case.name);
    reports_while_editing(&name, &*case.make_overridden, overridden_from(case.derived));
    // A secret never becomes correctable, whatever the app asked.
    if case.derived.is_secret() {
        assert!(
            !overridden_from(case.derived).allows_autocorrect(),
            "{name}: a secret is never corrected"
        );
    }
}

/// A widget that takes no text (disabled, read-only) reports nothing, also
/// with the focus on it.
pub fn reports_nothing(name: &str, widget: Box<dyn Widget>) {
    let mut bench = Bench::new(widget);
    bench.kind(DomEventKind::Focus);
    assert_eq!(traits_of(bench.root.as_ref()), None, "{name}");
    assert!(
        bench.root.ime_caret_area(bench.rect).is_none(),
        "{name}: no caret either"
    );
}
