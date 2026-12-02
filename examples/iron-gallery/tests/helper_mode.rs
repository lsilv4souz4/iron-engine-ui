//! `iron-gallery --list-pages` is a helper mode: it prints the catalog
//! and exits, without opening a window or waiting for one.

#![cfg(not(target_arch = "wasm32"))]

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn list_pages_prints_the_catalog_and_exits_without_a_window() -> Result<(), String> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_iron-gallery"))
        .arg("--list-pages")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    // A gallery that opened its window would stay open: give it a bounded
    // time and stop it, so a regression fails instead of hanging the suite.
    let started = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if started.elapsed() > Duration::from_secs(30) => {
                let _ = child.kill();
                return Err("the helper mode did not exit (did it open the window?)".into());
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    assert!(status.success(), "exit status {status}");
    let text = String::from_utf8(output.stdout).map_err(|e| e.to_string())?;
    let ids: Vec<&str> = text
        .lines()
        .filter_map(|line| line.split('\t').next())
        .collect();
    assert!(ids.contains(&"buttons"), "{text}");
    assert!(ids.contains(&"inputs"), "{text}");
    assert!(
        text.lines().all(|line| line.split('\t').count() == 3),
        "id, category and title on every line"
    );
    assert_eq!(text, iron_gallery_lib::launch::page_list());
    Ok(())
}
