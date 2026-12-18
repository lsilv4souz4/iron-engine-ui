//! Error and required on the text area: the contract every field keeps,
//! through the text field that paints its shape.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use iron_components_document::text_area::Md3TextArea;
use iron_engine_core::js::events::DomEventKind;

mod support {
    #[path = "../../../iron-controls/tests/support/status_contract.rs"]
    pub mod status_contract;
}
use support::status_contract::{keeps_the_status_contract, Stage};

#[test]
fn the_text_area_keeps_the_status_contract() {
    keeps_the_status_contract(&status_subject!(
        "text area", Md3TextArea, Md3TextArea::new("Notes"),
        color true, message true, marker true
    ));
}

fn area(stage: &Stage) -> &Md3TextArea {
    stage.root.as_any().downcast_ref::<Md3TextArea>().unwrap()
}

/// A required area left empty gets the localized message when the focus
/// leaves; typing clears it, and never the error the app set.
#[test]
fn the_text_area_checks_required_and_keeps_the_app_error() {
    let mut stage = Stage::new(Box::new(Md3TextArea::new("Notes").with_required(true)));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::Blur);
    assert_eq!(area(&stage).error(), Some("Fill in this field"));
    assert!(stage.frame().shows("Fill in this field"));
    stage
        .root
        .as_any_mut()
        .downcast_mut::<Md3TextArea>()
        .unwrap()
        .set_error(Some("Too short".to_owned()));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::TextInput("Some text".to_owned()));
    stage.kind(DomEventKind::Blur);
    assert_eq!(area(&stage).error(), Some("Too short"));
    stage
        .root
        .as_any_mut()
        .downcast_mut::<Md3TextArea>()
        .unwrap()
        .set_error(None);
    assert_eq!(area(&stage).error(), None);
    assert!(!area(&stage).is_invalid());
}

/// The required error of the area goes away when the area becomes optional,
/// by the setter or by the bound signal.
#[test]
fn an_optional_text_area_drops_the_required_error() {
    use iron_engine_core::core::graph::{Owner, Signal};
    let mut stage = Stage::new(Box::new(Md3TextArea::new("Notes").with_required(true)));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::Blur);
    assert_eq!(area(&stage).error(), Some("Fill in this field"));
    stage
        .root
        .as_any_mut()
        .downcast_mut::<Md3TextArea>()
        .unwrap()
        .set_required(false);
    let painted = stage.frame();
    assert_eq!(area(&stage).error(), None);
    assert!(!area(&stage).is_invalid());
    assert!(!painted.shows("Fill in this field"));

    let owner = Owner::new();
    let required = Signal::new_in(&owner, true);
    let mut stage = Stage::new(Box::new(Md3TextArea::new("Notes").with_required(required)));
    stage.kind(DomEventKind::Focus);
    stage.kind(DomEventKind::Blur);
    assert_eq!(area(&stage).error(), Some("Fill in this field"));
    required.set(false);
    let painted = stage.frame();
    assert_eq!(area(&stage).error(), None);
    assert!(!area(&stage).is_invalid());
    assert!(!painted.shows("Fill in this field"));
}
