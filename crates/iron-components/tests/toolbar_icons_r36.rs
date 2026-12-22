//! `ToolbarItem::icon` accepts an SVG path or a Material Symbol
//! name. Before the fix a name such as `"undo"` was handed to the icon atlas
//! as path data and the button came out empty; the overflow button did the
//! same with `"more_vert"`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::widgets::{
    resolve_toolbar_icon, Md3Toolbar, ToolbarIcon, ToolbarItem, ToolbarSlot,
};
use iron_engine_core::core::accessibility::AccessibilityTreeBuild;
use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibilityTree};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{TextDrawCommand, Widget};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::layout::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_icons::Md3IconPaths;

fn layout(bar: &mut Md3Toolbar, width: f32) -> LayoutRect {
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(width, 200.0);
    let node = bar.layout(&mut engine, &ctx);
    engine.compute_layout(node, width, 200.0).expect("layout");
    engine
        .get_layout_rect(node, iron_engine_core::layout::Point { x: 0.0, y: 0.0 })
        .expect("rect")
}

fn paint(bar: &Md3Toolbar, rect: LayoutRect) -> (Vec<GpuPrimitiveInstance>, Vec<TextDrawCommand>) {
    let theme = ThemeManager::default();
    let mut shapes = Vec::new();
    let mut text = Vec::new();
    bar.render(rect, rect, &theme, &mut shapes);
    bar.render_text(rect, rect, &theme, &mut text);
    (shapes, text)
}

/// A name that is a drawable icon: a symbol (with a font) or, without any
/// symbol font, the visible marker. Never the bare name as path data.
fn drawable(cmd: &TextDrawCommand) -> bool {
    cmd.material_symbol.is_some()
        || cmd.vector_data().is_some_and(|p| p.starts_with('M'))
        || cmd.text.as_str() == "?"
}

#[test]
fn names_resolve_to_symbols_and_paths_stay_paths() {
    match resolve_toolbar_icon("undo") {
        ToolbarIcon::Symbol(..) => {}
        ToolbarIcon::Missing => assert!(
            !md3_icons::MaterialSymbolStyle::Outlined.is_available(),
            "a known name is Missing only without a symbol font"
        ),
        ToolbarIcon::Path(p) => panic!("name taken as path data: {p}"),
    }
    assert_eq!(
        resolve_toolbar_icon(Md3IconPaths::SHARE),
        ToolbarIcon::Path(Md3IconPaths::SHARE)
    );
    assert_eq!(
        resolve_toolbar_icon("no_such_icon_xyz"),
        ToolbarIcon::Missing
    );
    assert!(ToolbarItem::icon("undo", "Desfazer")
        .resolved_icon()
        .is_some());
    assert_eq!(ToolbarItem::button("Save").resolved_icon(), None);
}

#[test]
fn every_icon_item_paints_something_visible() {
    let mut bar = Md3Toolbar::new("Editor").with_items(
        ToolbarSlot::Start,
        vec![
            ToolbarItem::icon("undo", "Desfazer"),
            ToolbarItem::toggle("format_bold", "Negrito", true),
            ToolbarItem::icon(Md3IconPaths::SHARE, "Compartilhar"),
            ToolbarItem::icon("no_such_icon_xyz", "Quebrado"),
        ],
    );
    let rect = layout(&mut bar, 600.0);
    let (shapes, text) = paint(&bar, rect);
    // No command carries a bare name as path data.
    for cmd in &text {
        if let Some(path) = cmd.vector_data() {
            assert!(
                path.starts_with('M'),
                "bare name handed to the atlas as a path: {path:?}"
            );
        }
    }
    // The path item is drawn from the atlas.
    assert!(text
        .iter()
        .any(|c| c.vector_data() == Some(Md3IconPaths::SHARE)));
    // The symbol items and the broken one each produce a drawable command:
    // 3 items + the broken marker "?".
    let drawable_count = text.iter().filter(|c| drawable(c)).count();
    assert!(
        drawable_count >= 4,
        "expected an icon or marker per item, got {drawable_count}: {text:?}"
    );
    // The broken icon shows a "?" marker and an outlined square (stroke > 0).
    assert!(text.iter().any(|c| c.text.as_str() == "?"));
    let error = ThemeManager::default().scheme().error.to_linear_f32_rgba();
    assert!(
        shapes
            .iter()
            .any(|p| p.border_width() > 0.0 && p.border_color == error),
        "missing-icon marker square not painted"
    );
}

#[test]
fn overflow_button_draws_the_more_vert_path() {
    let mut bar = Md3Toolbar::new("Editor").with_items(
        ToolbarSlot::Start,
        (0..12)
            .map(|i| ToolbarItem::icon("undo", format!("Action {i}")))
            .collect(),
    );
    let rect = layout(&mut bar, 300.0);
    let (_, text) = paint(&bar, rect);
    assert!(text
        .iter()
        .any(|c| c.vector_data() == Some(Md3IconPaths::MORE_VERT)));
    assert!(!text.iter().any(|c| c.vector_data() == Some("more_vert")));
}

#[test]
fn items_are_buttons_with_name_and_state_in_the_tree() {
    let mut bar = Md3Toolbar::new("Editor")
        .with_items(
            ToolbarSlot::Start,
            vec![
                ToolbarItem::icon("undo", "Desfazer"),
                ToolbarItem::icon("redo", "Refazer").with_disabled(true),
            ],
        )
        .with_group(
            ToolbarSlot::Start,
            "Estilo",
            vec![ToolbarItem::toggle("format_bold", "Negrito", true)],
        );
    let rect = layout(&mut bar, 600.0);
    let mut boxes = LayoutBoxes::default();
    boxes.insert(bar.id(), rect);
    let tree = AccessibilityTree::build_from_tree(&bar, &boxes);
    let buttons: Vec<_> = tree
        .nodes
        .values()
        .filter(|n| n.role == AccessibilityRole::Button)
        .collect();
    assert_eq!(buttons.len(), 3, "{buttons:?}");
    let by_label = |label: &str| {
        buttons
            .iter()
            .find(|n| n.label.as_deref() == Some(label))
            .copied()
            .unwrap_or_else(|| panic!("no button {label}"))
    };
    assert!(by_label("Desfazer").bounds.width > 0.0);
    assert!(by_label("Refazer").is_disabled);
    let bold = by_label("Negrito");
    assert!(bold.toggled.is_some());
    assert_eq!(bold.description.as_deref(), Some("Estilo"));
}
