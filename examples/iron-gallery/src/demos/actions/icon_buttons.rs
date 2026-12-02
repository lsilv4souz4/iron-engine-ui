//! "Icon and toggle buttons" page of the Actions family.

use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::page::{keys, Page};
use crate::presentation::Label;
use crate::template::{column, section, Playground, GAP_INLINE};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{
    IconButtonSize, IconButtonVariant, IconButtonWidth, Md3IconButton, Md3ToggleButton,
    ToggleButtonVariant,
};
use md3_icons::Md3IconPaths;

pub fn build_icon_buttons_demo() -> Box<dyn Widget> {
    let mut col = page();
    let status = Label::new(tr(
        "Press a button; toggle buttons change color and icon, but not shape.",
    ));

    let mut variants = wrap_row(8.0);
    for (name, variant) in [
        ("Standard", IconButtonVariant::Standard),
        ("Filled", IconButtonVariant::Filled),
        ("Tonal", IconButtonVariant::Tonal),
        ("Outlined", IconButtonVariant::Outlined),
    ] {
        let text = status.signal();
        variants.add_child(
            Md3IconButton::new(
                Md3IconPaths::FAVORITE_BORDER,
                if is_pt() {
                    format!("Favoritar ({name})")
                } else {
                    format!("Add to favorites ({name})")
                },
            )
            .with_variant(variant)
            .toggleable(Some(Md3IconPaths::FAVORITE), false)
            .with_on_toggle(move |on| {
                text.set(if is_pt() {
                    format!("{name}: selecionado = {on}")
                } else {
                    format!("{name}: selected = {on}")
                })
            }),
        );
        let text = status.signal();
        variants.add_child(
            Md3IconButton::new(
                Md3IconPaths::SETTINGS,
                if is_pt() {
                    format!("Configurações ({name})")
                } else {
                    format!("Settings ({name})")
                },
            )
            .with_variant(variant)
            .with_on_click(move || {
                text.set(if is_pt() {
                    format!("{name}: clique")
                } else {
                    format!("{name}: click")
                })
            }),
        );
    }
    variants.add_child(
        Md3IconButton::new(Md3IconPaths::DELETE, tr("Delete (disabled)"))
            .with_variant(IconButtonVariant::Filled)
            .with_disabled(true),
    );
    col.add_child(section(
        tr("Variants (toggleable: the shape stays, the color changes)"),
        "",
        variants,
    ));

    let mut sizes = wrap_row(8.0);
    for size in [
        IconButtonSize::ExtraSmall,
        IconButtonSize::Small,
        IconButtonSize::Medium,
        IconButtonSize::Large,
        IconButtonSize::ExtraLarge,
    ] {
        sizes.add_child(
            Md3IconButton::new(
                Md3IconPaths::ADD,
                if is_pt() {
                    format!("Adicionar {size:?}")
                } else {
                    format!("Add {size:?}")
                },
            )
            .with_variant(IconButtonVariant::Tonal)
            .with_size(size)
            .toggleable(None, false),
        );
    }
    let mut widths = wrap_row(8.0);
    for width in [
        IconButtonWidth::Narrow,
        IconButtonWidth::Default,
        IconButtonWidth::Wide,
    ] {
        widths.add_child(
            Md3IconButton::new(
                Md3IconPaths::EDIT,
                if is_pt() {
                    format!("Editar {width:?}")
                } else {
                    format!("Edit {width:?}")
                },
            )
            .with_variant(IconButtonVariant::Filled)
            .with_size(IconButtonSize::Medium)
            .with_width(width),
        );
    }
    let mut sizes_col = column(GAP_INLINE);
    sizes_col.add_child(sizes);
    sizes_col.add_child(widths);
    col.add_child(section(
        tr("Sizes XS, S, M, L and XL; narrow, default and wide widths"),
        "",
        sizes_col,
    ));

    let mut toggles = wrap_row(8.0);
    for (name, variant) in [
        ("Filled", ToggleButtonVariant::Filled),
        ("Tonal", ToggleButtonVariant::Tonal),
        ("Outlined", ToggleButtonVariant::Outlined),
        ("Elevated", ToggleButtonVariant::Elevated),
    ] {
        let text = status.signal();
        toggles.add_child(
            Md3ToggleButton::new(name, variant)
                .with_on_toggle(move |on| text.set(format!("Toggle {name}: {on}"))),
        );
    }
    let text = status.signal();
    toggles.add_child(
        Md3ToggleButton::new(tr("With icon"), ToggleButtonVariant::Filled)
            .with_icon(Md3IconPaths::CHECK)
            .with_selected(true)
            .with_on_toggle(move |on| {
                text.set(if is_pt() {
                    format!("Toggle com ícone: {on}")
                } else {
                    format!("Toggle with icon: {on}")
                })
            }),
    );
    toggles.add_child(
        Md3ToggleButton::new(tr("Disabled"), ToggleButtonVariant::Tonal).with_disabled(true),
    );
    col.add_child(section("Toggle buttons", "", toggles));

    let mut expressive = wrap_row(8.0);
    for (name, variant) in [
        ("Filled", ToggleButtonVariant::Filled),
        ("Outlined", ToggleButtonVariant::Outlined),
    ] {
        expressive.add_child(
            Md3ToggleButton::new(name, variant)
                .with_expressive_selection(true)
                .with_selected(true),
        );
    }
    expressive.add_child(
        Md3IconButton::new(Md3IconPaths::FAVORITE_BORDER, tr("Expressive favorite"))
            .with_variant(IconButtonVariant::Outlined)
            .with_expressive_selection(true)
            .toggleable(Some(Md3IconPaths::FAVORITE), true),
    );
    col.add_child(section(
        tr("Expressive selection (optional)"),
        tr("By default the shape does not change on selection. With with_expressive_selection(true) the button follows M3 Expressive: it becomes square and the outlined one becomes filled."),
        expressive,
    ));
    col.add_child(status);
    Box::new(col)
}

const VARIANT_OPTIONS: [&str; 4] = ["Standard", "Filled", "Tonal", "Outlined"];
const SIZE_OPTIONS: [&str; 5] = ["XS", "S", "M", "L", "XL"];

/// Playground: variant, size and toggle mode of an icon button.
pub fn build_icon_buttons_playground() -> Box<dyn Widget> {
    let variant = Signal::new(0usize);
    let size = Signal::new(1usize);
    let toggleable = Signal::new(false);
    let key = move || {
        (
            variant.try_get().unwrap_or(0),
            size.try_get().unwrap_or(1),
            toggleable.try_get().unwrap_or(false),
        )
    };
    Playground::new(key, |&(variant, size, toggleable)| {
        let variant = match variant {
            1 => IconButtonVariant::Filled,
            2 => IconButtonVariant::Tonal,
            3 => IconButtonVariant::Outlined,
            _ => IconButtonVariant::Standard,
        };
        let size = match size {
            0 => IconButtonSize::ExtraSmall,
            2 => IconButtonSize::Medium,
            3 => IconButtonSize::Large,
            4 => IconButtonSize::ExtraLarge,
            _ => IconButtonSize::Small,
        };
        let button = Md3IconButton::new(Md3IconPaths::FAVORITE_BORDER, tr("Add to favorites"))
            .with_variant(variant)
            .with_size(size);
        let button = if toggleable {
            button.toggleable(Some(Md3IconPaths::FAVORITE), false)
        } else {
            button
        };
        Box::new(button)
    })
    .select(tr("Variant"), &VARIANT_OPTIONS, variant)
    .select(tr("Size"), &SIZE_OPTIONS, size)
    .switch(tr("Toggleable"), toggleable)
    .code(move || {
        let (variant, size, toggleable) = key();
        let variant = ["Standard", "Filled", "Tonal", "Outlined"][variant.min(3)];
        let size = ["ExtraSmall", "Small", "Medium", "Large", "ExtraLarge"][size.min(4)];
        let toggle = if toggleable {
            "\n    .toggleable(Some(Md3IconPaths::FAVORITE), false)"
        } else {
            ""
        };
        format!(
            "let like = Md3IconButton::new(Md3IconPaths::FAVORITE_BORDER, \"Favorite\")\n    .with_variant(IconButtonVariant::{variant})\n    .with_size(IconButtonSize::{size}){toggle};"
        )
    })
    .build()
}

pub const PAGE: Page = Page::new("icon_buttons",build_icon_buttons_demo,GallerySection::Components,"Actions","Icon and toggle buttons","Four variants and five sizes, 48 dp target, color changes on selection (optional Expressive).","let like = Md3IconButton::new(Md3IconPaths::FAVORITE_BORDER, \"Favorite\")\n    .with_variant(IconButtonVariant::Filled)\n    .with_size(IconButtonSize::Medium)\n    .toggleable(Some(Md3IconPaths::FAVORITE), false)\n    .with_on_toggle(|on| println!(\"{on}\"));\nlet bold = Md3ToggleButton::new(\"Bold\", ToggleButtonVariant::Outlined);").with_a11y(keys::ACTIONS).with_playground(build_icon_buttons_playground);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn playground_icon_button_is_drawn_with_its_label() {
        let mut root = build_icon_buttons_playground();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(!f.boxes.is_empty());
        assert!(f.boxes.values().any(|r| r.width > 0.0 && r.height > 0.0));
    }
}
