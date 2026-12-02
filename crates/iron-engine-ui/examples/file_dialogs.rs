//! File and folder selection and "Show in Explorer" without freezing the
//! window. The dialogs run off the UI thread; the result comes back through a
//! `RemoteSignal` and the window text redraws itself.
//!
//! cargo run --release -p iron-engine-ui --example file_dialogs
use iron_engine_ui::prelude::*;
use iron_engine_ui::services::{FileDialogOptions, FileDialogService, FileFilter};
use iron_engine_ui::window::WinitApp;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

fn describe(paths: &[PathBuf]) -> String {
    if paths.is_empty() {
        return "Cancelado".to_owned();
    }
    let names: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
    format!("{} selecionado(s): {}", names.len(), names.join(" | "))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = WinitApp::new("File dialogs", 720, 420);
    let handle = app.main_handle();

    let status = Md3Text::new("Choose files, a folder, or show an item in Explorer.");
    // Escrita segura de qualquer thread: o host aplica na thread de UI.
    let shown = Arc::new(status.signal().remote(&handle));
    // Last chosen path, for "Show in Explorer".
    let last = Arc::new(Mutex::new(None::<PathBuf>));

    let open_files = {
        let shown = shown.clone();
        let last = last.clone();
        Md3Button::new("Abrir arquivos", ButtonVariant::Filled).with_on_click(move || {
            let options = FileDialogOptions::new("Escolher arquivos").with_filter(FileFilter::new(
                "Video and image",
                ["*.mp4", "*.mov", "*.png"],
            ));
            let (done, last_done) = (shown.clone(), last.clone());
            let started = FileDialogService::new().pick_files_async(options, move |result| {
                let text = match result {
                    Ok(paths) => {
                        if let (Some(first), Ok(mut slot)) = (paths.first(), last_done.lock()) {
                            *slot = Some(first.clone());
                        }
                        describe(&paths)
                    }
                    Err(error) => format!("Erro: {error}"),
                };
                let _ = done.set(text);
            });
            if let Err(error) = started {
                let _ = shown.set(format!("Erro: {error}"));
            }
        })
    };

    let choose_folder = {
        let shown = shown.clone();
        let last = last.clone();
        Md3Button::new("Escolher pasta", ButtonVariant::Tonal).with_on_click(move || {
            let options = FileDialogOptions::new("Escolher pasta");
            let (done, last_done) = (shown.clone(), last.clone());
            let started = FileDialogService::new().pick_folder_async(options, move |result| {
                let text = match result {
                    Ok(Some(folder)) => {
                        if let Ok(mut slot) = last_done.lock() {
                            *slot = Some(folder.clone());
                        }
                        format!("Pasta: {}", folder.display())
                    }
                    Ok(None) => "Cancelado".to_owned(),
                    Err(error) => format!("Erro: {error}"),
                };
                let _ = done.set(text);
            });
            if let Err(error) = started {
                let _ = shown.set(format!("Erro: {error}"));
            }
        })
    };

    let reveal = {
        let shown = shown.clone();
        let last = last.clone();
        Md3Button::new("Mostrar no Explorer", ButtonVariant::Outlined).with_on_click(move || {
            // With no previous choice, shows the program's current folder.
            let chosen = last.lock().ok().and_then(|slot| slot.clone());
            let target = chosen.or_else(|| std::env::current_dir().ok());
            let text = match target {
                None => "Nothing to show".to_owned(),
                Some(path) => match FileDialogService::new().reveal_in_file_manager(&path) {
                    Ok(()) => format!("Mostrado: {}", path.display()),
                    Err(error) => format!("Erro: {error}"),
                },
            };
            let _ = shown.set(text);
        })
    };

    let mut column = FlexContainer::col()
        .with_child(Md3Text::heading("File dialogs"))
        .with_child(open_files)
        .with_child(choose_folder)
        .with_child(reveal)
        .with_child(status);
    column.style = column.style.with_padding_all(24.).with_gap(16.);
    app.set_root(Md3ScrollView::new(column));
    app.run()
}
