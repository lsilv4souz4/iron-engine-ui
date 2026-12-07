//! "Cards and table" page: three card variants and a table with selection.

use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use crate::presentation::{Label, Observed};
use crate::template::{section, Playground};
use iron_engine_ui::prelude::Signal;

use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::widgets::{
    ButtonVariant, CardVariant, CellValue, Column, ListSelection, Md3Button, Md3Card, Md3DataGrid,
    VecRowProvider,
};

use crate::catalog::GallerySection;
use crate::page::Page;

pub fn build_surfaces_demo() -> Box<dyn Widget> {
    let mut col = page();

    let status = Label::new(tr("Click the cards or select table rows."));
    let mut row_cards = iron_engine_ui::widgets::AdaptiveBox::new(720.0);
    row_cards.style = row_cards.style.with_gap(16.0);

    let mut card1 = Md3Card::new(CardVariant::Elevated);
    let result = status.signal();
    card1.add_child(
        Md3Button::new("Card Elevated", ButtonVariant::Text).with_on_click(move || {
            result.set(if is_pt() {
                "Card Elevated acionado".into()
            } else {
                "Card Elevated triggered".into()
            });
        }),
    );

    let mut card2 = Md3Card::new(CardVariant::Filled);
    let result = status.signal();
    card2.add_child(
        Md3Button::new("Card Filled", ButtonVariant::Text).with_on_click(move || {
            result.set(if is_pt() {
                "Card Filled acionado".into()
            } else {
                "Card Filled triggered".into()
            });
        }),
    );

    let mut card3 = Md3Card::new(CardVariant::Outlined);
    let result = status.signal();
    card3.add_child(
        Md3Button::new("Card Outlined", ButtonVariant::Text).with_on_click(move || {
            result.set(if is_pt() {
                "Card Outlined acionado".into()
            } else {
                "Card Outlined triggered".into()
            });
        }),
    );

    row_cards.add_child(card1);
    row_cards.add_child(card2);
    row_cards.add_child(card3);

    let text = |s: &str| CellValue::Text(s.to_string());
    let table_rows = vec![
        vec![
            CellValue::Integer(1),
            text("iron-engine-ui"),
            text("0.1.0"),
            text(tr("Active")),
        ],
        vec![
            CellValue::Integer(2),
            text("iron-engine-runtime"),
            text("0.1.0"),
            text(tr("Active")),
        ],
        vec![
            CellValue::Integer(3),
            text("md3-design"),
            text("0.1.0"),
            text(tr("Active")),
        ],
    ];
    let table = Md3DataGrid::new(
        vec![
            Column::new("id", "ID"),
            Column::new("module", tr("Module")),
            Column::new("version", tr("Version")),
            Column::new("status", tr("Status")),
        ],
        // The provider's column ids are the `Column` ids (the grid also
        // reconciles mismatches by title or position, with a debug note).
        VecRowProvider::new(["id", "module", "version", "status"], table_rows),
    )
    .with_label(tr("Project modules"))
    .with_selection(ListSelection::Multi)
    .with_height(200.0);

    let mut surface = iron_engine_ui::widgets::Md3Surface::default();
    surface.flex_style = surface.flex_style.with_height(CssValue::Dp(64.0));
    let surface = surface.with_style(
        iron_engine_ui::design::app_style::StyleOverride::NONE
            .fill(iron_engine_ui::design::app_style::FillRole::PrimaryContainer)
            .border(iron_engine_ui::design::app_style::BorderRole::Primary, 1.0)
            .elevation(iron_engine_ui::design::tokens::Elevation::Level2),
    );
    col.add_child(section(
        tr("Surface"),
        tr("Surface: tonal elevation, border and configurable corners."),
        surface,
    ));
    col.add_child(section(
        tr("Cards"),
        tr("Three card variants: Elevated, Filled and Outlined."),
        row_cards,
    ));

    col.add_child(section(
        tr("Table"),
        "",
        Observed::for_text(table, &status, |g| {
            let rows = g.selected_keys().iter().map(|i| i + 1).collect::<Vec<_>>();
            if is_pt() {
                format!("Linhas selecionadas: {rows:?}")
            } else {
                format!("Selected rows: {rows:?}")
            }
        }),
    ));
    col.add_child(status);
    Box::new(col)
}

/// Playground: card variant and lift on hover.
pub fn build_surfaces_playground() -> Box<dyn Widget> {
    let variant = Signal::new(0usize);
    let lift = Signal::new(true);
    let key = move || {
        (
            variant.try_get().unwrap_or(0),
            lift.try_get().unwrap_or(true),
        )
    };
    Playground::new(key, |&(v, lift)| {
        let variant = CARD_VARIANTS
            .get(v)
            .map_or(CardVariant::Elevated, |(_, c)| *c);
        let name = CARD_VARIANTS.get(v).map_or("Elevated", |(n, _)| *n);
        Box::new(
            Md3Card::new(variant)
                .with_hover_lift(lift)
                .with_child(Md3Button::new(format!("Card {name}"), ButtonVariant::Text)),
        )
    })
    .select(tr("Variant"), &["Elevated", "Filled", "Outlined"], variant)
    .switch(tr("Lift on hover"), lift)
    .code(move || {
        let (v, lift) = key();
        let name = CARD_VARIANTS.get(v).map_or("Elevated", |(n, _)| *n);
        let mut code = format!("let card = Md3Card::new(CardVariant::{name})");
        if !lift {
            code.push_str("\n    .with_hover_lift(false)");
        }
        code.push(';');
        code
    })
    .build()
}

const CARD_VARIANTS: [(&str, CardVariant); 3] = [
    ("Elevated", CardVariant::Elevated),
    ("Filled", CardVariant::Filled),
    ("Outlined", CardVariant::Outlined),
];

pub const PAGE: Page = Page::new("surfaces", build_surfaces_demo, GallerySection::Components,"Containment","Cards and table","Three card variants and a table with local data.","let card = Md3Card::new(CardVariant::Elevated);\nlet grid = Md3DataGrid::new(vec![Column::new(\"name\", \"Name\"), Column::new(\"state\", \"State\")], VecRowProvider::new([\"Name\", \"State\"], vec![vec![CellValue::Text(\"Editor\".into()), CellValue::Text(\"Ready\".into())]]));").with_playground(build_surfaces_playground);
