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

/// The option nodes of the open list (without its `ListBox` container).
fn option_nodes(
    s: &Md3Select,
    rect: LayoutRect,
) -> Vec<iron_engine_ui::core::accessibility::AccessibleNode> {
    s.virtual_accessibility_nodes(rect)
        .into_iter()
        .filter(|n| n.role == AccessibilityRole::ListBoxOption)
        .collect()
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
    let mut s = select()
        .with_on_change(move |selected| sink.set(selected.first().copied().unwrap_or(usize::MAX)));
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
    let rows = option_nodes(&compact, rect);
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
    let metrics = UiMetrics::new(2.0, UiDensity::Standard).map_err(|e| e.to_string())?;
    let header = metrics.type_style(TypeRole::BodyLarge).line_height;
    let option = metrics.type_style(TypeRole::LabelLarge).line_height;
    let categories = || {
        let mut s = Md3Select::new("Categoria", ["Todas", "Vídeo", "Áudio"]);
        s.set_selected_index(Some(0))
            .map(|_| s)
            .map_err(|e| e.to_string())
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
    let rows = option_nodes(&standard, header_rect);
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
        option_nodes(s, rect)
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
        let mut s = twelve().with_on_change(move |selected| {
            sink.set(selected.first().copied().unwrap_or(usize::MAX))
        });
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

// ---------------------------------------------------------------------
// Option model, bound selection, multiple selection, filter, type-ahead,
// disabled options and long lists.

mod options_model {
    use super::*;
    use iron_engine_ui::core::accessibility::AccessibleNode;
    use iron_engine_ui::core::graph::Signal;
    use iron_engine_ui::layout::engine::LayoutRect;
    use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
    use iron_engine_ui::widgets::{SelectItem, SelectOption};
    use std::cell::RefCell;

    const WINDOW: LayoutRect = LayoutRect::new(0.0, 0.0, 1240.0, 800.0);

    /// Select laid out at the top of the window, painted once (the host
    /// learns the window).
    fn placed(s: &mut Md3Select) -> Result<LayoutRect, String> {
        let h = std_layout(s, 280.0)?.height;
        let rect = LayoutRect::new(100.0, 40.0, 280.0, h);
        overlay(s, rect);
        Ok(rect)
    }

    /// The overlay paint: (primitives, text).
    fn overlay(
        s: &Md3Select,
        rect: LayoutRect,
    ) -> (Vec<GpuPrimitiveInstance>, Vec<TextDrawCommand>) {
        let theme = ThemeManager::default();
        let (mut prims, mut text) = (Vec::new(), Vec::new());
        s.render_overlay(rect, WINDOW, &theme, &mut prims);
        s.render_overlay_text(rect, WINDOW, &theme, &mut text);
        (prims, text)
    }

    fn nodes(s: &Md3Select, rect: LayoutRect, role: AccessibilityRole) -> Vec<AccessibleNode> {
        s.virtual_accessibility_nodes(rect)
            .into_iter()
            .filter(|n| n.role == role)
            .collect()
    }

    fn labels(nodes: &[AccessibleNode]) -> Vec<String> {
        nodes.iter().filter_map(|n| n.label.clone()).collect()
    }

    fn text(t: &str) -> DomEvent {
        DomEvent::new(DomEventKind::TextInput(t.into()))
    }

    fn click_at(s: &mut Md3Select, rect: LayoutRect, at: LayoutRect) {
        let (x, y) = center(at);
        let mut event = DomEvent::new(DomEventKind::Click);
        event.client_x = x;
        event.client_y = y;
        s.handle_event(&event, rect);
    }

    fn header_text(s: &Md3Select, rect: LayoutRect) -> String {
        paint(s, rect)
            .1
            .iter()
            .filter(|c| c.icon_path.is_none())
            .map(|c| c.text.as_str().to_owned())
            .collect()
    }

    #[test]
    fn plain_strings_still_build_a_select() -> Result<(), String> {
        let owned: Vec<String> = vec!["Lisboa".into(), "Porto".into()];
        let from_refs = Md3Select::new("Cidade", owned.iter());
        let from_owned = Md3Select::new("Cidade", owned.clone());
        let from_str = Md3Select::new("Cidade", ["Lisboa", "Porto"]);
        for s in [&from_refs, &from_owned, &from_str] {
            let names: Vec<&str> = s.options().iter().map(|o| o.label.as_str()).collect();
            assert_eq!(names, ["Lisboa", "Porto"]);
            assert_eq!(s.items().len(), 2);
            assert!(s
                .options()
                .iter()
                .all(|o| !o.disabled && o.value() == o.label));
        }
        let mut s = from_str.with_options(["Faro"]);
        assert_eq!(s.options().len(), 1);
        s.set_options(vec![SelectOption::new("Braga").with_value("bra")]);
        assert_eq!(s.options()[0].value(), "bra");
        Ok(())
    }

    fn sectioned() -> Md3Select {
        Md3Select::new(
            "Formato",
            [
                SelectItem::section("Vídeo"),
                "MP4".into(),
                "WebM".into(),
                SelectItem::Divider,
                SelectItem::section("Áudio"),
                SelectOption::new("WAV")
                    .with_supporting("Sem perdas")
                    .into(),
            ],
        )
    }

    #[test]
    fn sections_and_dividers_take_no_index() -> Result<(), String> {
        let mut s = sectioned();
        assert_eq!(s.options().len(), 3, "only options count");
        assert_eq!(s.items().len(), 6);
        s.set_selected_index(Some(2)).map_err(|e| e.to_string())?;
        assert_eq!(s.selected_text(), Some("WAV"));
        assert!(
            s.set_selected_index(Some(3)).is_err(),
            "3 is past the options"
        );
        let rect = placed(&mut s)?;
        s.handle_event(&key(HOME), rect);
        s.handle_event(&key(DOWN), rect);
        assert!(s.is_open());
        overlay(&s, rect);
        // Opened on the selected option; Up skips the header and the
        // divider to the previous option.
        assert_eq!(s.highlighted_index(), Some(2));
        s.handle_event(&key(UP), rect);
        assert_eq!(s.highlighted_index(), Some(1));
        s.handle_event(&key(36), rect);
        assert_eq!(
            s.highlighted_index(),
            Some(0),
            "Home lands on the first option"
        );
        overlay(&s, rect);
        let options = nodes(&s, rect, AccessibilityRole::ListBoxOption);
        assert_eq!(labels(&options), ["MP4", "WebM", "WAV"]);
        let positions: Vec<_> = options.iter().map(|n| (n.pos_in_set, n.set_size)).collect();
        assert_eq!(
            positions,
            [(Some(1), Some(3)), (Some(2), Some(3)), (Some(3), Some(3))]
        );
        assert_eq!(options[2].description.as_deref(), Some("Sem perdas"));
        let groups = nodes(&s, rect, AccessibilityRole::Group);
        assert_eq!(labels(&groups), ["Vídeo", "Áudio"]);
        // The section headers are painted, not clickable.
        let (_, text) = overlay(&s, rect);
        assert!(text.iter().any(|c| c.text.as_str() == "Áudio"));
        // The group spans its header and its options: click the header,
        // at the group's top.
        let header = groups[1].bounds;
        click_at(
            &mut s,
            rect,
            LayoutRect::new(header.x, header.y, header.width, 8.0),
        );
        assert!(s.is_open(), "a click on a section chooses nothing");
        assert_eq!(s.selected_index(), Some(2));
        Ok(())
    }

    #[test]
    fn the_list_is_a_listbox_the_combobox_controls() -> Result<(), String> {
        let mut s = select();
        let rect = placed(&mut s)?;
        s.handle_event(&key(DOWN), rect);
        overlay(&s, rect);
        let listbox = nodes(&s, rect, AccessibilityRole::ListBox);
        let listbox = listbox.first().ok_or("a ListBox node")?;
        assert!(!listbox.multiselectable);
        let combo = s.accessibility_node(rect).ok_or("combobox")?;
        assert_eq!(combo.controls, vec![listbox.id]);
        assert!(combo.has_popup.is_some());
        let open = A11yQuery::of_widget(&s, rect);
        open.assert_tree_valid()?;
        // The tree nests: the combobox owns the list box, which holds the
        // options (UIA and NVDA count its items).
        let options: Vec<_> = nodes(&s, rect, AccessibilityRole::ListBoxOption)
            .iter()
            .map(|n| n.id)
            .collect();
        assert_eq!(children(&open, s.id), vec![listbox.id]);
        assert_eq!(children(&open, listbox.id), options);
        assert_eq!(options.len(), 3, "it holds the options");
        Ok(())
    }

    /// The children of `id` in the semantic tree, in order.
    fn children(
        q: &A11yQuery,
        id: iron_engine_ui::core::widget::WidgetId,
    ) -> Vec<iron_engine_ui::core::widget::WidgetId> {
        q.tree.children.get(&id).cloned().unwrap_or_default()
    }

    #[test]
    fn sections_are_groups_inside_the_listbox_holding_their_options() -> Result<(), String> {
        let mut s = sectioned();
        let rect = placed(&mut s)?;
        s.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        s.handle_event(&key(DOWN), rect);
        overlay(&s, rect);
        let q = A11yQuery::of_widget(&s, rect);
        q.assert_tree_valid()?;
        let listbox = q.by_role(AccessibilityRole::ListBox)[0].id;
        let groups = q.by_role(AccessibilityRole::Group);
        let (video, audio) = (groups[0].id, groups[1].id);
        assert_eq!(children(&q, s.id), vec![listbox]);
        assert_eq!(children(&q, listbox), vec![video, audio]);
        let label = |id| q.tree.nodes.get(&id).and_then(|n| n.label.clone());
        let video_options: Vec<_> = children(&q, video).into_iter().map(label).collect();
        assert_eq!(video_options, [Some("MP4".into()), Some("WebM".into())]);
        let audio_options: Vec<_> = children(&q, audio).into_iter().map(label).collect();
        assert_eq!(audio_options, [Some("WAV".into())]);
        // The group spans its header and its options.
        let video_box = groups[0].bounds;
        let webm = q.by_label("WebM").ok_or("WebM")?.bounds;
        assert!(video_box.y + video_box.height >= webm.y + webm.height - 0.01);
        // The active descendant lies inside the list box.
        let combo = q.by_role(AccessibilityRole::ComboBox)[0];
        let active = combo.active_descendant.ok_or("an active option")?;
        assert!(children(&q, video).contains(&active));
        Ok(())
    }

    #[test]
    fn a_section_scrolled_past_its_header_still_groups_its_options() -> Result<(), String> {
        let items: Vec<SelectItem> = std::iter::once(SelectItem::section("Early"))
            .chain((0..40).map(|n| format!("Early {n}").into()))
            .chain(std::iter::once(SelectItem::section("Late")))
            .chain((0..40).map(|n| format!("Late {n}").into()))
            .collect();
        let mut s = Md3Select::new("Item", items);
        let rect = placed(&mut s)?;
        s.handle_event(&key(DOWN), rect);
        s.handle_event(&key(35), rect);
        overlay(&s, rect);
        let q = A11yQuery::of_widget(&s, rect);
        q.assert_tree_valid()?;
        let groups = q.by_role(AccessibilityRole::Group);
        assert_eq!(
            labels(&groups.iter().map(|g| (*g).clone()).collect::<Vec<_>>()),
            ["Late"]
        );
        let late = children(&q, groups[0].id);
        let options = q.by_role(AccessibilityRole::ListBoxOption);
        assert!(!options.is_empty());
        assert!(
            options.iter().all(|o| late.contains(&o.id)),
            "every shown option sits in its group"
        );
        Ok(())
    }

    #[test]
    fn a_bound_selection_follows_the_signal_and_a_commit_writes_it() -> Result<(), String> {
        let city = Signal::new(Some(1_usize));
        let mut s = select().with_selected(city);
        assert_eq!(s.selected_index(), Some(1), "the initial value");
        let rect = placed(&mut s)?;
        city.set(Some(2));
        s.tick(0.016);
        assert_eq!(s.selected_index(), Some(2), "the signal moves the select");
        city.set(None);
        s.tick(0.016);
        assert_eq!(s.selected_index(), None);
        // A user commit writes the signal.
        s.handle_event(&key(DOWN), rect);
        s.handle_event(&key(DOWN), rect);
        s.handle_event(&key(ENTER), rect);
        assert_eq!(s.selected_index(), Some(1));
        assert_eq!(city.get(), Some(1), "two-way");
        // A programmatic change does not.
        s.set_selected_index(Some(0)).map_err(|e| e.to_string())?;
        assert_eq!(city.get(), Some(1));
        Ok(())
    }

    #[test]
    fn a_bound_index_waits_for_the_options() -> Result<(), String> {
        let city = Signal::new(Some(2_usize));
        let mut s = Md3Select::new("Cidade", Vec::<String>::new()).with_selected(city);
        assert_eq!(s.selected_index(), None, "nothing to select yet");
        s.set_options(["Lisboa", "Porto", "Faro"]);
        assert_eq!(s.selected_index(), Some(2));
        Ok(())
    }

    fn many() -> Md3Select {
        Md3Select::new("Cidades", ["Lisboa", "Porto", "Faro"]).with_multiple(true)
    }

    #[test]
    fn multiple_toggles_and_keeps_the_list_open() -> Result<(), String> {
        let log = Rc::new(RefCell::new(Vec::<Vec<usize>>::new()));
        let sink = log.clone();
        let chosen = Signal::new(Vec::<usize>::new());
        let mut s = many()
            .with_selected_indices(chosen)
            .with_on_change(move |selected| sink.borrow_mut().push(selected.to_vec()));
        let rect = placed(&mut s)?;
        s.handle_event(&key(DOWN), rect);
        s.handle_event(&key(ENTER), rect);
        assert!(s.is_open(), "a toggle keeps the list open");
        s.handle_event(&key(DOWN), rect);
        s.handle_event(&key(ENTER), rect);
        assert_eq!(s.selected_indices(), vec![0, 1]);
        assert_eq!(chosen.get(), vec![0, 1], "two-way");
        overlay(&s, rect);
        // A click toggles too.
        let options = nodes(&s, rect, AccessibilityRole::ListBoxOption);
        click_at(&mut s, rect, options[0].bounds);
        assert!(s.is_open());
        assert_eq!(s.selected_indices(), vec![1]);
        assert_eq!(*log.borrow(), vec![vec![0], vec![0, 1], vec![1]]);
        // Checkboxes: one checked row, two blank ones.
        let (_, text) = overlay(&s, rect);
        let boxes = |path| text.iter().filter(|c| c.icon_path == Some(path)).count();
        assert_eq!(boxes(md3_icons::Md3IconPaths::CHECK_BOX), 1);
        assert_eq!(boxes(md3_icons::Md3IconPaths::CHECK_BOX_OUTLINE_BLANK), 2);
        // Escape closes and keeps the selection.
        s.handle_event(&key(ESCAPE), rect);
        assert!(!s.is_open());
        assert_eq!(s.selected_indices(), vec![1]);
        Ok(())
    }

    #[test]
    fn multiple_accessibility_marks_the_listbox_and_selected_options() -> Result<(), String> {
        let mut s = many();
        s.set_selected_indices(&[2, 0]).map_err(|e| e.to_string())?;
        let rect = placed(&mut s)?;
        let combo = s.accessibility_node(rect).ok_or("combobox")?;
        assert_eq!(combo.value.as_deref(), Some("Lisboa, Faro"));
        s.handle_event(&key(DOWN), rect);
        overlay(&s, rect);
        let listbox = nodes(&s, rect, AccessibilityRole::ListBox);
        assert!(listbox.first().ok_or("ListBox")?.multiselectable);
        let selected: Vec<_> = nodes(&s, rect, AccessibilityRole::ListBoxOption)
            .iter()
            .map(|n| n.selected)
            .collect();
        assert_eq!(selected, [Some(true), Some(false), Some(true)]);
        Ok(())
    }

    #[test]
    fn multiple_header_joins_the_labels_or_counts_them() -> Result<(), String> {
        let mut s = many();
        s.set_selected_indices(&[0, 2]).map_err(|e| e.to_string())?;
        let rect = std_layout(&mut s, 400.0)?;
        assert_eq!(header_text(&s, rect), "Cidades: Lisboa, Faro");
        let mut long = Md3Select::new(
            "Cidades",
            ["Lisboa Oriente", "Porto Campanhã", "Faro Aeroporto"],
        )
        .with_multiple(true);
        long.set_selected_indices(&[0, 1, 2])
            .map_err(|e| e.to_string())?;
        let rect = std_layout(&mut long, 240.0)?;
        assert_eq!(header_text(&long, rect), "Cidades: 3 selected");
        assert_eq!(
            long.accessibility_node(rect)
                .and_then(|n| n.value)
                .as_deref(),
            Some("Lisboa Oriente, Porto Campanhã, Faro Aeroporto"),
            "the reader hears every label"
        );
        Ok(())
    }

    fn filtered() -> Md3Select {
        Md3Select::new("Cidade", ["Lisboa", "Porto", "Portimão", "Faro"]).with_filter(true)
    }

    #[test]
    fn the_filter_narrows_marks_and_commits() -> Result<(), String> {
        let mut s = filtered();
        let rect = placed(&mut s)?;
        s.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        s.handle_event(&key(DOWN), rect);
        assert!(s.ime_caret_area(rect).is_some(), "the field takes text");
        s.handle_event(&text("POR"), rect);
        assert_eq!(s.filter_query(), "POR");
        overlay(&s, rect);
        let options = nodes(&s, rect, AccessibilityRole::ListBoxOption);
        assert_eq!(labels(&options), ["Porto", "Portimão"], "case-insensitive");
        assert_eq!(s.highlighted_index(), Some(1), "the first match");
        // The focus stays on the combobox, which carries the typed text
        // as its value (the APG editable combobox); no field of its own.
        assert!(nodes(&s, rect, AccessibilityRole::TextField).is_empty());
        let combo = s.accessibility_node(rect).ok_or("combobox")?;
        assert_eq!(combo.value.as_deref(), Some("POR"));
        assert!(combo.is_focused);
        // The matches are marked with the search highlight.
        let mark = ThemeManager::default()
            .scheme()
            .tertiary_container
            .to_linear_f32_rgba();
        let (prims, _) = overlay(&s, rect);
        assert_eq!(prims.iter().filter(|p| p.bg_color == mark).count(), 2);
        // Down moves over the matches; Enter commits, closes and clears.
        s.handle_event(&key(DOWN), rect);
        assert_eq!(s.highlighted_index(), Some(2));
        s.handle_event(&key(ENTER), rect);
        assert_eq!(s.selected_text(), Some("Portimão"));
        assert!(!s.is_open());
        assert_eq!(s.filter_query(), "");
        Ok(())
    }

    #[test]
    fn the_filter_announces_the_result_count_politely() -> Result<(), String> {
        use iron_engine_ui::core::accessibility::{take_announcements, AccessibleLive};
        let mut s = filtered();
        let rect = placed(&mut s)?;
        s.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        s.handle_event(&key(DOWN), rect);
        let _ = take_announcements();
        let typed = |s: &mut Md3Select, t: &str| {
            s.handle_event(&text(t), rect);
            take_announcements()
                .into_iter()
                .map(|a| (a.text, a.live))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            typed(&mut s, "P"),
            [("2 results".to_owned(), AccessibleLive::Polite)]
        );
        assert!(
            typed(&mut s, "o").is_empty(),
            "the same count is not repeated"
        );
        assert_eq!(
            typed(&mut s, "rti"),
            [("1 result".to_owned(), AccessibleLive::Polite)]
        );
        assert_eq!(
            typed(&mut s, "x"),
            [("No results".to_owned(), AccessibleLive::Polite)]
        );
        assert_eq!(
            s.accessibility_node(rect).and_then(|n| n.value),
            Some("Portix".to_owned())
        );
        // Closed, the value is the selection again.
        s.handle_event(&key(ESCAPE), rect);
        assert_eq!(
            s.accessibility_node(rect).and_then(|n| n.value),
            Some("No selection".to_owned())
        );
        Ok(())
    }

    #[test]
    fn the_filter_shows_no_results_and_backspace_brings_them_back() -> Result<(), String> {
        let mut s = filtered();
        let rect = placed(&mut s)?;
        // Typing on the closed select opens it into the filter.
        s.handle_event(&text("x"), rect);
        assert!(s.is_open());
        s.handle_event(&text("yz"), rect);
        overlay(&s, rect);
        assert!(nodes(&s, rect, AccessibilityRole::ListBoxOption).is_empty());
        let empty = nodes(&s, rect, AccessibilityRole::StaticText);
        assert_eq!(labels(&empty), ["No results"]);
        let (_, text_cmds) = overlay(&s, rect);
        assert!(text_cmds.iter().any(|c| c.text.as_str() == "No results"));
        assert_eq!(s.highlighted_index(), None);
        s.handle_event(&key(ENTER), rect);
        assert!(s.is_open(), "Enter with nothing to choose does nothing");
        for _ in 0..3 {
            s.handle_event(&key(8), rect);
        }
        overlay(&s, rect);
        assert_eq!(nodes(&s, rect, AccessibilityRole::ListBoxOption).len(), 4);
        // Space types into the field instead of confirming.
        s.handle_event(&key(32), rect);
        assert!(s.is_open());
        assert_eq!(s.selected_index(), None);
        Ok(())
    }

    #[test]
    fn typing_jumps_to_the_next_option_with_that_start() -> Result<(), String> {
        let mut s = Md3Select::new("Cidade", ["Lisboa", "Porto", "Paris", "Faro"]);
        let rect = placed(&mut s)?;
        s.handle_event(&text("p"), rect);
        assert!(s.is_open(), "typing opens the list");
        assert_eq!(s.highlighted_index(), Some(1));
        s.handle_event(&text("p"), rect);
        assert_eq!(s.highlighted_index(), Some(2), "a repeated letter cycles");
        s.handle_event(&text("p"), rect);
        assert_eq!(s.highlighted_index(), Some(1));
        assert_eq!(s.selected_index(), None, "type-ahead only highlights");
        Ok(())
    }

    #[test]
    fn disabled_options_are_skipped_not_chosen_and_painted_disabled() -> Result<(), String> {
        let picked = Rc::new(Cell::new(0_u32));
        let count = picked.clone();
        let mut s = Md3Select::new(
            "Cidade",
            [
                SelectOption::new("Lisboa"),
                SelectOption::new("Porto").with_disabled(true),
                SelectOption::new("Faro"),
            ],
        )
        .with_on_change(move |_| count.set(count.get() + 1));
        let rect = placed(&mut s)?;
        s.handle_event(&key(DOWN), rect);
        assert_eq!(s.highlighted_index(), Some(0));
        s.handle_event(&key(DOWN), rect);
        assert_eq!(
            s.highlighted_index(),
            Some(2),
            "Down skips the disabled option"
        );
        s.handle_event(&key(UP), rect);
        assert_eq!(s.highlighted_index(), Some(0));
        overlay(&s, rect);
        let options = nodes(&s, rect, AccessibilityRole::ListBoxOption);
        assert_eq!(
            options.iter().map(|n| n.is_disabled).collect::<Vec<_>>(),
            [false, true, false]
        );
        click_at(&mut s, rect, options[1].bounds);
        assert!(s.is_open(), "a click on a disabled option does nothing");
        let mut activate = DomEvent::new(DomEventKind::AccessibilityItem {
            target: options[1].id,
            activate: true,
        });
        activate.client_x = 0.0;
        s.handle_event(&activate, rect);
        assert_eq!(s.selected_index(), None);
        assert_eq!(picked.get(), 0);
        let (_, text_cmds) = overlay(&s, rect);
        let alpha = |label: &str| {
            text_cmds
                .iter()
                .find(|c| c.text.as_str() == label)
                .map(|c| c.color[3])
        };
        let (enabled, disabled) = (
            alpha("Lisboa").ok_or("Lisboa")?,
            alpha("Porto").ok_or("Porto")?,
        );
        assert!(disabled < enabled * 0.5, "{disabled} vs {enabled}");
        Ok(())
    }

    #[test]
    fn a_thousand_options_paint_only_the_visible_rows() -> Result<(), String> {
        let mut s = Md3Select::new("Item", (0..1000).map(|n| format!("Item {n}")));
        let rect = placed(&mut s)?;
        s.handle_event(&key(DOWN), rect);
        let (prims, text_cmds) = overlay(&s, rect);
        let rows = nodes(&s, rect, AccessibilityRole::ListBoxOption);
        assert!(!rows.is_empty() && rows.len() < 30, "{} rows", rows.len());
        assert!(text_cmds.len() < 30, "{} texts", text_cmds.len());
        assert!(prims.len() < 30, "{} primitives", prims.len());
        assert_eq!(rows[0].set_size, Some(1000), "the position counts them all");
        // The end is reachable, and a click there chooses it.
        s.handle_event(&key(35), rect);
        overlay(&s, rect);
        assert_eq!(s.highlighted_index(), Some(999));
        let last = s.option_id(999).ok_or("id")?;
        let node = nodes(&s, rect, AccessibilityRole::ListBoxOption)
            .into_iter()
            .find(|n| n.id == last)
            .ok_or("the last option shows")?;
        assert!(node.bounds.y + node.bounds.height <= WINDOW.height);
        click_at(&mut s, rect, node.bounds);
        assert_eq!(s.selected_index(), Some(999));
        Ok(())
    }
}
