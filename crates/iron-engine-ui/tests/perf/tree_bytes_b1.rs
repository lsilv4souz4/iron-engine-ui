//! Informative, asserts no limit: bytes per node of the accessibility
//! tree on a real screen, in the formats that exist today.
//!
//! * `inspect_tree` with `format` `"text"` is `Snapshot::to_text`, with
//!   `format` `"json"` it is `Snapshot::to_json` (both called as the server
//!   calls them, `iron-mcp/src/server.rs`, `inspect`).
//! * The MCP tree resource (`iron://ui/tree`) is `server::tree_json(..).to_text()`,
//!   printed too, because it is the JSON the plan's "126 bytes per node" counted.
//!
//! The only assertions: at least 50 nodes and non-empty output. The numbers
//! are printed with `--nocapture`; the test is run three times to show they
//! are stable.

use crate::support;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{CellValue, Column, Md3DataGrid, VecRowProvider};
use iron_host_winit::inspector::Snapshot;
use support::*;

const W: f32 = 720.0;
const H: f32 = 2400.0;

/// The settings page the widget matrix builds (`app/widget_matrix.rs`,
/// `settings_page_fixture`); copied because that helper is private to its file.
fn settings_page() -> Md3SettingsPage {
    use iron_engine_ui::core::graph::Signal;
    let advanced = SettingsSection::new("advanced", "Advanced").with_item(
        SettingItem::toggle("dev", "Developer mode", Signal::new(false)).with_default(false),
    );
    Md3SettingsPage::new(
        SettingsSchema::new()
            .with_section(
                SettingsSection::new("geral", "General")
                    .with_item(
                        SettingItem::toggle("wifi", "Wi-Fi", Signal::new(true))
                            .with_description("Connect to known networks")
                            .with_default(true),
                    )
                    .with_item(SettingItem::choice(
                        "tema",
                        "Theme",
                        ["Light", "Dark"],
                        Signal::new(0),
                    ))
                    .with_item(SettingItem::link("avancado", "Advanced", advanced)),
            )
            .with_section(
                SettingsSection::new("sobre", "About").with_item(SettingItem::text(
                    "nome",
                    "Name",
                    Signal::new("Iron".to_string()),
                )),
            ),
    )
}

/// A customer grid with a sorted header and twelve rows (`structure_snapshots.rs`
/// builds the same kind of grid; here the rows are longer so the screen is real).
fn customer_grid() -> Md3DataGrid {
    let columns = vec![
        Column::new("id", "Code").with_sortable(true),
        Column::new("nome", "Name").with_sortable(true),
        Column::new("valor", "Value").with_sortable(true),
    ];
    let names = [
        "Ana", "Bruno", "Carla", "Diego", "Elisa", "Fábio", "Gisela", "Heitor", "Iara", "João",
        "Karina", "Lucas",
    ];
    let rows = names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            vec![
                CellValue::Integer(i as i64 + 1),
                CellValue::Text((*name).into()),
                CellValue::Number(10.0 * (i as f64 + 1.0)),
            ]
        })
        .collect();
    let provider = VecRowProvider::new(["id", "nome", "valor"], rows);
    Md3DataGrid::new(columns, provider)
        .with_label("Customers")
        .with_height(480.0)
}

/// One screen: a card with the settings page, an account form and the grid.
fn screen() -> Box<dyn Widget> {
    let card = Md3Card::surface(iron_engine_ui::design::ColorRole::SurfaceContainerHigh)
        .with_style(
            iron_engine_ui::design::app_style::StyleOverride::NONE
                .radii(iron_engine_ui::design::tokens::CornerRadius4::all(8.0)),
        )
        .with_child(settings_page())
        .with_child(Md3Text::new("Account"))
        .with_child(Md3TextField::new("Name").with_value("Ana".to_string()))
        .with_child(Md3TextField::new("E-mail").with_value("ana@example.com".to_string()))
        .with_child(Md3Checkbox::new(CheckState::Checked).with_label("I accept the terms"))
        .with_child(Md3Checkbox::new(CheckState::Unchecked).with_label("Receive news"))
        .with_child(customer_grid())
        .with_child(Md3Button::new("Save", ButtonVariant::Filled))
        .with_child(Md3Button::new("Cancel", ButtonVariant::Outlined));
    Box::new(card)
}

fn report(format: &str, bytes: usize, nodes: usize) {
    println!(
        "{format}: bytes={bytes} nodes={nodes} bytes_per_node={:.1}",
        bytes as f64 / nodes as f64
    );
}

#[test]
fn b1_tree_bytes_per_node_on_a_real_screen() -> Result<(), String> {
    let mut root = screen();
    let frame = Frame::draw(&mut root, W, H);
    let tree = A11yQuery::of_frame(root.as_ref(), &frame).tree;

    let snapshot = Snapshot::capture(&tree);
    let nodes = snapshot.nodes.len();
    let json = snapshot.to_json();
    let text = snapshot.to_text();
    let resource = iron_engine_ui::mcp::server::tree_json(&tree).to_text();

    assert!(
        nodes >= 50,
        "the screen has {nodes} nodes; B.1 needs at least 50"
    );
    assert!(!json.is_empty(), "inspect_tree json is empty");
    assert!(!text.is_empty(), "inspect_tree text is empty");
    assert!(!resource.is_empty(), "tree resource is empty");

    println!(
        "screen: settings page + account form + customer grid in a card, {W}x{H} dp, {nodes} nodes"
    );
    report("inspect_tree json", json.len(), nodes);
    report("inspect_tree text", text.len(), nodes);
    report("tree resource (json, MCP)", resource.len(), nodes);
    Ok(())
}
