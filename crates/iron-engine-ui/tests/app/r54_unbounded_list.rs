//! The data guide (`examples/guide_data.rs`) drew nothing: a virtual
//! list with no height of its own, in a column inside a scroll view, never
//! let the layout converge (16 passes, `PassLimit`), so every frame was
//! rejected and the window stayed black. Found by measuring the example
//! against another engine.
#![cfg(feature = "components-data")]

use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

struct Rows;

impl VirtualItemProvider for Rows {
    fn len(&self) -> usize {
        10_000
    }
    fn key(&self, index: usize) -> u64 {
        index as u64
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        Box::new(Md3Text::new(format!("Line {}", index + 1)))
    }
    fn accessibility_summary(&self, index: usize) -> String {
        format!("Line {}", index + 1)
    }
}

#[test]
fn a_virtual_list_with_no_height_in_a_scroll_view_is_laid_out() {
    let list = Md3VirtualList::new(Rows, ItemHeight::Fixed(48.0));
    let list_id = list.id();
    let roots = vec![
        TreeNode::new("Project")
            .with_child(TreeNode::new("src").with_child(TreeNode::new("lib.rs")))
            .with_child(TreeNode::new("Cargo.toml")),
        TreeNode::new("Documents").with_child(TreeNode::new("guia.md")),
    ];
    let tree = Md3TreeView::new(VecTreeProvider::new(roots)).with_guide_lines(true);
    let page = FlexContainer::col()
        .with_child(Md3Text::new("Virtual list (10 thousand items)"))
        .with_child(list)
        .with_child(Md3Text::new("Tree"))
        .with_child(tree);
    let mut app = WinitApp::new("R54", 800, 900).with_root(Md3ScrollView::new(page));
    let mut now = Instant::now();
    for frame in 0..5 {
        now += std::time::Duration::from_millis(16);
        app.drain_pending_tasks();
        app.step_frame_with_now(now);
        assert!(
            app.build_main_scene(800, 900),
            "frame {frame}: layout rejected"
        );
    }
    // With no height of its own, the list takes the window's (the user's
    // choice) and scrolls inside it. `Md3VirtualList` wraps the list
    // in a box of height 100%, which in this auto-height column also gets a
    // share of the column's free space (the layout resolves such
    // percentages when it places the items); the list inside is the
    // window's height.
    let rect = app.widget_rect(list_id).unwrap_or_default();
    assert!(
        (900.0..1100.0).contains(&rect.height),
        "about a window tall: {rect:?}"
    );
}

fn frames(app: &mut WinitApp) {
    let mut now = Instant::now();
    for frame in 0..3 {
        now += std::time::Duration::from_millis(16);
        app.drain_pending_tasks();
        app.step_frame_with_now(now);
        assert!(
            app.build_main_scene(800, 900),
            "frame {frame}: layout rejected"
        );
    }
}

#[test]
fn a_virtual_list_in_a_parent_with_a_height_keeps_that_height() {
    let list = Md3VirtualList::new(Rows, ItemHeight::Fixed(48.0));
    let list_id = list.id();
    let mut panel = FlexContainer::col().with_child(list);
    panel.style.height = iron_engine_ui::css::values::CssValue::Px(300.0);
    let page = FlexContainer::col()
        .with_child(Md3Text::new("Above"))
        .with_child(panel);
    let mut app = WinitApp::new("R54", 800, 900).with_root(Md3ScrollView::new(page));
    frames(&mut app);
    let rect = app.widget_rect(list_id).unwrap_or_default();
    assert_eq!(rect.height, 300.0, "{rect:?}");
}

#[test]
fn a_virtual_list_in_a_collapsed_parent_settles_at_zero() {
    let list = Md3VirtualList::new(Rows, ItemHeight::Fixed(48.0));
    let list_id = list.id();
    let mut panel = FlexContainer::col().with_child(list);
    panel.style.height = iron_engine_ui::css::values::CssValue::Px(0.0);
    let page = FlexContainer::col()
        .with_child(panel)
        .with_child(Md3Text::new("Below"));
    let mut app = WinitApp::new("R54", 800, 900).with_root(Md3ScrollView::new(page));
    frames(&mut app);
    let rect = app.widget_rect(list_id).unwrap_or_default();
    assert_eq!(rect.height, 0.0, "{rect:?}");
}
