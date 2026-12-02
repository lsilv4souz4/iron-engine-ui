//! Fixed texts of the progress, navigation and feedback
//! widgets in the theme's locale. With `en-US` the accessible names come out
//! in English; with the default theme they stay in pt-BR, byte for byte.

use crate::support;
use crate::support::widgets::english;
use crate::support::widgets::layout_in;
use support::A11yQuery;

use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::widgets::{
    BreadcrumbItem, Md3Breadcrumb, Md3Inplace, Md3LinearProgressIndicator, Md3Skeleton,
};

/// The pt-BR theme: the library default is en-US, so Portuguese is explicit.
fn pt_theme() -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_locale_tag("pt-BR");
    theme
}

#[test]
fn en_us_indeterminate_progress_reports_its_state() -> Result<(), String> {
    let theme = english();
    let mut bar = Md3LinearProgressIndicator::indeterminate("Upload");
    let rect = layout_in(&mut bar, &theme)?;
    let query = A11yQuery::of_widget(&bar, rect);
    let value = query
        .by_label("Upload")
        .and_then(|n| n.value.clone())
        .ok_or_else(|| "missing progress bar".to_string())?;
    assert_eq!(value, "Indeterminate");
    Ok(())
}

#[test]
fn en_us_skeleton_is_named_loading() -> Result<(), String> {
    let theme = english();
    let mut skeleton = Md3Skeleton::text(2);
    let rect = layout_in(&mut skeleton, &theme)?;
    let query = A11yQuery::of_widget(&skeleton, rect);
    assert!(query.by_label("Loading").is_some());
    Ok(())
}

#[test]
fn en_us_inplace_names_its_edit_action() -> Result<(), String> {
    let theme = english();
    let mut inplace = Md3Inplace::new("Name");
    let rect = layout_in(&mut inplace, &theme)?;
    let query = A11yQuery::of_widget(&inplace, rect);
    assert!(query.by_label("Edit Name").is_some());
    Ok(())
}

#[test]
fn en_us_breadcrumb_names_its_navigation() -> Result<(), String> {
    let theme = english();
    let mut crumbs = Md3Breadcrumb::new(vec![
        BreadcrumbItem::new("Home"),
        BreadcrumbItem::new("Docs"),
    ]);
    let rect = layout_in(&mut crumbs, &theme)?;
    let query = A11yQuery::of_widget(&crumbs, rect);
    assert!(query.by_label("Breadcrumb navigation").is_some());
    Ok(())
}

#[test]
fn default_theme_keeps_pt_br_names() -> Result<(), String> {
    let theme = pt_theme();

    let mut skeleton = Md3Skeleton::text(1);
    let rect = layout_in(&mut skeleton, &theme)?;
    assert!(A11yQuery::of_widget(&skeleton, rect)
        .by_label("Carregando")
        .is_some());

    let mut inplace = Md3Inplace::new("Nome");
    let rect = layout_in(&mut inplace, &theme)?;
    assert!(A11yQuery::of_widget(&inplace, rect)
        .by_label("Editar Nome")
        .is_some());

    let mut crumbs = Md3Breadcrumb::new(vec![BreadcrumbItem::new("Início")]);
    let rect = layout_in(&mut crumbs, &theme)?;
    assert!(A11yQuery::of_widget(&crumbs, rect)
        .by_label("Trilha de navegação")
        .is_some());
    Ok(())
}
