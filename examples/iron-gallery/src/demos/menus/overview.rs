//! "Menus and commands" page: menu bar, tiered menus, panel menu, mega menu
//! and the command palette, composed from the menu demos.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::demos::menus::command_palette::command_palette_demo;
use crate::demos::menus::menu_bar::menus_r9_demo;
use crate::demos::menus::menu_button::build_menu_demo;
use crate::i18n::tr;
use crate::page::{keys, Page};
use crate::presentation::Label;
use crate::template::{column, section, Playground, GAP_SECTION};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::Signal;

const COMPONENTES: [&str; 3] = ["Menu bar and tiers", "Command palette", "Action menu"];

const CODIGOS: [&str; 3] = [
    "let bar = Md3MenuBar::new(sample_menus()).with_on_action(|_| {});",
    "let palette = Md3CommandPalette::new(opener, registry);",
    "let menu = Md3MenuButton::new(\"Open menu\", vec![\n    Md3MenuItem::new(\"copy\", \"Copy\"),\n    Md3MenuItem::new(\"paste\", \"Paste\").disabled(),\n]).with_tooltip(\"Open the menu to select an action\");",
];

/// Playground: menu bar, command palette or action menu.
pub fn build_menus_playground() -> Box<dyn Widget> {
    let which = Signal::new(0usize);
    Playground::new(
        move || which.try_get().unwrap_or(0),
        |&index| match index {
            1 => command_palette_demo(),
            2 => build_menu_demo(),
            _ => menus_r9_demo(),
        },
    )
    .select(tr("Component"), &COMPONENTES.map(tr), which)
    .code(move || {
        let index = which.try_get().unwrap_or(0).min(CODIGOS.len() - 1);
        CODIGOS[index].to_string()
    })
    .build()
}

pub const PAGE: Page = Page::new("menus_r9",build_menus_r9_demo,GallerySection::Components,"Menus","Menu bar and command palette","Menus with mnemonics, accelerators, tiers, mega menu and command palette (Ctrl+K).","let bar = Md3MenuBar::new(menus).with_on_action(|id| println!(\"{id}\"));\nlet registry = CommandRegistry::new();\nregistry.register(Command::new(\"save\", \"Save\").with_shortcut(KeyChord::parse(\"Ctrl+S\")?))?;\nlet palette = Md3CommandPalette::new(page, registry);").with_a11y(keys::MENUS).with_playground(build_menus_playground);

/// One column with the menus and the command palette.
pub fn build_menus_r9_demo() -> Box<dyn Widget> {
    let mut col = page();

    col.add_child(Label::new(tr(
        "Menus and commands: menu bar (Alt, F10, Alt+letter, accelerators), tiered menus, panel menu, mega menu and command palette.",
    )));

    let mut menus = column(GAP_SECTION);
    menus.add_child_box(menus_r9_demo());
    col.add_child(section(
        tr("Menu bar and tiered, panel and mega menus"),
        "",
        menus,
    ));

    let mut palette = column(GAP_SECTION);
    palette.add_child_box(command_palette_demo());
    col.add_child(section(
        tr("Command palette (Ctrl+K or Ctrl+Shift+P)"),
        "",
        palette,
    ));

    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn playground_menus_draws_the_menu_bar_by_default() {
        let mut root = build_menus_playground();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(f
            .text
            .iter()
            .any(|t| t.text.contains("Menu bar on the canvas")));
    }
}
