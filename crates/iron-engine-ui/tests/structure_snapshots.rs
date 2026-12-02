//! STRUCTURE snapshots (not pixels) of the accessibility tree.
//!
//! Each snapshot is a text with one node per line, indented by hierarchy,
//! containing role, label, value and states. Widget ids and rectangles do NOT
//! go into the text: ids become the traversal order (index `#n`) and no
//! float is printed, so the snapshot does not change between runs.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod support;

use support::*;

#[cfg(feature = "components-data")]
use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::accessibility::{AccessibilityTree, AccessibleSort, AccessibleToggled};
#[cfg(feature = "components-data")]
use iron_engine_ui::locale::Locale;
use iron_engine_ui::prelude::*;
#[cfg(feature = "components-data")]
use iron_engine_ui::widgets::{
    CellValue, Column, Md3DataGrid, SortDirection, SortKey, VecRowProvider,
};
use std::fmt::Write as _;

/// Structural text of the tree: one line per node, indented, in traversal order.
fn tree_text(tree: &AccessibilityTree) -> String {
    let mut roots: Vec<WidgetId> = tree
        .nodes
        .keys()
        .copied()
        .filter(|id| !tree.children.values().any(|kids| kids.contains(id)))
        .collect();
    roots.sort_by_key(|id| id.0);
    let mut out = String::new();
    let mut index = 0usize;
    for root in roots {
        write_node(tree, root, 0, &mut index, &mut out);
    }
    out
}

fn write_node(
    tree: &AccessibilityTree,
    id: WidgetId,
    depth: usize,
    index: &mut usize,
    out: &mut String,
) {
    let Some(node) = tree.nodes.get(&id) else {
        return;
    };
    let n = *index;
    *index += 1;
    let indent = "  ".repeat(depth);
    let _ = write!(out, "{indent}#{n} {:?}", node.role);
    if let Some(label) = &node.label {
        let _ = write!(out, " label={label:?}");
    }
    if let Some(value) = &node.value {
        let _ = write!(out, " value={value:?}");
    }
    if node.is_disabled {
        out.push_str(" disabled");
    }
    if node.is_focusable {
        out.push_str(" focusable");
    }
    if node.is_focused {
        out.push_str(" focused");
    }
    if let Some(toggled) = node.toggled {
        let state = match toggled {
            AccessibleToggled::False => "false",
            AccessibleToggled::True => "true",
            AccessibleToggled::Mixed => "mixed",
        };
        let _ = write!(out, " checked={state}");
    }
    if let Some(expanded) = node.expanded {
        let _ = write!(out, " expanded={expanded}");
    }
    if let Some(popup) = node.has_popup {
        let _ = write!(out, " has_popup={popup:?}");
    }
    if let Some(description) = &node.description {
        let _ = write!(out, " description={description:?}");
    }
    if let Some(sort) = node.sort {
        let s = match sort {
            AccessibleSort::Ascending => "ascending",
            AccessibleSort::Descending => "descending",
            _ => "other",
        };
        let _ = write!(out, " sort={s}");
    }
    if let Some(row) = node.row_index {
        let _ = write!(out, " row={row}");
    }
    if let Some(col) = node.column_index {
        let _ = write!(out, " col={col}");
    }
    out.push('\n');
    if let Some(kids) = tree.children.get(&id) {
        for child in kids {
            write_node(tree, *child, depth + 1, index, out);
        }
    }
}

/// Small form: labeled field, checked box, disabled button and
/// menu button. Each widget is its own tree (no form container).
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn form_structure_snapshot() -> Result<(), String> {
    let mut field = Md3TextField::new("Nome").with_value("Ana".to_string());
    let rect = std_layout(&mut field, 320.0)?;
    let q_field = A11yQuery::of_widget(&field, rect);
    q_field.assert_tree_valid()?;

    let mut check = Md3Checkbox::new(CheckState::Checked).with_label("Aceito os termos");
    let rect = std_layout(&mut check, 320.0)?;
    let q_check = A11yQuery::of_widget(&check, rect);
    q_check.assert_tree_valid()?;

    let mut disabled = Md3Button::new("Salvar", ButtonVariant::Filled).with_disabled(true);
    let rect = std_layout(&mut disabled, 320.0)?;
    let q_button = A11yQuery::of_widget(&disabled, rect);
    q_button.assert_tree_valid()?;

    let mut menu = Md3MenuButton::new("Ações", vec![Md3MenuItem::new("a", "Abrir")]);
    let rect = std_layout(&mut menu, 320.0)?;
    let q_menu = A11yQuery::of_widget(&menu, rect);
    q_menu.assert_tree_valid()?;

    let text = [
        ("campo", &q_field.tree),
        ("caixa", &q_check.tree),
        ("botao", &q_button.tree),
        ("menu", &q_menu.tree),
    ]
    .iter()
    .map(|(title, tree)| format!("== {title}\n{}", tree_text(tree)))
    .collect::<String>();
    insta::assert_snapshot!("form_structure", text);
    Ok(())
}

#[cfg(feature = "components-data")]
/// Grid with a sorted header and the first three rows, with a locale.
fn grid_text(locale: Locale, theme: &ThemeManager) -> Result<String, String> {
    let columns = vec![
        Column::new("id", "Código").with_sortable(true),
        Column::new("nome", "Nome").with_sortable(true),
        Column::new("valor", "Valor").with_sortable(true),
    ];
    let rows = vec![
        vec![
            CellValue::Integer(1),
            CellValue::Text("Ana".into()),
            CellValue::Number(10.0),
        ],
        vec![
            CellValue::Integer(2),
            CellValue::Text("Bruno".into()),
            CellValue::Number(20.0),
        ],
        vec![
            CellValue::Integer(3),
            CellValue::Text("Carla".into()),
            CellValue::Number(30.0),
        ],
    ];
    let provider = VecRowProvider::new(["id", "nome", "valor"], rows);
    let grid = Md3DataGrid::new(columns, provider)
        .with_label("Clientes")
        .with_height(200.0)
        .with_locale(locale)
        .with_sort(vec![SortKey {
            column: "nome".into(),
            direction: SortDirection::Ascending,
        }]);
    let mut root: Box<dyn Widget> = Box::new(grid);
    let frame = Frame::draw_with(&mut root, 640.0, 300.0, theme);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    q.assert_tree_valid()?;
    let headers = q.by_role(AccessibilityRole::ColumnHeader);
    if headers.is_empty() {
        return Err("grid without headers in the tree".into());
    }
    Ok(tree_text(&q.tree))
}

#[cfg(feature = "components-data")]
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn grid_header_and_rows_en_us_snapshot() -> Result<(), String> {
    let mut theme = ThemeManager::default();
    theme.set_locale_tag("en-US");
    let text = grid_text(Locale::EnUs, &theme)?;
    insta::assert_snapshot!("grid_header_rows_en_us", text);
    Ok(())
}

#[cfg(feature = "components-data")]
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn grid_header_and_rows_pt_br_snapshot() -> Result<(), String> {
    let mut theme = ThemeManager::default();
    theme.set_locale_tag("pt-BR");
    let text = grid_text(Locale::PtBr, &theme)?;
    insta::assert_snapshot!("grid_header_rows_pt_br", text);
    Ok(())
}
