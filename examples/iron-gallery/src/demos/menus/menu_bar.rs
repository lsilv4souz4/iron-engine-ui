// Demo of the menus (menu bar, tiered, panel and mega menu): public APIs only.

use crate::demos::common::page;
use crate::i18n::tr;
use crate::presentation::Label;
use iron_engine_ui::core::keyboard::{KeyChord, KeyCode};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::widgets::{
    Md3MegaMenu, Md3MenuBar, Md3MenuItem, Md3PanelMenu, Md3TieredMenu, MegaMenuCategory,
    MegaMenuColumn, MenuModel, PanelMenuSection,
};

/// `--native-menu` puts the demo bar in the system menu bar (macOS only;
/// elsewhere the bar stays in the page).
pub(crate) static NATIVE_MENU: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn chord(text: &str) -> KeyChord {
    KeyChord::parse(text).unwrap_or(KeyChord::new(KeyCode::F12))
}

/// Sample tree with three submenu levels, checkboxes, radios and separators.
pub fn sample_menus() -> Vec<MenuModel> {
    vec![
        MenuModel::new(
            tr("&File"),
            vec![
                Md3MenuItem::new("new", tr("&New")).with_accelerator(chord("Ctrl+N")),
                Md3MenuItem::new("open", tr("&Open…")).with_accelerator(chord("Ctrl+O")),
                Md3MenuItem::new("export", tr("&Export")).with_submenu(vec![
                    Md3MenuItem::new("pdf", "PDF"),
                    Md3MenuItem::new("image", tr("&Image")).with_submenu(vec![
                        Md3MenuItem::new("png", "PNG"),
                        Md3MenuItem::new("more", tr("&More formats")).with_submenu(vec![
                            Md3MenuItem::new("webp", "WebP"),
                            Md3MenuItem::new("avif", "AVIF"),
                        ]),
                    ]),
                ]),
                Md3MenuItem::separator(),
                Md3MenuItem::new("save", tr("&Save")).with_accelerator(chord("Ctrl+S")),
                Md3MenuItem::new("print", tr("Print…"))
                    .with_accelerator(chord("Ctrl+P"))
                    .disabled(),
                Md3MenuItem::separator(),
                Md3MenuItem::new("quit", tr("E&xit")),
            ],
        ),
        MenuModel::new(
            tr("&Edit"),
            vec![
                Md3MenuItem::new("undo", tr("&Undo")).with_accelerator(chord("Ctrl+Z")),
                Md3MenuItem::new("redo", tr("&Redo")).with_accelerator(chord("Ctrl+Y")),
                Md3MenuItem::separator(),
                Md3MenuItem::checkbox("wrap", tr("&Word wrap"), true)
                    .with_accelerator(chord("Alt+Z")),
            ],
        ),
        MenuModel::new(
            tr("&View"),
            vec![
                Md3MenuItem::radio("zoom100", "Zoom 100%", true),
                Md3MenuItem::radio("zoom150", "Zoom 150%", false),
                Md3MenuItem::radio("zoom200", "Zoom 200%", false),
                Md3MenuItem::separator(),
                Md3MenuItem::checkbox("grid", tr("&Grid"), false),
            ],
        ),
        MenuModel::new(tr("&Help"), vec![Md3MenuItem::new("about", tr("&About"))]),
    ]
}

pub fn menus_r9_demo() -> Box<dyn Widget> {
    let mut col = page();

    col.add_child(Label::new(tr(
        "Menu bar on the canvas: Alt (or F10) moves focus to the bar and underlines the mnemonics; Alt+F opens File from anywhere. Arrows move between menus and submenus (three levels in Export › Image › More formats); Escape closes one level. Ctrl+S, Ctrl+N and Alt+Z work with the menus closed.",
    )));
    col.add_child(
        Md3MenuBar::new(sample_menus())
            .with_native_menu(NATIVE_MENU.load(std::sync::atomic::Ordering::Relaxed))
            .with_on_action(|_| {}),
    );

    col.add_child(Label::new(tr(
        "Tiered menu (static and popup): the same machinery as the bar; Right opens the submenu beside it, Left closes it.",
    )));
    let tiered = || {
        vec![
            Md3MenuItem::new("new", tr("&New")),
            Md3MenuItem::new("share", tr("&Share")).with_submenu(vec![
                Md3MenuItem::new("mail", "E-mail"),
                Md3MenuItem::new("link", tr("Copy link")),
            ]),
            Md3MenuItem::separator(),
            Md3MenuItem::checkbox("pin", tr("&Pin"), false),
            Md3MenuItem::new("del", tr("Delete")).disabled(),
        ]
    };
    let mut row = FlexContainer::row();
    row.style.gap_col = CssValue::Dp(24.0);
    row.add_child(Md3TieredMenu::new(tiered()));
    row.add_child(Md3TieredMenu::popup(tr("Actions"), tiered()));
    col.add_child(row);

    col.add_child(Label::new(tr(
        "Panel menu: accordion sections (same expansion engine), each with a menu list.",
    )));
    col.add_child(Md3PanelMenu::new(vec![
        PanelMenuSection::new(
            tr("Files"),
            vec![
                Md3MenuItem::new("docs", tr("&Documents")),
                Md3MenuItem::new("img", tr("&Images")),
            ],
        )
        .with_icon("folder")
        .with_expanded(true),
        PanelMenuSection::new(
            tr("Account"),
            vec![
                Md3MenuItem::new("profile", tr("&Profile")),
                Md3MenuItem::new("logout", tr("Sign &out")),
            ],
        )
        .with_icon("person"),
    ]));

    col.add_child(Label::new(tr(
        "Mega menu: columns of grouped items in a single overlay; Left and Right switch columns and, at the ends, categories.",
    )));
    col.add_child(Md3MegaMenu::new(vec![
        MegaMenuCategory::new(
            tr("&Products"),
            vec![
                MegaMenuColumn::new(
                    "Hardware",
                    vec![
                        Md3MenuItem::new("laptop", tr("Laptops")),
                        Md3MenuItem::new("desk", "Desktops"),
                    ],
                ),
                MegaMenuColumn::new(
                    "Software",
                    vec![
                        Md3MenuItem::new("os", tr("Systems")),
                        Md3MenuItem::new("office", tr("Office")),
                    ],
                ),
                MegaMenuColumn::new(tr("Services"), vec![Md3MenuItem::new("cloud", tr("Cloud"))]),
            ],
        ),
        MegaMenuCategory::new(
            tr("&Company"),
            vec![MegaMenuColumn::new(
                tr("About"),
                vec![
                    Md3MenuItem::new("team", tr("Team")),
                    Md3MenuItem::new("jobs", tr("Jobs")),
                ],
            )],
        ),
    ]));
    Box::new(col)
}
