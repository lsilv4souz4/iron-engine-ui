//! Declarative hot reload: screen and theme in JSON, reloaded on save.
//!
//! Run (reloading is only active in debug builds):
//!
//! ```text
//! cargo run -p iron-engine-ui --example hot_reload_declarative --features declarative
//! ```
//!
//! With the window open, edit `examples/hot_reload/screen.json` (texts, fields,
//! sliders, ids and scrolling) or `examples/hot_reload/theme.json` (seed,
//! variant, dark mode) and save the file. The screen is rebuilt keeping
//! the values of the bound fields (`name`, `active`, `volume`), the scroll
//! position and the focus of nodes whose `id` still exists. Invalid JSON
//! keeps the previous screen and the message shows up in the terminal.

use iron_engine_ui::declarative::{load, load_theme_str, watch, watch_theme, Format, Session};
use std::error::Error;
use std::path::Path;

const SCREEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/hot_reload/screen.json"
);
const THEME: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/hot_reload/theme.json"
);

fn main() -> Result<(), Box<dyn Error>> {
    let session = Session::new(load(Path::new(SCREEN))?);
    let theme_text = std::fs::read_to_string(THEME)?;
    session.set_theme(load_theme_str(&theme_text, Format::Json)?)?;

    let app = session.app(480, 640);
    // The observers stay alive until the end of `run`: when dropped,
    // they stop reloading.
    let _screen = watch(&session, SCREEN);
    let _theme = watch_theme(&session, THEME);
    app.run()
}
