//! The label match was written twice (`find_by_label` in `server.rs`
//! and `matching` in `dev.rs`). These tests pin what both answered on edge
//! cases (case, spaces at the ends, accents, empty label, equal versus
//! contains) so the single match that replaced them can be compared.

#![allow(clippy::expect_used)]

use super::*;
use iron_engine_core::core::accessibility::AccessibilityRole as R;
use iron_engine_core::layout::engine::LayoutRect;

fn node(id: u64, role: R, label: Option<&str>) -> AccessibleNode {
    let node = AccessibleNode::new(WidgetId(id), role, LayoutRect::new(0.0, 0.0, 10.0, 10.0));
    match label {
        Some(label) => node.with_label(label),
        None => node,
    }
}

fn server() -> McpServer {
    let profile = SecurityProfile {
        mcp_allowed: true,
        ..SecurityProfile::default()
    };
    let config = McpConfig::from_profile(&profile).expect("profile allows mcp");
    let mut server = McpServer::new(config, AppHooks::default());
    let mut tree = AccessibilityTree::new();
    tree.insert_node(node(1, R::Window, Some("App")), None);
    for (id, role, label, disabled) in [
        (2, R::Button, Some("Save"), false),
        (3, R::Button, Some("save as"), false),
        (4, R::Button, Some("  Save "), false),
        (5, R::TextField, Some("Ação"), false),
        (6, R::TextField, Some("AÇÃO"), true),
        (7, R::Tab, Some("Acao"), false),
        (8, R::Button, None, false),
        (9, R::Button, Some(""), false),
        (10, R::StaticText, Some("Exporting 9%"), false),
        (11, R::StaticText, Some("9"), false),
        (12, R::Button, Some("Only"), false),
        (13, R::Button, Some("only twin"), true),
    ] {
        tree.insert_node(
            node(id, role, label)
                .with_focusable(true)
                .with_disabled(disabled),
            Some(WidgetId(1)),
        );
    }
    server.tree = Some(tree);
    server
}

const LABELS: &[&str] = &[
    "Save",
    "save",
    "  SAVE ",
    "sav",
    "",
    "  ",
    "Ação",
    "ação",
    "AÇÃO",
    "acao",
    "9",
    "Exporting",
    "only",
    "Only",
    "zzz",
];

/// What the match found, as ids: `[2, 4]`, with the tie-break the callers apply
/// (the only enabled, focusable one) written as `-> 2`.
fn describe(found: &[&AccessibleNode]) -> String {
    let ids: Vec<u64> = found.iter().map(|n| n.id.0).collect();
    let usable: Vec<&&AccessibleNode> = found
        .iter()
        .filter(|n| !n.is_disabled && (n.is_focusable || n.activates()))
        .collect();
    match (found.len(), usable.as_slice()) {
        (1, _) => format!("{ids:?}"),
        (0, _) => "[]".to_owned(),
        (_, [one]) => format!("{ids:?} -> {}", one.id.0),
        _ => format!("{ids:?}"),
    }
}

#[test]
fn the_label_match_answers_as_both_old_matchers_did() {
    let server = server();
    let mut table = String::new();
    for label in LABELS {
        let found = server
            .label_matches(None, Some(label), false, false)
            .expect("tree present");
        table.push_str(&format!("{label:?} => {}\n", describe(&found)));
    }
    // `label_exact` (the second old matcher with `exact_only`).
    for label in LABELS {
        let found = server
            .label_matches(None, Some(label), true, false)
            .expect("tree present");
        table.push_str(&format!("exact {label:?} => {}\n", describe(&found)));
    }
    eprintln!("{table}");
    assert_eq!(table, EXPECTED.trim_start_matches('\n'));
}

const EXPECTED: &str = r#"
"Save" => [2]
"save" => [2]
"  SAVE " => [2]
"sav" => [2, 3, 4]
"" => [8, 9]
"  " => [8, 9]
"Ação" => [5, 6] -> 5
"ação" => [5, 6] -> 5
"AÇÃO" => [5, 6] -> 5
"acao" => [7]
"9" => [11]
"Exporting" => [10]
"only" => [12]
"Only" => [12]
"zzz" => []
exact "Save" => [2]
exact "save" => [2]
exact "  SAVE " => [2]
exact "sav" => []
exact "" => [8, 9]
exact "  " => [8, 9]
exact "Ação" => [5, 6] -> 5
exact "ação" => [5, 6] -> 5
exact "AÇÃO" => [5, 6] -> 5
exact "acao" => [7]
exact "9" => [11]
exact "Exporting" => []
exact "only" => [12]
exact "Only" => [12]
exact "zzz" => []
"#;
