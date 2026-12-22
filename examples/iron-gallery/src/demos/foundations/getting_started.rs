//! "Getting started": the smallest program that opens a window, for
//! whoever arrives at the gallery asking how to start. The code is the
//! repository's own `readme_quickstart` example, so it always compiles (a
//! copy in `assets/`; a test keeps the two equal).

use crate::catalog::GallerySection;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{code_view, column, copy_button, muted, section, GAP_PAGE};
use iron_engine_ui::core::Widget;
use iron_engine_ui::prelude::TypeRole;

const DEPENDENCY: &str = concat!(
    "[dependencies]\niron-engine-ui = \"",
    env!("CARGO_PKG_VERSION_MAJOR"),
    ".",
    env!("CARGO_PKG_VERSION_MINOR"),
    "\""
);
const PROGRAM: &str = include_str!("../../../assets/readme_quickstart.rs");
const RUN: &str = "cargo run -p iron-engine-ui --example readme_quickstart";

pub const PAGE: Page = Page::new(
    "getting_started",
    build_getting_started,
    GallerySection::Foundations,
    "Get started",
    "Getting started",
    "Dependency, minimal program and the command that opens the first window.",
    PROGRAM,
);

fn build_getting_started() -> Box<dyn Widget> {
    let mut col = column(GAP_PAGE);
    col.add_child(muted(
        tr(
            "Iron Engine UI is a Rust UI library: you describe the screen with widgets and \
            signals, and it draws on the GPU, on desktop and in the browser.",
        ),
        TypeRole::BodyLarge,
    ));
    col.add_child(section(
        tr("1. Add the dependency"),
        tr("In your app's Cargo.toml."),
        code_view("Cargo.toml", DEPENDENCY),
    ));
    col.add_child(section(
        tr("2. Write the program"),
        tr("A form whose button changes a text through a signal; the host redraws by itself."),
        code_view("main.rs", PROGRAM),
    ));
    col.add_child(copy_button(PROGRAM));
    col.add_child(section(
        tr("3. Run it"),
        tr("The same program is in the repository as an example."),
        code_view("terminal", RUN),
    ));
    col.add_child(section(
        tr("Next step"),
        tr(
            "Every gallery page has a Code tab with the component's API and, on many, a \
            Playground that generates the code as you change the properties.",
        ),
        column(0.0),
    ));
    col.add_child(section(
        tr("Gallery shortcuts"),
        tr(
            "Ctrl+K searches pages and commands. Alt+← goes back and Alt+→ goes forward. Esc \
            closes whatever is open. Tab walks through the controls; in tabs, the arrows move \
            the focus and Enter opens.",
        ),
        column(0.0),
    ));
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The package carries a copy of the example; outside the repository there
    /// is nothing to compare it with.
    #[test]
    fn the_program_is_the_example_of_the_library() {
        let example = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/iron-engine-ui/examples/readme_quickstart.rs"
        );
        if let Ok(example) = std::fs::read_to_string(example) {
            assert_eq!(PROGRAM.replace("\r\n", "\n"), example.replace("\r\n", "\n"));
        }
    }
}
