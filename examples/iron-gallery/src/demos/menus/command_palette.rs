//! Command palette with about 200 sample commands, a button to open it (or
//! Ctrl+K and Ctrl+Shift+P) and a status line with the last command run.

// The catalog entry is added when the page is wired into the gallery.

use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use iron_engine_ui::core::keyboard::{KeyChord, KeyCode};
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::command_palette::{Command, CommandRegistry, Md3CommandPalette};

const SECTIONS: [(&str, &[&str]); 8] = [
    (
        "File",
        &[
            "New file",
            "Open file",
            "Save",
            "Save as",
            "Save all",
            "Close editor",
            "Close all",
            "Reopen closed",
            "Export PDF",
            "Print",
        ],
    ),
    (
        "Edit",
        &[
            "Undo",
            "Redo",
            "Cut",
            "Copy",
            "Paste",
            "Find",
            "Replace",
            "Select all",
            "Duplicate line",
            "Comment line",
        ],
    ),
    (
        "Display",
        &[
            "Zoom in",
            "Zoom out",
            "Actual size",
            "Full screen",
            "Toggle sidebar",
            "Toggle terminal",
            "Toggle minimap",
            "Zen mode",
            "Split right",
            "Split down",
        ],
    ),
    (
        "Go",
        &[
            "Go to file",
            "Go to line",
            "Go to symbol",
            "Go to definition",
            "Back",
            "Forward",
            "Next error",
            "Previous error",
            "Next change",
            "Previous change",
        ],
    ),
    (
        "Run",
        &[
            "Start debugging",
            "Run without debugging",
            "Stop",
            "Restart",
            "Step over",
            "Step into",
            "Step out",
            "Toggle breakpoint",
            "Run tests",
            "Run task",
        ],
    ),
    (
        "Git",
        &[
            "Commit",
            "Push",
            "Pull",
            "Fetch",
            "Create branch",
            "Switch branch",
            "Merge",
            "Rebase",
            "Discard changes",
            "View history",
        ],
    ),
    (
        "Theme",
        &[
            "Light theme",
            "Dark theme",
            "High contrast",
            "Accent color",
            "Compact density",
            "Comfortable density",
            "Larger font",
            "Smaller font",
            "Reduce motion",
            "Reset theme",
        ],
    ),
    (
        "Help",
        &[
            "Documentation",
            "Keyboard shortcuts",
            "Release notes",
            "Report issue",
            "About",
            "Check for updates",
            "Show logs",
            "Open data folder",
            "Tips and tricks",
            "Welcome",
        ],
    ),
];

/// Text of the status line after a command ran.
fn last_command(label: &str) -> String {
    if is_pt() {
        format!("Último comando: {label}")
    } else {
        format!("Last command: {label}")
    }
}

/// Demo page of the command palette.
pub fn command_palette_demo() -> Box<dyn Widget> {
    let status = Signal::new(tr("No command run").to_string());
    let registry = CommandRegistry::new();
    let shortcuts = [
        ("Save", KeyChord::new(KeyCode::S).ctrl()),
        ("Open file", KeyChord::new(KeyCode::O).ctrl()),
        ("Find", KeyChord::new(KeyCode::F).ctrl()),
        ("Undo", KeyChord::new(KeyCode::Z).ctrl().shift().alt()),
        ("Full screen", KeyChord::new(KeyCode::F11)),
        ("Start debugging", KeyChord::new(KeyCode::F5)),
    ];
    let mut count = 0;
    // 8 sections × 10 titles × 2 variants + extras ≈ 200 commands.
    for (section, titles) in SECTIONS {
        for (variant, suffix) in ["", " (workspace)"].iter().enumerate() {
            for title in titles.iter() {
                let shown = tr(title);
                let suffix = if suffix.is_empty() { "" } else { tr(suffix) };
                let full = format!("{shown}{suffix}");
                let id = format!("{}.{}.{variant}", section.to_lowercase(), count);
                let log = status;
                let label = full.clone();
                let mut command = Command::new(id, full)
                    .with_section(tr(section))
                    .with_keywords([tr(section).to_lowercase()])
                    .with_on_run(move || log.set(last_command(&label)));
                if variant == 0 {
                    if let Some((_, chord)) = shortcuts.iter().find(|(t, _)| t == title) {
                        command = command.with_shortcut(*chord);
                    }
                }
                if *title == "Merge" && variant == 1 {
                    command = command.with_enabled(false);
                }
                let _ = registry.register(command);
                count += 1;
            }
        }
    }
    for i in 1..=40 {
        let log = status;
        let label = if is_pt() {
            format!("Abrir recente: projeto-{i:02}")
        } else {
            format!("Open recent: project-{i:02}")
        };
        let text = label.clone();
        let _ = registry.register(
            Command::new(format!("recent.{i}"), label)
                .with_section(tr("Recent from disk"))
                .with_on_run(move || log.set(last_command(&text))),
        );
    }

    let mut page = page();
    page.style.flex_shrink = 0.0;
    let total = registry.len();
    page.add_child(Md3Text::new(if is_pt() {
        format!(
            "Paleta de comandos: {total} comandos. Ctrl+K ou Ctrl+Shift+P abre; digite para filtrar (busca difusa: \"abr arq\"), setas, PageUp/PageDown e Home/End movem, Enter executa, Esc fecha. Com a paleta fechada, os atalhos dos comandos (Ctrl+S, F5...) executam direto."
        )
    } else {
        format!(
            "Command palette: {total} commands. Ctrl+K or Ctrl+Shift+P opens it; type to filter (fuzzy search: \"op fi\"), arrows, PageUp/PageDown and Home/End move, Enter runs, Esc closes. With the palette closed, command shortcuts (Ctrl+S, F5...) run directly."
        )
    }));
    let opener = FlexContainer::col();
    let palette = Md3CommandPalette::new(opener, registry);
    let controller = palette.controller().clone();
    page.add_child(
        Md3Button::new(tr("Open palette (Ctrl+K)"), ButtonVariant::Filled)
            .with_on_click(move || controller.open()),
    );
    page.add_child(Md3Text::new(status));
    // The palette wraps the page so its scrim covers it.
    let mut palette = palette;
    if let Some(base) = palette.children_mut().first_mut() {
        *base = Box::new(page);
    }
    Box::new(palette)
}
