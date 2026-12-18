//! "Buttons" page of the Actions family: button variants and FAB.
//!
//! Reference page of the template: an example in compact sections (buttons
//! side by side and FAB) and a Playground with variant, label, icon and
//! disabled state.

use crate::catalog::GallerySection;
use crate::i18n::{is_pt, tr};
use crate::page::{keys, Page};
use crate::presentation::Label;
use crate::template::{column, section, wrap, Playground, GAP_INLINE, GAP_PAGE};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{ButtonSize, ButtonVariant, Md3Button, Md3Fab};
use md3_icons::Md3IconPaths;

/// Variants in MD3 order (decreasing emphasis).
const VARIANTS: [(&str, ButtonVariant); 5] = [
    ("Filled", ButtonVariant::Filled),
    ("Elevated", ButtonVariant::Elevated),
    ("Tonal", ButtonVariant::Tonal),
    ("Outlined", ButtonVariant::Outlined),
    ("Text", ButtonVariant::Text),
];

pub fn build_buttons_demo() -> Box<dyn Widget> {
    let mut col = column(GAP_PAGE);
    let status = Label::new(tr("Click a variant to see the event here."));
    let mut buttons = wrap(GAP_INLINE);
    for (name, variant) in VARIANTS {
        let text = status.signal();
        buttons.add_child(Md3Button::new(name, variant).with_on_click(move || {
            text.set(if is_pt() {
                format!("Evento recebido: {name}")
            } else {
                format!("Event received: {name}")
            });
        }));
    }
    let text = status.signal();
    buttons.add_child(
        Md3Button::new(tr("With icon"), ButtonVariant::Filled)
            .with_icon(Md3IconPaths::CHECK)
            .with_on_click(move || {
                text.set(tr("Icon button pressed").into());
            }),
    );
    let mut disabled = Md3Button::new(tr("Disabled"), ButtonVariant::Filled);
    disabled.set_disabled(true);
    buttons.add_child(disabled);
    col.add_child(section(
        tr("Buttons"),
        tr("Five emphasis levels, from Filled to Text, plus icon and disabled."),
        buttons,
    ));
    // The five sizes of the MD3 Expressive scale, the same heights as the
    // icon buttons.
    let mut sizes = wrap(GAP_INLINE);
    for (name, size) in [
        ("XS", ButtonSize::ExtraSmall),
        ("S", ButtonSize::Small),
        ("M", ButtonSize::Medium),
        ("L", ButtonSize::Large),
        ("XL", ButtonSize::ExtraLarge),
    ] {
        sizes.add_child(
            Md3Button::new(name, ButtonVariant::Filled)
                .with_icon(Md3IconPaths::ADD)
                .with_size(size),
        );
    }
    col.add_child(section(
        tr("Sizes"),
        tr("with_size(ButtonSize): extra small to extra large; small is the default."),
        sizes,
    ));
    let mut fabs = wrap(GAP_INLINE);
    for large in [false, true] {
        let text = status.signal();
        let fab = if large {
            Md3Fab::large(Md3IconPaths::ADD, tr("New item (large)"))
        } else {
            Md3Fab::regular(Md3IconPaths::ADD, tr("New item"))
        };
        fabs.add_child(fab.with_on_click(move || {
            text.set(if is_pt() {
                format!("FAB {} acionado", if large { "grande" } else { "regular" })
            } else {
                format!("{} FAB pressed", if large { "Large" } else { "Regular" })
            });
        }));
    }
    col.add_child(section(
        "FAB",
        tr("Main action of the screen: regular and large."),
        fabs,
    ));
    col.add_child(status);
    Box::new(col)
}

/// Playground: variant, label with icon and disabled.
pub fn build_buttons_playground() -> Box<dyn Widget> {
    let variant = Signal::new(0usize);
    let icon = Signal::new(false);
    let disabled = Signal::new(false);
    let key = move || {
        (
            variant.try_get().unwrap_or(0),
            icon.try_get().unwrap_or(false),
            disabled.try_get().unwrap_or(false),
        )
    };
    let names: Vec<&str> = VARIANTS.iter().map(|(n, _)| *n).collect();
    Playground::new(key, |&(v, icon, disabled)| {
        let (name, variant) = VARIANTS.get(v).copied().unwrap_or(VARIANTS[0]);
        let mut button = Md3Button::new(name, variant);
        if icon {
            button = button.with_icon(Md3IconPaths::CHECK);
        }
        button.set_disabled(disabled);
        Box::new(button)
    })
    .select(tr("Variant"), &names, variant)
    .switch(tr("Icon"), icon)
    .switch(tr("Disabled"), disabled)
    .code(move || {
        let (v, icon, disabled) = key();
        let name = VARIANTS.get(v).map_or("Filled", |(n, _)| *n);
        let mut code =
            format!("let mut button = Md3Button::new(\"{name}\", ButtonVariant::{name})");
        if icon {
            code.push_str("\n    .with_icon(Md3IconPaths::CHECK)");
        }
        code.push(';');
        if disabled {
            code.push_str("\nbutton.disabled = true;");
        }
        code
    })
    .build()
}

pub const PAGE: Page = Page::new(
    "buttons",
    build_buttons_demo,
    GallerySection::Components,
    "Actions",
    "Buttons and FAB",
    "Public button and floating action button variants.",
    "let button = Md3Button::new(\"Save\", ButtonVariant::Filled);\nlet fab = Md3Fab::regular(Md3IconPaths::ADD, \"New item\");",
)
.with_a11y(keys::ACTIONS)
.with_playground(build_buttons_playground);
