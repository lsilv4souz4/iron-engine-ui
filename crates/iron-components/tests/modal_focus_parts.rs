//! Tab inside a modal dialog reaches the parts that take the focus without
//! being widgets: the bezier editor's handles and preset chips, and the
//! toast host's toasts (`Widget::visit_focus_parts`).

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::widgets::{
    InitialFocus, Md3BezierEditor, Md3Modal, Md3ToastHost, ModalController, Notification,
    NotificationController, NotificationDuration,
};
use iron_controls::actions::{ButtonVariant, Md3Button};
use iron_controls::text::Md3Text;
use iron_engine_core::core::interaction::WidgetHitBox;
use iron_engine_core::core::interaction::{take_deferred_focus_request, InteractionManager};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    find_widget, render_widget_tree, FlexContainer, RenderOutput, Widget, WidgetId,
};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use md3_design::motion::CubicBezier;
use std::collections::HashMap;

/// The hit boxes and layout boxes of one frame.
struct Drawn {
    hits: Vec<WidgetHitBox>,
    boxes: HashMap<WidgetId, LayoutRect>,
}

/// One frame in a window tall enough for the whole dialog (the dialog does
/// not scroll; Tab skips what its clip hides), then the focus reconciled.
fn frame(root: &mut Box<dyn Widget>, manager: &mut InteractionManager) -> Drawn {
    let (width, height) = (1000.0, 1400.0);
    for _ in 0..120 {
        root.tick(0.016);
    }
    let mut drawn = Drawn {
        hits: Vec::new(),
        boxes: HashMap::new(),
    };
    let (mut main, mut text, mut overlay, mut overlay_text) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    render_widget_tree(
        root,
        &mut LayoutEngine::new(),
        &CssContext::new(width, height),
        &ThemeManager::default(),
        width,
        height,
        &mut RenderOutput::new(
            &mut main,
            &mut text,
            &mut overlay,
            &mut overlay_text,
            &mut drawn.hits,
            &mut drawn.boxes,
        ),
    );
    manager.reconcile_keyboard_focus(root, &drawn.hits, &drawn.boxes);
    drawn
}

fn tab(shift: bool) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: 9,
        shift,
        ctrl: false,
        alt: false,
    })
}

/// Every id Tab visits, from the initial focus, until it comes back.
fn tab_cycle(
    root: &mut Box<dyn Widget>,
    manager: &mut InteractionManager,
    shift: bool,
) -> Vec<WidgetId> {
    let mut seen = Vec::new();
    for _ in 0..32 {
        let f = frame(root, manager);
        let Some(focused) = manager.focused_widget else {
            break;
        };
        if seen.contains(&focused) {
            break;
        }
        seen.push(focused);
        manager.dispatch_keyboard_event(&tab(shift), root, &f.hits, &f.boxes);
    }
    seen
}

#[test]
fn tab_in_a_modal_reaches_the_bezier_handles_presets_and_the_toasts() {
    let _ = take_deferred_focus_request();
    let cancel = Md3Button::new("Cancel", ButtonVariant::Text);
    let cancel_id = cancel.id();
    let editor = Md3BezierEditor::new("Curve").with_presets(vec![(
        "Ease".to_string(),
        CubicBezier::new(0.25, 0.1, 0.25, 1.0),
    )]);
    let handles = editor.handle_ids();
    let presets = editor.preset_ids().to_vec();
    assert_eq!(presets.len(), 1);
    assert!(!editor.is_focusable(), "only its parts focus");
    let toasts = NotificationController::new();
    toasts.show(Notification::info("Saved").with_duration(NotificationDuration::Indefinite));
    let host = Md3ToastHost::new(toasts, Md3Text::new("Body"));
    let host_id = host.id();
    let page_button = Md3Button::new("Page", ButtonVariant::Text);
    let page_id = page_button.id();
    let controller = ModalController::new();
    let mut root: Box<dyn Widget> = Box::new(
        Md3Modal::new(
            page_button,
            FlexContainer::col()
                .with_child(cancel)
                .with_child(editor)
                .with_child(host),
            controller.clone(),
        )
        .with_initial_focus(InitialFocus::FirstAction)
        .with_animated_reveal(false),
    );
    let mut manager = InteractionManager::new();
    frame(&mut root, &mut manager);
    controller.open();
    frame(&mut root, &mut manager);
    assert!(
        manager.focused_widget.is_some(),
        "the dialog takes the focus"
    );

    let toast_ids: Vec<WidgetId> = find_widget(root.as_ref(), host_id)
        .and_then(|w| w.as_any().downcast_ref::<Md3ToastHost>())
        .expect("the host is mounted in the dialog")
        .toast_ids()
        .into_iter()
        .map(|(_, toast, _, _)| toast)
        .collect();
    assert_eq!(toast_ids.len(), 1, "one toast on screen");

    let forward = tab_cycle(&mut root, &mut manager, false);
    let mut expected = vec![cancel_id, handles[0], handles[1], presets[0]];
    expected.extend(&toast_ids);
    for id in &expected {
        assert!(forward.contains(id), "Tab reaches {id:?}: {forward:?}");
    }
    assert!(!forward.contains(&page_id), "Tab stays in the dialog");
    // Shift+Tab walks the same members back.
    let backward = tab_cycle(&mut root, &mut manager, true);
    for id in &expected {
        assert!(
            backward.contains(id),
            "Shift+Tab reaches {id:?}: {backward:?}"
        );
    }
    assert!(
        !backward.contains(&page_id),
        "Shift+Tab stays in the dialog"
    );
}
