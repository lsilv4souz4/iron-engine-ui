//! StateObserver::for_text sharing one status text.
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use std::collections::HashMap;

fn frame(root: &mut Box<dyn Widget>) {
    let (mut i, mut t, mut oi, mut ot, mut h, mut b) = (
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        HashMap::new(),
    );
    let mut engine = LayoutEngine::new();
    let mut output = RenderOutput::new(&mut i, &mut t, &mut oi, &mut ot, &mut h, &mut b);
    render_widget_tree(
        root,
        &mut engine,
        &CssContext::new(600.0, 400.0),
        &ThemeManager::default(),
        600.0,
        400.0,
        &mut output,
    );
    root.update_layout_boxes(&b);
}

#[test]
fn observers_sharing_one_text_settle_and_do_not_erase_other_writers() {
    let status = Md3Text::new("inicial");
    let label = status.signal();
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::col()
            .with_child(StateObserver::for_text(
                Md3Switch::new(true),
                &status,
                |s| format!("A: {}", s.is_selected),
            ))
            .with_child(StateObserver::for_text(
                Md3Switch::new(false),
                &status,
                |s| format!("B: {}", s.is_selected),
            ))
            .with_child(status),
    );
    frame(&mut root);
    let _ = root.tick(1.0);
    // After the first projection nothing changes, so the tree settles.
    for _ in 0..3 {
        frame(&mut root);
        assert!(!root.tick(1.0), "observers kept rewriting the shared text");
    }
    // Another writer (a button callback, say) is not erased by the observers.
    label.set("click on the card".to_owned());
    frame(&mut root);
    frame(&mut root);
    assert_eq!(label.get(), "click on the card");
}
