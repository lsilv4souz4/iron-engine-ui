//! "Menus and tooltips" page: action menu with a tooltip and item selection.
use crate::catalog::GallerySection;
use crate::i18n::{is_pt, tr};
use crate::page::{keys, Page};
use crate::template::{section, Playground};
use iron_engine_ui::prelude::*;

/// Playground: tooltip and a disabled "Paste" item.
pub fn build_menu_playground() -> Box<dyn Widget> {
    let tooltip = Signal::new(true);
    let paste_disabled = Signal::new(false);
    let key = move || {
        (
            tooltip.try_get().unwrap_or(true),
            paste_disabled.try_get().unwrap_or(false),
        )
    };
    Playground::new(key, |&(tooltip, paste_disabled)| {
        let paste = if paste_disabled {
            Md3MenuItem::new("paste", tr("Paste")).disabled()
        } else {
            Md3MenuItem::new("paste", tr("Paste"))
        };
        let mut menu = Md3MenuButton::new(
            tr("Actions"),
            vec![Md3MenuItem::new("copy", tr("Copy")), paste],
        );
        if tooltip {
            menu = menu.with_tooltip(tr("Help"));
        }
        Box::new(menu)
    })
    .switch(tr("Tooltip"), tooltip)
    .switch(tr("Paste disabled"), paste_disabled)
    .code(move || {
        let (tooltip, paste_disabled) = key();
        let mut code = String::from("let menu = Md3MenuButton::new(\"Actions\", vec![\n    Md3MenuItem::new(\"copy\", \"Copy\"),");
        if paste_disabled {
            code.push_str("\n    Md3MenuItem::new(\"paste\", \"Paste\").disabled(),");
        } else {
            code.push_str("\n    Md3MenuItem::new(\"paste\", \"Paste\"),");
        }
        code.push_str("\n]);");
        if tooltip {
            code.push_str("\nmenu = menu.with_tooltip(\"Help\");");
        }
        code
    })
    .build()
}

pub const PAGE: Page = Page::new("menus",build_menu_demo,GallerySection::Components,"Menus","Menu and tooltip","Action menu with a tooltip and a notice of the selected item.","let menu = Md3MenuButton::new(\"Actions\", vec![Md3MenuItem::new(\"copy\", \"Copy\")])\n    .with_tooltip(\"Help\")\n    .with_on_selected(|id| println!(\"{id}\"));").with_a11y(keys::MENUS).with_playground(build_menu_playground);

pub fn build_menu_demo() -> Box<dyn Widget> {
    let mut root = FlexContainer::col();
    root.style.gap_row = CssValue::Dp(12.0);
    root.style.flex_shrink = 0.0;
    // The text follows a graph signal; the menu callback only writes it.
    let owner = Owner::new();
    let text = owner.run(|| Signal::new(String::from(tr("No action selected"))));
    let result = Md3Text::new(text);
    let trigger = Md3MenuButton::new(
        tr("Open menu"),
        vec![
            Md3MenuItem::new("copy", tr("Copy")),
            Md3MenuItem::new("paste", tr("Paste")).disabled(),
            Md3MenuItem::new("clear", tr("Clear demo selection")).destructive(),
        ],
    )
    .with_tooltip(tr("Open the menu to select an action"))
    .with_on_selected(move |id| {
        text.set(if is_pt() {
            format!("Ação selecionada: {id}")
        } else {
            format!("Selected action: {id}")
        })
    });
    root.add_child(section(
        tr("Action menu"),
        tr("Use arrows, Home/End and Enter; Escape or a click outside closes the menu."),
        trigger,
    ));
    root.add_child(section(tr("Result"), "", result));
    // The page keeps the owner (and so the signal) alive; unmounting drops both.
    Box::new(StateObserver::new(root, move |_| {
        let _owned = &owner;
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{ids_of, Frame};
    use iron_engine_ui::core::interaction::InteractionManager;

    #[test]
    fn composed_menu_demo_displays_selected_action_after_real_click() -> Result<(), String> {
        let mut root = build_menu_demo();
        let trigger = ids_of::<Md3MenuButton>(root.as_ref())
            .first()
            .copied()
            .ok_or("action menu")?;
        let mut f = Frame::default();
        let mut manager = InteractionManager::new();
        f.draw(&mut root);
        f.click_id(&mut root, &mut manager, trigger);
        f.draw(&mut root);
        let command = f.overlay_text.iter().find(|t| t.text == "Copy");
        assert!(command.is_some());
        if let Some(command) = command {
            let point = LogicalPoint::new(command.x + 4.0, command.baseline_y - 6.0);
            f.click(&mut root, &mut manager, point);
        }
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text == "Selected action: copy"));
        assert!(f.overlay_text.iter().all(|t| t.text != "Copy"));
        Ok(())
    }
}
