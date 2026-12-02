//! Fixed texts of the grid, the tree and the pager come from
//! the theme's locale table. With `en-US` they appear in English; with
//! `pt-BR` they appear in Portuguese.

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    CellValue, Column, ListSelection, Md3DataGrid, Md3Paginator, Md3TreeView, Pagination, TreeNode,
    VecRowProvider, VecTreeProvider,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn en_theme() -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_locale_tag("en-US");
    theme
}

fn painted(root: &mut Box<dyn Widget>, theme: &ThemeManager) -> Vec<String> {
    let frame = Frame::draw_with(root, 640.0, 480.0, theme);
    frame
        .text
        .iter()
        .map(|t| t.text.as_str().to_owned())
        .collect()
}

fn has(texts: &[String], wanted: &str) -> bool {
    texts.iter().any(|t| t == wanted)
}

/// The pt-BR theme: the library default is en-US, so Portuguese is explicit.
fn pt_theme() -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_locale_tag("pt-BR");
    theme
}

#[test]
fn paginator_labels_follow_the_theme_locale() -> TestResult {
    let mut en: Box<dyn Widget> = Box::new(
        Md3Paginator::new(Pagination::new(10, 50))
            .with_locale(iron_engine_ui::locale::Locale::EnUs),
    );
    let texts = painted(&mut en, &en_theme());
    assert!(has(&texts, "Rows per page:"), "{texts:?}");
    assert!(has(&texts, "1–10 of 50 rows"), "{texts:?}");
    Ok(())
}

#[test]
fn paginator_default_theme_keeps_pt_br_texts() -> TestResult {
    let mut pt: Box<dyn Widget> = Box::new(Md3Paginator::new(Pagination::new(10, 50)));
    let texts = painted(&mut pt, &pt_theme());
    assert!(has(&texts, "Linhas por página:"), "{texts:?}");
    assert!(has(&texts, "1–10 de 50 linhas"), "{texts:?}");
    Ok(())
}

#[test]
fn grid_empty_state_follows_the_theme_locale() -> TestResult {
    let columns = vec![Column::new("id", "Id")];
    let empty = VecRowProvider::new(["id"], Vec::<Vec<CellValue>>::new());
    let mut en: Box<dyn Widget> = Box::new(Md3DataGrid::new(columns.clone(), empty.clone()));
    let texts = painted(&mut en, &en_theme());
    assert!(has(&texts, "No records"), "{texts:?}");

    let mut pt: Box<dyn Widget> = Box::new(Md3DataGrid::new(columns, empty));
    let texts = painted(&mut pt, &pt_theme());
    assert!(has(&texts, "Nenhum registro"), "{texts:?}");
    Ok(())
}

#[test]
fn grid_select_all_label_follows_the_theme_locale() -> TestResult {
    let columns = vec![Column::new("id", "Id")];
    let rows = VecRowProvider::new(["id"], vec![vec![CellValue::Integer(1)]]);
    let mut en: Box<dyn Widget> = Box::new(
        Md3DataGrid::new(columns.clone(), rows.clone()).with_selection(ListSelection::Multi),
    );
    let frame = Frame::draw_with(&mut en, 640.0, 480.0, &en_theme());
    let query = A11yQuery::of_frame(en.as_ref(), &frame);
    assert!(
        query.by_label("Select all rows on page").is_some(),
        "{:?}",
        query.by_role(AccessibilityRole::ColumnHeader).len()
    );

    let mut pt: Box<dyn Widget> =
        Box::new(Md3DataGrid::new(columns, rows).with_selection(ListSelection::Multi));
    let frame = Frame::draw_with(&mut pt, 640.0, 480.0, &pt_theme());
    let query = A11yQuery::of_frame(pt.as_ref(), &frame);
    assert!(
        query
            .by_label("Selecionar todas as linhas da página")
            .is_some(),
        "pt-BR select-all label changed"
    );
    Ok(())
}

#[test]
fn tree_default_label_follows_the_theme_locale() -> TestResult {
    let mut en: Box<dyn Widget> =
        Box::new(Md3TreeView::new(VecTreeProvider::new(vec![TreeNode::new(
            "root",
        )])));
    let frame = Frame::draw_with(&mut en, 640.0, 480.0, &en_theme());
    let query = A11yQuery::of_frame(en.as_ref(), &frame);
    assert!(
        query
            .by_role(AccessibilityRole::Tree)
            .iter()
            .any(|n| n.label.as_deref() == Some("Tree")),
        "tree label is not the en-US default"
    );

    let mut pt: Box<dyn Widget> =
        Box::new(Md3TreeView::new(VecTreeProvider::new(vec![TreeNode::new(
            "root",
        )])));
    let frame = Frame::draw_with(&mut pt, 640.0, 480.0, &pt_theme());
    let query = A11yQuery::of_frame(pt.as_ref(), &frame);
    assert!(
        query
            .by_role(AccessibilityRole::Tree)
            .iter()
            .any(|n| n.label.as_deref() == Some("Árvore")),
        "tree label changed from pt-BR"
    );
    Ok(())
}
