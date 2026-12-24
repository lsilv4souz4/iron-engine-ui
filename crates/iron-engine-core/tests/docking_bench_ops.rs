//! Micro-benchmark of the hot commands (tab click, panel drag).
//! Ignored by default. Usage:
//! `IRON_DOCK_BENCH_OUT=file cargo test --release -p iron-engine-core --test docking_bench_ops -- --ignored`
//! Each run appends lines `series\tsamples` in the format of
//! `iron-bench compare`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// Reads the repository's own files: nothing to run on wasm32.
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_core::docking::{DockCommand, DockZone, NodeIndex, PanelId, WorkspaceModel};
use iron_engine_core::time::Instant;
use std::io::Write;

/// 16 groups side by side, 16 tabs each (256 panels).
fn workspace() -> (WorkspaceModel, Vec<NodeIndex>) {
    let mut ws = WorkspaceModel::new();
    let mut groups = Vec::new();
    for g in 0..16 {
        let first = PanelId::new(format!("p{g}-0"));
        let zone = if g == 0 {
            DockZone::CenterTab
        } else {
            DockZone::OuterRight
        };
        ws.apply(DockCommand::DockPanel {
            source_panel: first.clone(),
            target_group: None,
            zone,
        })
        .unwrap();
        let gid = ws.find_panel_group(&first).unwrap().id;
        for t in 1..16 {
            ws.apply(DockCommand::DockPanel {
                source_panel: PanelId::new(format!("p{g}-{t}")),
                target_group: Some(gid),
                zone: DockZone::CenterTab,
            })
            .unwrap();
        }
        groups.push(gid);
    }
    (ws, groups)
}

fn sample(mut f: impl FnMut(), reps: usize) -> f64 {
    let t = Instant::now();
    for _ in 0..reps {
        f();
    }
    t.elapsed().as_secs_f64() * 1000.0 / reps as f64
}

#[test]
#[ignore = "measurement: run with --release -- --ignored --nocapture"]
fn bench_docking_ops() {
    let (ws, groups) = workspace();
    let panels = ws.all_panels();
    let mut select = Vec::new();
    let mut moves = Vec::new();
    for _ in 0..30 {
        let mut w = ws.clone();
        let mut i = 0usize;
        select.push(sample(
            || {
                let p = panels[(i * 37) % panels.len()].clone();
                i += 1;
                w.apply(DockCommand::SelectTab { panel: p }).unwrap();
            },
            2000,
        ));
        let mut w = ws.clone();
        let mut i = 0usize;
        moves.push(sample(
            || {
                let p = panels[(i * 53) % panels.len()].clone();
                let target = groups[(i * 7 + 3) % groups.len()];
                i += 1;
                let _ = w.apply(DockCommand::DockPanel {
                    source_panel: p,
                    target_group: Some(target),
                    zone: DockZone::CenterTab,
                });
            },
            300,
        ));
    }
    let line = |k: &str, v: &[f64]| {
        let vals: Vec<String> = v.iter().map(|x| format!("{x:.6}")).collect();
        format!("{k}\t{}\n", vals.join(" "))
    };
    let out = line("select_tab_ms", &select) + &line("dock_move_ms", &moves);
    print!("{out}");
    if let Ok(path) = std::env::var("IRON_DOCK_BENCH_OUT") {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        f.write_all(out.as_bytes()).unwrap();
    }
}
