//! Password field with strength meter (`Md3PasswordField`). The value does not leave the
//! accessibility tree, the meter changes on every key, the button shows the
//! text and the meter respects reduced motion.

use crate::support;
use crate::support::widgets::focus;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::{TextDrawCommand, Widget};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{default_strength, Md3PasswordField, Strength};

const SECRET: &str = "Segredo-Forte1!";

fn type_keys(w: &mut dyn Widget, r: LayoutRect, text: &str) {
    for ch in text.chars() {
        KeyDsl::send(w, r, &KeyDsl::type_text(&ch.to_string()));
    }
}

fn meter_value(w: &dyn Widget, r: LayoutRect) -> Option<String> {
    let q = A11yQuery::of_widget(w, r);
    q.by_role(AccessibilityRole::Meter)
        .first()
        .and_then(|n| n.value.clone())
}

fn rendered_text(w: &dyn Widget, r: LayoutRect) -> Vec<String> {
    let theme = ThemeManager::default();
    let mut cmds: Vec<TextDrawCommand> = Vec::new();
    w.render_text(r, r, &theme, &mut cmds);
    cmds.iter().map(|c| c.text.as_str().to_owned()).collect()
}

fn instances(w: &dyn Widget, r: LayoutRect) -> Vec<GpuPrimitiveInstance> {
    let theme = ThemeManager::default();
    let mut out = Vec::new();
    w.render(r, r, &theme, &mut out);
    out
}

/// Sum of the widths of the fills with the primary strength color (strong
/// level): the animated part of the meter strip.
fn fill_total(w: &dyn Widget, r: LayoutRect) -> f32 {
    let primary = ThemeManager::default()
        .scheme()
        .primary
        .to_linear_f32_rgba();
    instances(w, r)
        .iter()
        // Segments: a 4 dp strip with a 2 dp radius (the caret and the focus have none).
        .filter(|i| i.bg_color == primary && i.bounds[3] == 4.0 && i.corner_radii[0] == 2.0)
        .map(|i| i.bounds[2])
        .sum()
}

#[test]
fn default_rule_table() {
    assert_eq!(default_strength(""), Strength::Empty);
    assert_eq!(default_strength("abc"), Strength::Weak);
    assert_eq!(default_strength("abcdefgh"), Strength::Weak);
    assert_eq!(default_strength("Abcdefgh"), Strength::Medium);
    assert_eq!(default_strength("abcdefg1!"), Strength::Medium);
    assert_eq!(default_strength("Abcdefg1"), Strength::Medium);
    assert_eq!(default_strength("Abcdefg1!"), Strength::Strong);
    assert_eq!(default_strength("ABCDEFG1!"), Strength::Medium);
}

#[test]
fn typed_value_never_appears_in_accessibility_tree() -> Result<(), String> {
    let mut f = Md3PasswordField::new("Senha");
    let r = std_layout(&mut f, 320.0)?;
    focus(&mut f, r);
    type_keys(&mut f, r, SECRET);
    assert_eq!(f.text(), SECRET);
    let q = A11yQuery::of_widget(&f, r);
    q.assert_tree_valid()?;
    let dump = format!("{:?}", q.tree.nodes.values().collect::<Vec<_>>());
    assert!(!dump.contains("Segredo"), "the typed text leaked: {dump}");
    assert!(!dump.contains("Forte1"), "the typed text leaked: {dump}");
    let field = q
        .by_role(AccessibilityRole::TextField)
        .first()
        .copied()
        .ok_or("text field")?;
    assert!(field.is_password);
    assert!(!field.value.clone().unwrap_or_default().contains('S'));
    Ok(())
}

#[test]
fn meter_changes_per_key() -> Result<(), String> {
    let mut f = Md3PasswordField::new("Senha");
    let r = std_layout(&mut f, 320.0)?;
    assert_eq!(meter_value(&f, r).as_deref(), Some("Strength: empty"));
    focus(&mut f, r);
    let typed = "Abcdefg1!";
    let mut seen = Vec::new();
    for ch in typed.chars() {
        KeyDsl::send(&mut f, r, &KeyDsl::type_text(&ch.to_string()));
        seen.push(f.strength());
    }
    assert_eq!(
        seen,
        vec![
            Strength::Weak,
            Strength::Weak,
            Strength::Weak,
            Strength::Weak,
            Strength::Weak,
            Strength::Weak,
            Strength::Weak,
            Strength::Medium,
            Strength::Strong,
        ]
    );
    assert_eq!(meter_value(&f, r).as_deref(), Some("Strength: strong"));
    // Deleting moves the meter back (Backspace key).
    f.handle_event(&key(BACKSPACE), r);
    assert_eq!(f.strength(), Strength::Medium);
    assert_eq!(meter_value(&f, r).as_deref(), Some("Strength: medium"));
    Ok(())
}

#[test]
fn custom_rule_and_meter_label_states() -> Result<(), String> {
    let mut f = Md3PasswordField::new("PIN").with_strength(|s| {
        if s.len() >= 4 {
            Strength::Strong
        } else if s.is_empty() {
            Strength::Empty
        } else {
            Strength::Weak
        }
    });
    let r = std_layout(&mut f, 320.0)?;
    focus(&mut f, r);
    type_keys(&mut f, r, "12");
    assert_eq!(meter_value(&f, r).as_deref(), Some("Strength: weak"));
    type_keys(&mut f, r, "34");
    assert_eq!(meter_value(&f, r).as_deref(), Some("Strength: strong"));
    let q = A11yQuery::of_widget(&f, r);
    let meter = q.by_role(AccessibilityRole::Meter);
    let node = meter.first().ok_or("meter")?;
    assert_eq!(node.label.as_deref(), Some("Password strength"));
    let range = node.range.ok_or("intervalo")?;
    assert_eq!((range.value, range.min, range.max), (3.0, 0.0, 3.0));
    Ok(())
}

#[test]
fn toggle_shows_and_hides_text() -> Result<(), String> {
    let mut f = Md3PasswordField::new("Senha");
    let r = std_layout(&mut f, 320.0)?;
    focus(&mut f, r);
    type_keys(&mut f, r, "Segredo");
    assert!(!f.is_showing_password());
    assert!(!rendered_text(&f, r).iter().any(|t| t.contains("Segredo")));
    let q = A11yQuery::of_widget(&f, r);
    assert!(q.by_label("Show password").is_some());
    assert!(f.toggle_visibility());
    assert!(f.is_showing_password());
    assert!(rendered_text(&f, r).iter().any(|t| t.contains("Segredo")));
    let q = A11yQuery::of_widget(&f, r);
    assert!(q.by_label("Hide password").is_some());
    // Showing neither copies nor changes the value.
    assert_eq!(f.text(), "Segredo");
    f.toggle_visibility();
    assert!(!rendered_text(&f, r).iter().any(|t| t.contains("Segredo")));
    Ok(())
}

#[test]
fn meter_spring_respects_reduced_motion() -> Result<(), String> {
    // Normal motion: the spring animates; the fill starts at zero, is
    // partial in one frame and settles on the target (three full segments).
    let mut normal = Md3PasswordField::new("Senha");
    let r = std_layout(&mut normal, 320.0)?;
    let full = r.width - 2.0 * 16.0 - 2.0 * 4.0;
    focus(&mut normal, r);
    type_keys(&mut normal, r, SECRET);
    assert_eq!(fill_total(&normal, r), 0.0, "the spring starts at zero");
    assert!(normal.tick(FRAME), "a mola se move");
    let partial = fill_total(&normal, r);
    assert!(
        partial > 0.0 && partial < full,
        "partial animation: {partial} of {full}"
    );
    settle(&mut normal).ok_or("assenta")?;
    assert!(
        (fill_total(&normal, r) - full).abs() < 0.01,
        "assenta no alvo"
    );

    // Reduced motion: the target applies at once and nothing moves.
    let mut calm = Md3PasswordField::new("Senha");
    calm.set_reduced_motion(true);
    let r = std_layout(&mut calm, 320.0)?;
    focus(&mut calm, r);
    type_keys(&mut calm, r, SECRET);
    assert!(
        (fill_total(&calm, r) - full).abs() < 0.01,
        "reduzido: alvo imediato"
    );
    assert!(!calm.tick(FRAME), "reduzido: nada em movimento");
    Ok(())
}

#[test]
fn callbacks_and_meter_accessibility_events() -> Result<(), String> {
    let changes = Rc::new(RefCell::new(Vec::<String>::new()));
    let submits = Rc::new(RefCell::new(0));
    let (c, s) = (changes.clone(), submits.clone());
    let mut f = Md3PasswordField::new("Senha")
        .with_on_change(move |t| c.borrow_mut().push(t.to_owned()))
        .with_on_submit(move |_| *s.borrow_mut() += 1);
    let r = std_layout(&mut f, 320.0)?;
    focus(&mut f, r);
    type_keys(&mut f, r, "ab");
    f.handle_event(&key(ENTER), r);
    assert_eq!(*changes.borrow(), vec!["a".to_owned(), "ab".to_owned()]);
    assert_eq!(*submits.borrow(), 1);
    // Assistive technology activates the show button through the virtual node.
    let q = A11yQuery::of_widget(&f, r);
    let button = q.by_label("Show password").ok_or("button")?;
    let id = button.id;
    f.handle_event(
        &DomEvent::new(DomEventKind::AccessibilityItem {
            target: id,
            activate: true,
        }),
        r,
    );
    assert!(f.is_showing_password());
    Ok(())
}

#[test]
fn matrix_states_density_and_text_scale() -> Result<(), String> {
    let states: Vec<(&str, &str, bool)> = vec![
        ("empty", "", false),
        ("fraca", "abc", false),
        ("media", "Abcdefg1", false),
        ("forte", SECRET, false),
        ("mostrar", SECRET, true),
    ];
    for case in matrix() {
        for (name, value, shown) in &states {
            let mut f = Md3PasswordField::new("Senha")
                .with_value(String::from(*value))
                .with_supporting_text("Apoio");
            if *shown {
                f.toggle_visibility();
            }
            let r = layout(&mut f, 320.0, case.metrics)?;
            assert_idle(&mut f, r).map_err(|e| {
                format!(
                    "{name} em {:?} escala {}: {e}",
                    case.density, case.text_scale
                )
            })?;
            let q = A11yQuery::of_widget(&f, r);
            q.assert_tree_valid()?;
        }
    }
    Ok(())
}
