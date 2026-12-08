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

    // Open, the box stays the header (the list floats) and the options keep
    // their rows.
    compact.handle_event(&key(DOWN), rect);
    assert!(compact.is_open());
    assert_eq!(std_layout(&mut compact, 280.0)?.height, 40.0);
    let rows = compact.virtual_accessibility_nodes(rect);
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|r| r.bounds.height == 40.0));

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

    // Open, the box stays the header and each option row of the list is its
    // line and paddings.
    let header_rect = LayoutRect::new(0.0, 0.0, 480.0, standard_h);
    standard.handle_event(&key(DOWN), header_rect);
    assert!(standard.is_open());
    assert_eq!(layout(&mut standard, 480.0, metrics)?.height, standard_h);
    let rows = standard.virtual_accessibility_nodes(header_rect);
    assert_eq!(rows.len(), 3);
    for row in &rows {
        assert_eq!(row.bounds.height, option + 2.0 * 10.0);
    }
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

// ---------------------------------------------------------------------
// The open list stays inside the window (G4): it opens on the overlay,
// below the header or above it when there is more room, and scrolls when
// neither side holds every option.

mod in_window {
    use super::*;
    use iron_engine_ui::core::accessibility::AccessibleNode;
    use iron_engine_ui::layout::engine::LayoutRect;

    const WINDOW: LayoutRect = LayoutRect::new(0.0, 0.0, 1240.0, 800.0);

    fn twelve() -> Md3Select {
        Md3Select::new("Model", (1..=12).map(|n| format!("Option {n}")))
    }

    /// Select laid out at `y`, painted once (the host learns the window).
    fn placed(s: &mut Md3Select, y: f32) -> Result<LayoutRect, String> {
        let h = std_layout(s, 280.0)?.height;
        let rect = LayoutRect::new(100.0, y, 280.0, h);
        let mut prims = Vec::new();
        s.render_overlay(rect, WINDOW, &ThemeManager::default(), &mut prims);
        Ok(rect)
    }

    fn repaint(s: &Md3Select, rect: LayoutRect) -> usize {
        let mut prims = Vec::new();
        s.render_overlay(rect, WINDOW, &ThemeManager::default(), &mut prims);
        prims.len()
    }

    fn options(s: &Md3Select, rect: LayoutRect) -> Vec<AccessibleNode> {
        s.virtual_accessibility_nodes(rect)
    }

    fn inside_window(r: LayoutRect) -> bool {
        r.x >= WINDOW.x
            && r.y >= WINDOW.y
            && r.x + r.width <= WINDOW.x + WINDOW.width
            && r.y + r.height <= WINDOW.y + WINDOW.height
    }

    fn wheel(s: &mut Md3Select, rect: LayoutRect, at: (f32, f32), delta_y: f32) {
        let mut event = DomEvent::new(DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y,
        });
        event.client_x = at.0;
        event.client_y = at.1;
        s.handle_event(&event, rect);
    }

    #[test]
    fn twelve_options_at_y360_stay_inside_the_window_and_scroll() -> Result<(), String> {
        let mut s = twelve();
        let rect = placed(&mut s, 360.0)?;
        s.handle_event(&key(DOWN), rect);
        assert!(s.is_open());
        repaint(&s, rect);
        let shown = options(&s, rect);
        assert!(!shown.is_empty());
        for node in &shown {
            assert!(inside_window(node.bounds), "{:?}", node.bounds);
        }
        assert!(
            shown.len() < 12,
            "{} rows fit below, the rest scrolls",
            shown.len()
        );
        // Every option is reachable: ArrowDown to the last leaves it visible
        // and the highlight on it, inside the window.
        for _ in 0..11 {
            s.handle_event(&key(DOWN), rect);
            repaint(&s, rect);
        }
        assert_eq!(s.highlighted_index(), Some(11));
        let last = s.option_id(11).ok_or("last option id")?;
        let shown = options(&s, rect);
        let node = shown
            .iter()
            .find(|n| n.id == last)
            .ok_or("the last option is visible")?;
        assert!(inside_window(node.bounds), "{:?}", node.bounds);
        assert!(shown.iter().all(|n| inside_window(n.bounds)));
        // Up again brings the first back.
        for _ in 0..11 {
            s.handle_event(&key(38), rect);
            repaint(&s, rect);
        }
        let first = s.option_id(0).ok_or("first option id")?;
        assert!(options(&s, rect).iter().any(|n| n.id == first));
        Ok(())
    }

    /// The report's case: the list keeps the window margin and opens with
    /// whole options only (the cut last row read as a defect).
    #[test]
    fn a_scrolling_list_keeps_the_window_margin_and_shows_whole_options() -> Result<(), String> {
        let mut s = twelve();
        let rect = placed(&mut s, 360.0)?;
        s.handle_event(&key(DOWN), rect);
        repaint(&s, rect);
        let shown = options(&s, rect);
        let row = shown.first().ok_or("an option is visible")?.bounds.height;
        assert!(row > 0.0);
        for node in &shown {
            assert!(
                (node.bounds.height - row).abs() < 0.01,
                "every visible option is whole: {:?}",
                node.bounds
            );
        }
        let bottom = shown
            .iter()
            .map(|n| n.bounds.y + n.bounds.height)
            .fold(f32::MIN, f32::max);
        let margin = iron_engine_ui::core::anchored::Anchored::VIEWPORT_MARGIN;
        assert!(
            bottom <= WINDOW.y + WINDOW.height - margin + 0.01,
            "the list ends {} dp from the bottom edge",
            WINDOW.y + WINDOW.height - bottom
        );
        assert!(shown.len() < 12, "the rest still scrolls");
        Ok(())
    }

    #[test]
    fn the_wheel_scrolls_the_list_and_home_end_reach_the_ends() -> Result<(), String> {
        let mut s = twelve();
        let rect = placed(&mut s, 360.0)?;
        s.handle_event(&key(DOWN), rect);
        repaint(&s, rect);
        let first = s.option_id(0).ok_or("id")?;
        let before = options(&s, rect);
        assert!(before.iter().any(|n| n.id == first));
        let inside = before[0].bounds;
        wheel(&mut s, rect, (inside.x + 10.0, inside.y + 10.0), -400.0);
        repaint(&s, rect);
        let after = options(&s, rect);
        assert!(
            !after.iter().any(|n| n.id == first),
            "the wheel moved the first option out of the list"
        );
        let last = s.option_id(11).ok_or("id")?;
        assert!(after.iter().any(|n| n.id == last), "down to the last");
        assert!(after.iter().all(|n| inside_window(n.bounds)));
        // End and Home move the highlight and bring it into view.
        s.handle_event(&key(35), rect);
        repaint(&s, rect);
        assert_eq!(s.highlighted_index(), Some(11));
        s.handle_event(&key(36), rect);
        repaint(&s, rect);
        assert_eq!(s.highlighted_index(), Some(0));
        assert!(options(&s, rect).iter().any(|n| n.id == first));
        Ok(())
    }

    #[test]
    fn a_click_on_a_scrolled_option_selects_that_option() -> Result<(), String> {
        let picked = Rc::new(Cell::new(usize::MAX));
        let sink = picked.clone();
        let mut s = twelve().with_on_change(move |i| sink.set(i));
        let rect = placed(&mut s, 360.0)?;
        s.handle_event(&key(DOWN), rect);
        repaint(&s, rect);
        s.handle_event(&key(35), rect);
        repaint(&s, rect);
        let last = s.option_id(11).ok_or("id")?;
        let node = options(&s, rect)
            .into_iter()
            .find(|n| n.id == last)
            .ok_or("last visible")?;
        let (x, y) = center(node.bounds);
        let mut event = DomEvent::new(DomEventKind::Click);
        event.client_x = x;
        event.client_y = y;
        s.handle_event(&event, rect);
        assert_eq!(picked.get(), 11);
        assert_eq!(s.selected_index(), Some(11));
        assert!(!s.is_open());
        Ok(())
    }

    #[test]
    fn near_the_top_it_opens_below_with_every_option() -> Result<(), String> {
        let mut s = twelve();
        let rect = placed(&mut s, 20.0)?;
        s.handle_event(&key(DOWN), rect);
        repaint(&s, rect);
        let shown = options(&s, rect);
        assert_eq!(shown.len(), 12, "everything fits below");
        assert!(shown[0].bounds.y >= rect.y + rect.height);
        assert!(shown.iter().all(|n| inside_window(n.bounds)));
        Ok(())
    }

    #[test]
    fn near_the_bottom_it_opens_above_when_more_room_is_there() -> Result<(), String> {
        let mut s = Md3Select::new("Model", (1..=5).map(|n| format!("Option {n}")));
        let rect = placed(&mut s, 700.0)?;
        s.handle_event(&key(DOWN), rect);
        repaint(&s, rect);
        let shown = options(&s, rect);
        assert_eq!(shown.len(), 5, "all five fit above");
        assert!(shown.iter().all(|n| n.bounds.y + n.bounds.height <= rect.y));
        assert!(shown.iter().all(|n| inside_window(n.bounds)));
        Ok(())
    }
}

#[test]
fn an_index_set_before_the_options_applies_when_they_arrive() {
    let mut s = Md3Select::new("Cidade", Vec::<String>::new());
    assert!(s.set_selected_index(Some(1)).is_ok(), "kept as pending");
    assert_eq!(s.selected_index(), None, "nothing to select yet");
    s.set_options(["Lisboa", "Porto", "Faro"]);
    assert_eq!(s.selected_index(), Some(1));
    // An index outside a non-empty list is still refused.
    assert!(s.set_selected_index(Some(9)).is_err());
    assert_eq!(s.selected_index(), Some(1));
}

#[test]
fn a_pending_index_waits_for_an_option_it_can_point_at() {
    let mut s = Md3Select::new("Cidade", Vec::<String>::new());
    assert!(s.set_selected_index(Some(2)).is_ok());
    s.set_options(["Lisboa"]);
    assert_eq!(s.selected_index(), None, "index 2 is not an option yet");
    s.set_options(["Lisboa", "Porto", "Faro"]);
    assert_eq!(s.selected_index(), Some(2));
}

#[test]
fn a_later_call_replaces_the_pending_index() {
    let mut s = Md3Select::new("Cidade", Vec::<String>::new());
    assert!(s.set_selected_index(Some(2)).is_ok());
    assert!(s.set_selected_index(None).is_ok());
    s.set_options(["Lisboa", "Porto", "Faro"]);
    assert_eq!(s.selected_index(), None);
}
