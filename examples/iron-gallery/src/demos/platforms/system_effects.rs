//! "System effects" page: the window background made by the system, content
//! under the system bars and the light that follows the device. Each system
//! shows only the controls it answers to.
use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::section;
use iron_engine_ui::core::conductor::{current_main_handle, MainContext};
use iron_engine_ui::platform::{KeyValueStorage, OsFamily, WindowMaterial};
use iron_engine_ui::prelude::*;
use std::cell::Cell;
use std::sync::Arc;

pub const PAGE: Page = Page::new(
    "system_effects",
    build,
    GallerySection::Foundations,
    "Shape and surface",
    "System effects",
    "Window background of the system, content under the system bars and light that follows the device.",
    "let app = WinitApp::new(\"App\", 1280, 800)\n    .with_window_material(WindowMaterial::Wallpaper)  // Windows 11, macOS\n    .with_content_under_system_bars(true)             // Android, iOS\n    .with_light_from_motion(true);                    // Android, iOS\n// While the app runs, in a job:\nctx.set_content_under_system_bars(false);\nctx.set_light_from_motion(false);",
);

/// The choices, with the name each one is saved by.
const MATERIALS: [(&str, &str, WindowMaterial); 4] = [
    ("solid", "Solid", WindowMaterial::Solid),
    ("wallpaper", "Wallpaper", WindowMaterial::Wallpaper),
    (
        "wallpaper-strong",
        "Strong",
        WindowMaterial::WallpaperStrong,
    ),
    ("blurred", "Blurred", WindowMaterial::Blurred),
];
const KEY: &str = "window-material";

thread_local! {
    static UNDER_BARS: Cell<bool> = const { Cell::new(false) };
    static LIGHT: Cell<bool> = const { Cell::new(false) };
}

/// Whether the page turned on content under the system bars: the gallery's
/// own bars then keep their buttons clear of them.
pub fn content_under_bars() -> bool {
    UNDER_BARS.get()
}

#[cfg(test)]
pub(crate) fn set_content_under_bars(on: bool) {
    UNDER_BARS.set(on);
}

/// The window material called `name` (`--window-material=`).
pub fn material_named(name: &str) -> Option<WindowMaterial> {
    MATERIALS
        .iter()
        .find_map(|(saved, _, material)| (*saved == name).then_some(*material))
}

fn storage() -> Option<Arc<dyn KeyValueStorage>> {
    iron_engine_ui::platform::shared()
        .storage
        .open("iron-gallery")
        .ok()
}

/// The window material chosen in an earlier run.
pub fn saved_material() -> WindowMaterial {
    storage()
        .and_then(|storage| storage.read(KEY).ok().flatten())
        .and_then(|name| material_named(std::str::from_utf8(&name).ok()?))
        .unwrap_or_default()
}

fn window_background() -> FlexContainer {
    let chosen = saved_material();
    let index = MATERIALS.iter().position(|(.., m)| *m == chosen);
    let group = Md3SegmentedButton::new(
        tr("Window background"),
        MATERIALS
            .map(|(_, label, _)| SegmentedButtonSegment::new(tr(label)))
            .into(),
        SegmentedButtonMode::Single,
    );
    let mut view = FlexContainer::col();
    match group {
        Ok(group) => view.add_child(
            group
                .with_selected_indices(vec![index.unwrap_or(0)])
                .with_on_change(|picked| {
                    let choice = picked.first().and_then(|index| MATERIALS.get(*index));
                    if let (Some((name, ..)), Some(storage)) = (choice, storage()) {
                        if let Err(error) = storage.write(KEY, name.as_bytes()) {
                            eprintln!("[iron-gallery] window background not saved: {error}");
                        }
                    }
                }),
        ),
        Err(error) => view.add_child(Md3Text::new(error.to_string())),
    }
    view
}

/// A switch that changes the host and is remembered while the app runs.
fn host_switch(
    label: &'static str,
    state: &'static std::thread::LocalKey<Cell<bool>>,
    apply: fn(&mut dyn MainContext, bool),
) -> Md3Switch {
    Md3Switch::new(state.get())
        .with_label(tr(label))
        .with_on_change(move |on| {
            state.set(on);
            if let Some(handle) = current_main_handle() {
                let _ = handle.post(move |ctx| apply(ctx, on));
            }
        })
}

fn page_for(family: OsFamily) -> FlexContainer {
    let mut col = page();
    match family {
        OsFamily::Windows | OsFamily::MacOs => col.add_child(section(
            tr("Window background"),
            tr("The system paints the background of the window: a tint of your wallpaper, or a blur of what is behind. Windows 11 22H2 or later, and macOS. The choice is saved and shows the next time the gallery opens."),
            window_background(),
        )),
        OsFamily::Android | OsFamily::Ios => {
            col.add_child(section(
                tr("Content under the system bars"),
                tr("The gallery goes to the edges of the screen. Its bars keep their buttons clear of the clock and of the gesture area."),
                host_switch("Content to the edges", &UNDER_BARS, |ctx, on| {
                    ctx.set_content_under_system_bars(on);
                }),
            ));
            col.add_child(section(
                tr("Light that follows the device"),
                tr("The light on the edges of glass stays still in the room while you tilt the device. Turn it on and open the Glass page."),
                host_switch("Light from motion", &LIGHT, |ctx, on| {
                    ctx.set_light_from_motion(on);
                }),
            ));
        }
        _ => col.add_child(Md3Text::new(tr(
            "This system offers none of these effects to apps: the window keeps the color of the theme.",
        ))),
    }
    col
}

fn build() -> Box<dyn Widget> {
    Box::new(page_for(iron_engine_ui::platform::detect_family()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn each_system_shows_the_controls_it_answers_to() {
        for (family, shown, hidden) in [
            (OsFamily::Windows, "Window background", "Light that follows"),
            (OsFamily::Android, "Light that follows", "Window background"),
            (OsFamily::Web, "This system offers", "Window background"),
        ] {
            let mut root: Box<dyn Widget> = Box::new(page_for(family));
            let mut frame = Frame::default();
            frame.draw(&mut root);
            let has = |text: &str| frame.text.iter().any(|t| t.text.contains(text));
            assert!(has(shown), "{family:?}");
            assert!(!has(hidden), "{family:?}");
        }
    }

    #[test]
    fn materials_are_found_by_the_name_they_are_saved_by() {
        for (name, _, material) in MATERIALS {
            assert_eq!(material_named(name), Some(material));
        }
        assert_eq!(material_named("other"), None);
    }
}
