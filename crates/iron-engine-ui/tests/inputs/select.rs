//! Dedicated tests: `Md3Select`.
//! Arrows open and move the highlight, Enter/Space confirm, Escape closes without
//! changing the selection; the role is ComboBox with a value and expansion state.

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3Select;

fn select() -> Md3Select {
    Md3Select::new("Cidade", ["Lisboa", "Porto", "Faro"])
}

#[test]
fn down_arrow_opens_then_moves_highlight() -> Result<(), String> {
    let mut s = select();
    let rect = std_layout(&mut s, 280.0)?;
    s.handle_event(&key(DOWN), rect);
    assert!(s.is_open(), "Down arrow opens the list");
    assert_eq!(s.highlighted_index(), Some(0));
    s.handle_event(&key(DOWN), rect);
    assert_eq!(s.highlighted_index(), Some(1), "arrow moves the highlight");
    assert_eq!(s.selected_index(), None, "highlighting does not select");
    Ok(())
}

#[test]
fn enter_commits_highlighted_option_and_fires_change() -> Result<(), String> {
    let picked = Rc::new(Cell::new(usize::MAX));
    let sink = picked.clone();
    let mut s = select().with_on_change(move |i| sink.set(i));
    let rect = std_layout(&mut s, 280.0)?;
    s.handle_event(&key(DOWN), rect);
    s.handle_event(&key(DOWN), rect);
    s.handle_event(&key(ENTER), rect);
    assert_eq!(s.selected_index(), Some(1), "Enter confirma o destaque");
    assert_eq!(picked.get(), 1, "on_change receives the index");
    assert!(!s.is_open(), "confirming closes the list");
    Ok(())
}

#[test]
fn escape_closes_without_changing_selection() -> Result<(), String> {
    let mut s = select().with_options(["Lisboa", "Porto", "Faro"]);
    let rect = std_layout(&mut s, 280.0)?;
    s.handle_event(&key(DOWN), rect);
    s.handle_event(&key(DOWN), rect);
    s.handle_event(&key(ESCAPE), rect);
    assert!(!s.is_open(), "Escape closes");
    assert_eq!(
        s.selected_index(),
        None,
        "Escape does not change the selection"
    );
    Ok(())
}

#[test]
fn accessibility_exposes_combobox_value_and_expanded_state() -> Result<(), String> {
    let mut s = select();
    s.set_selected_index(Some(2)).map_err(|e| e.to_string())?;
    let rect = std_layout(&mut s, 280.0)?;
    let closed = A11yQuery::of_widget(&s, rect);
    let node = closed
        .by_role(AccessibilityRole::ComboBox)
        .first()
        .copied()
        .ok_or("no ComboBox node")?;
    assert_eq!(node.label.as_deref(), Some("Cidade"));
    assert_eq!(node.value.as_deref(), Some("Faro"));
    assert_eq!(node.expanded, Some(false));
    s.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    s.handle_event(&key(DOWN), rect);
    let open = A11yQuery::of_widget(&s, rect);
    assert_eq!(
        open.by_role(AccessibilityRole::ComboBox)
            .first()
            .and_then(|n| n.expanded),
        Some(true)
    );
    assert_eq!(open.by_role(AccessibilityRole::ListBoxOption).len(), 3);
    open.assert_tree_valid()?;
    Ok(())
}

#[test]
fn closed_select_is_idle_after_first_draw() -> Result<(), String> {
    let mut s = select();
    let rect = std_layout(&mut s, 280.0)?;
    assert_idle(&mut s, rect)
}

/// IMM-V4: the compact density is 40 dp tall, like the toolbar buttons,
/// with the arrow and the header text centred in it; the open list keeps
/// its rows, and the standard select keeps its height (a 56 dp row that
/// grows to 60 with the 24 dp line and its 18 dp paddings).
#[test]
fn imm_v4_compact_select_is_40_dp() -> Result<(), String> {
    use iron_engine_ui::widgets::{ButtonVariant, Md3Button, SelectDensity};
    let mut standard = select();
    assert_eq!(standard.density(), SelectDensity::Standard);
    let standard_h = std_layout(&mut standard, 280.0)?.height;
    assert!(standard_h >= 56.0, "{standard_h}");

    let mut compact = select().with_density(SelectDensity::Compact);
    let rect = std_layout(&mut compact, 280.0)?;
    let mut button = Md3Button::new("Export", ButtonVariant::Filled);
    assert_eq!(rect.height, 40.0);
    assert_eq!(rect.height, std_layout(&mut button, 280.0)?.height);

    let text = paint(&compact, rect).1;
    let arrow = text
        .iter()
        .find(|c| c.icon_path.is_some())
        .ok_or("arrow drawn")?;
    assert_eq!(
        arrow.baseline_y,
        rect.y + (40.0 - 24.0) * 0.5,
        "arrow centred"
    );
    assert!(
        text.iter().any(|c| c.icon_path.is_none()
            && c.baseline_y > rect.y
            && c.baseline_y < rect.y + 40.0),
        "header text inside the 40 dp row"
    );

    // Open, only the header shrank: the options keep their rows.
    let open_standard = {
        let mut s = select();
        let r = std_layout(&mut s, 280.0)?;
        s.handle_event(&key(DOWN), r);
        std_layout(&mut s, 280.0)?.height
    };
    compact.handle_event(&key(DOWN), rect);
    assert!(compact.is_open());
    assert_eq!(
        std_layout(&mut compact, 280.0)?.height,
        open_standard - (standard_h - 40.0)
    );

    // The setter lays it out again.
    compact.set_density(SelectDensity::Standard);
    compact.handle_event(&key(ESCAPE), rect);
    assert_eq!(std_layout(&mut compact, 280.0)?.height, standard_h);
    Ok(())
}

/// IMM-V9: at text scale 2.0 a row grows with its text once, not twice:
/// a compact header of one line is its 48 dp line and 8 dp paddings
/// (64 dp, it used to be 112), the standard one its line and 18 dp
/// paddings, and an option row its 40 dp line and 10 dp paddings.
#[test]
fn imm_v9_select_rows_scale_with_the_text_once() -> Result<(), String> {
    use iron_engine_ui::widgets::SelectDensity;
    let metrics = UiMetrics::new(2.0, UiDensity::Standard).map_err(str::to_owned)?;
    let header = metrics.type_style(TypeRole::BodyLarge).line_height;
    let option = metrics.type_style(TypeRole::LabelLarge).line_height;
    let categories = || {
        let mut s = Md3Select::new("Categoria", ["Todas", "Vídeo", "Áudio"]);
        s.set_selected_index(Some(0)).map(|_| s)
    };

    let mut compact = categories()?.with_density(SelectDensity::Compact);
    let rect = layout(&mut compact, 480.0, metrics)?;
    let header_lines: Vec<_> = paint(&compact, rect)
        .1
        .into_iter()
        .filter(|c| c.icon_path.is_none())
        .collect();
    assert_eq!(header_lines.len(), 1, "one line: {header_lines:?}");
    assert_eq!(header_lines[0].text.as_str(), "Categoria: Todas");
    assert_eq!(rect.height, header + 2.0 * 8.0);

    let mut standard = categories()?;
    let standard_h = layout(&mut standard, 480.0, metrics)?.height;
    assert_eq!(standard_h, header + 2.0 * 18.0);

    // Open, each option row adds its line and paddings.
    standard.handle_event(&key(DOWN), LayoutRect::new(0.0, 0.0, 480.0, standard_h));
    assert!(standard.is_open());
    let open_h = layout(&mut standard, 480.0, metrics)?.height;
    assert_eq!(open_h, standard_h + 3.0 * (option + 2.0 * 10.0));
    Ok(())
}

/// IMM-V6: the accessible label names the combobox instead of the visible
/// text, which does not change; without it the visible text is the name.
#[test]
fn imm_v6_accessible_label_names_the_combobox() -> Result<(), String> {
    let name = |s: &Md3Select, rect| {
        A11yQuery::of_widget(s, rect)
            .by_role(AccessibilityRole::ComboBox)
            .first()
            .and_then(|n| n.label.clone())
    };
    let mut plain = select();
    let rect = std_layout(&mut plain, 280.0)?;
    assert_eq!(name(&plain, rect).as_deref(), Some("Cidade"));
    let mut named = select().with_accessible_label("Cidade de entrega");
    let rect = std_layout(&mut named, 280.0)?;
    assert_eq!(name(&named, rect).as_deref(), Some("Cidade de entrega"));
    assert_eq!(named.label(), "Cidade", "the select still shows its text");
    assert_eq!(named.accessible_label(), "Cidade de entrega");
    named.set_accessible_label(None);
    assert_eq!(name(&named, rect).as_deref(), Some("Cidade"));
    Ok(())
}
