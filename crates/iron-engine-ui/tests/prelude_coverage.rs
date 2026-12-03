//! Facade guard: every `Md3*` component exported by
//! `iron_components::widgets` appears in the `prelude` (or in an explicit list
//! of exceptions) and in the per-platform catalog. A new component forgotten in the
//! facade makes this test fail. These are text checks of the source (comments
//! do not count); `facade_exports.rs` is the real one: it uses every catalog
//! name through the facade, feature by feature.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

const WIDGETS: &str = include_str!("../../iron-components/src/widgets/mod.rs");
const PRELUDE: &str = include_str!("../src/prelude.rs");

/// Deliberately exported outside the prelude (`widgets::…` path).
const OUTSIDE_PRELUDE: &[&str] = &[];
/// Deprecated, outside the catalog.
const OUTSIDE_CATALOG: &[&str] = &[];

/// `Md3*` names written in the code of `source`; comments (`//`, `///`, `//!`)
/// are not exports and do not count.
fn md3_names(source: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for line in source.lines() {
        let code = line.split("//").next().unwrap_or("");
        for word in code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
            if word.starts_with("Md3") && word.len() > 3 && !names.iter().any(|n| n == word) {
                names.push(word.to_owned());
            }
        }
    }
    names
}

#[test]
fn name_in_comment_does_not_count_as_exported() {
    let source = "// Md3Fantasma: only a comment\npub use x::Md3Real; // Md3Outro\n/// Md3Doc\n";
    assert_eq!(md3_names(source), vec!["Md3Real".to_owned()]);
}

#[test]
fn every_widget_md3_name_is_in_the_prelude() {
    let in_prelude = md3_names(PRELUDE);
    let missing: Vec<String> = md3_names(WIDGETS)
        .into_iter()
        .filter(|n| !in_prelude.contains(n) && !OUTSIDE_PRELUDE.contains(&n.as_str()))
        .collect();
    assert!(missing.is_empty(), "outside the prelude: {missing:?}");
}

#[test]
fn every_widget_md3_name_is_in_the_catalog() {
    let missing: Vec<String> = md3_names(WIDGETS)
        .into_iter()
        .filter(|n| {
            iron_engine_ui::catalog::find(n).is_none() && !OUTSIDE_CATALOG.contains(&n.as_str())
        })
        .collect();
    assert!(missing.is_empty(), "outside the catalog: {missing:?}");
}

#[test]
fn recent_pickers_through_the_prelude() {
    use iron_engine_ui::prelude::*;
    let date = CalendarDate::new(2026, 11, 1);
    assert_eq!(date, CalendarDate::new(2026, 11, 1));
    let _ = (
        PickerStyle::default(),
        ColorPickerKind::default(),
        FabMenuLayout::default(),
    );
    assert!(parse_hex_color("#6750A4").is_some());
}

/// An app built only on the facade reaches the whole docking model: the
/// zone of a drop (`DockZone`) and its error in the prelude, every other
/// model type under `iron_engine_ui::docking_model`, with no `iron-engine-core`
/// dependency of its own.
#[cfg(feature = "docking")]
#[test]
fn docking_model_is_reachable_through_the_facade() {
    use iron_engine_ui::docking_model::{DockHistory, DockRect, WorkspaceSnapshot};
    use iron_engine_ui::prelude::{DockCommand, DockZone, InvariantError, PanelId};
    let mut model = iron_engine_ui::prelude::WorkspaceModel::new();
    let docked = model.apply(DockCommand::DockPanel {
        source_panel: PanelId::new("a"),
        target_group: None,
        zone: DockZone::CenterTab,
    });
    let _: Result<_, InvariantError> = docked;
    let _ = (
        std::mem::size_of::<DockRect>(),
        std::mem::size_of::<WorkspaceSnapshot>(),
        std::mem::size_of::<DockHistory>(),
    );
}

/// The reactive state API reaches apps through the facade alone.
#[test]
fn reactive_state_api_is_in_the_facade() {
    use iron_engine_ui::prelude::*;
    iron_engine_ui::store! {
        #[derive(Clone, Debug, PartialEq)]
        struct Form => FormStore { name: String }
    }
    let owner = Owner::new();
    owner.provide(7_u32);
    let form = owner.run(|| FormStore::new(Form { name: "a".into() }));
    let selected = Signal::new(1_u8);
    let selector = Selector::new(move || selected.get());
    let seen = owner.run(use_context::<u32>);
    let _w = owner.run(|| watch(move || form.name.get(), |_, _| {}));
    let state: AsyncState<u8, ()> = AsyncState::Data(1);
    assert_eq!(seen, Some(7));
    assert!(selector.is_selected(&1));
    assert_eq!(state.data(), Some(&1));
    assert_eq!(form.name.read(String::len), Ok(1));
    let _ = SignalError::Busy;
    let _: Option<Resource<u8, ()>> = None;
    owner.run(|| on_cleanup(|| {}));
}
