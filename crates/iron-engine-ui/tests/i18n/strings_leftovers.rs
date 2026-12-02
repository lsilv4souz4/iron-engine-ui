//! Texts that still came out in pt-BR at run time
//! (progress and motion status, singular/plural counts of the palette and
//! autocomplete, navigation bar and drawer descriptions). With the pt-BR theme
//! the text comes out byte for byte the same as before; with `en-US` it is in English.

use crate::support;
use crate::support::widgets::english;
use crate::support::widgets::layout_in;
use support::A11yQuery;

use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::locale::{fill, Locale, UiStrings};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3MotionView, MotionController, MotionKind};
use md3_icons::Md3IconPaths;

fn motion_value(kind: MotionKind, theme: &ThemeManager) -> Result<String, String> {
    let mut view = Md3MotionView::new(kind, MotionController::default());
    let rect = layout_in(&mut view, theme)?;
    let query = A11yQuery::of_widget(&view, rect);
    query
        .by_label(&format!("{kind:?}"))
        .and_then(|n| n.value.clone())
        .ok_or_else(|| "missing motion node".to_string())
}

/// The pt-BR theme: the library default is en-US, so Portuguese is explicit.
fn pt_theme() -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_locale_tag("pt-BR");
    theme
}

#[test]
fn pt_br_ripple_status_keeps_its_text() -> Result<(), String> {
    let value = motion_value(MotionKind::Ripple, &pt_theme())?;
    assert!(
        value.starts_with("Pressione e solte nesta superfície · "),
        "{value}"
    );
    Ok(())
}

#[test]
fn en_us_ripple_status_is_english() -> Result<(), String> {
    let value = motion_value(MotionKind::Ripple, &english())?;
    assert!(
        value.starts_with("Press and release on this surface · "),
        "{value}"
    );
    Ok(())
}

#[test]
fn motion_curve_status_differs_between_pt_br_and_en_us() -> Result<(), String> {
    let pt = motion_value(MotionKind::Curve, &pt_theme())?;
    let en = motion_value(MotionKind::Curve, &english())?;
    assert!(pt.starts_with("Valor ") && pt.contains(" · alvo "), "{pt}");
    assert!(
        en.starts_with("Value ") && en.contains(" · target "),
        "{en}"
    );
    assert_ne!(pt, en);
    Ok(())
}

#[test]
fn navigation_bar_dot_badge_is_localized() -> Result<(), String> {
    let destinations =
        vec![NavDestination::new("Início", Md3IconPaths::HOME).with_badge(BadgeContent::Dot)];
    let mut bar = Md3NavigationBar::new("Principal", destinations.clone());
    let rect = layout_in(&mut bar, &pt_theme())?;
    let pt = bar.virtual_accessibility_nodes(rect);
    assert_eq!(pt[0].description.as_deref(), Some("Novo"));

    let mut bar = Md3NavigationBar::new("Principal", destinations);
    let rect = layout_in(&mut bar, &english())?;
    let en = bar.virtual_accessibility_nodes(rect);
    assert_eq!(en[0].description.as_deref(), Some("New"));
    Ok(())
}

#[test]
fn navigation_drawer_dot_badge_is_localized() -> Result<(), String> {
    let destinations =
        vec![NavDestination::new("Início", Md3IconPaths::HOME).with_badge(BadgeContent::Dot)];
    let mut drawer = Md3NavigationDrawer::standard(
        "Menu",
        Md3NavigationDrawer::destinations_only(destinations.clone()),
    );
    let rect = layout_in(&mut drawer, &english())?;
    let en = drawer.virtual_accessibility_nodes(rect);
    assert_eq!(en[0].description.as_deref(), Some("New"));

    let mut drawer =
        Md3NavigationDrawer::standard("Menu", Md3NavigationDrawer::destinations_only(destinations));
    let rect = layout_in(&mut drawer, &pt_theme())?;
    let pt = drawer.virtual_accessibility_nodes(rect);
    assert_eq!(pt[0].description.as_deref(), Some("Novo"));
    Ok(())
}

#[test]
fn palette_count_is_singular_and_plural_per_locale() {
    let pt = UiStrings::of(Locale::PtBr);
    assert_eq!(pt.palette_count_one, "1 comando");
    assert_eq!(fill(pt.palette_count_other, &["3"]), "3 comandos");
    let en = UiStrings::of(Locale::EnUs);
    assert_eq!(en.palette_count_one, "1 command");
    assert_eq!(fill(en.palette_count_other, &["3"]), "3 commands");
}

#[test]
fn autocomplete_count_is_singular_and_plural_per_locale() {
    let pt = UiStrings::of(Locale::PtBr);
    assert_eq!(pt.autocomplete_results_one, "1 resultado");
    assert_eq!(
        fill(pt.autocomplete_results_other, &["12"]),
        "12 resultados"
    );
    let en = UiStrings::of(Locale::EnUs);
    assert_eq!(en.autocomplete_results_one, "1 result");
    assert_eq!(fill(en.autocomplete_results_other, &["12"]), "12 results");
}

#[test]
fn progress_status_template_keeps_pt_br_text() {
    let pt = UiStrings::of(Locale::PtBr);
    assert_eq!(
        fill(pt.progress_status_template, &["50%", "Pausado"]),
        "Progresso: 50% · Pausado"
    );
    assert_eq!(pt.progress_indeterminate_value, "indeterminado");
    let en = UiStrings::of(Locale::EnUs);
    assert_eq!(
        fill(en.progress_status_template, &["50%", "Paused"]),
        "Progress: 50% · Paused"
    );
    assert_ne!(pt.progress_status_template, en.progress_status_template);
}
