//! "Settings" page: a settings screen built from a description, with search,
//! a subpage and "restore defaults". Composes public APIs only.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::tr;
use crate::page::Page;
use crate::presentation::Label;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::settings::SettingValue;

pub const PAGE: Page = Page::new("settings_page",build_settings_page_demo,GallerySection::Components,"Screen patterns","Settings screen","Settings screen generated from a description, with sections, search and options bound to signals.","let dark = Signal::new(false);\nlet schema = SettingsSchema::new().with_section(\n    SettingsSection::new(\"appearance\", \"Appearance\")\n        .with_item(SettingItem::toggle(\"dark\", \"Dark theme\", dark)\n            .with_default(SettingValue::Bool(false))),\n);\nlet page = Md3SettingsPage::new(schema);");

/// Sample description: appearance, notifications and an advanced subpage.
pub fn sample_schema() -> SettingsSchema {
    let dark = Signal::new(false);
    let density = Signal::new(1usize);
    let text_scale = Signal::new(1.0f32);
    let notify = Signal::new(true);
    let sound = Signal::new(false);
    let name = Signal::new(tr("My computer").to_string());
    let logs = Signal::new(false);
    let advanced = SettingsSection::new("advanced", tr("Advanced")).with_item(
        SettingItem::toggle("logs", tr("Detailed logging"), logs)
            .with_description(tr("Records more details for diagnostics."))
            .with_default(SettingValue::Bool(false)),
    );
    SettingsSchema::new()
        .with_section(
            SettingsSection::new("appearance", tr("Appearance"))
                .with_item(
                    SettingItem::toggle("dark", tr("Dark theme"), dark)
                        .with_keywords([tr("night"), tr("colors")])
                        .with_default(SettingValue::Bool(false)),
                )
                .with_item(
                    SettingItem::choice(
                        "density",
                        tr("Density"),
                        [tr("Compact"), tr("Default"), tr("Comfortable")],
                        density,
                    )
                    .with_default(SettingValue::Index(1)),
                )
                .with_item(
                    SettingItem::slider("text", tr("Text size"), 0.8..=1.6, 0.1, text_scale)
                        .with_default(SettingValue::Number(1.0)),
                ),
        )
        .with_section(
            SettingsSection::new("notifications", tr("Notifications"))
                .with_item(
                    SettingItem::toggle("alerts", tr("Show alerts"), notify)
                        .with_default(SettingValue::Bool(true)),
                )
                .with_item(
                    SettingItem::toggle("sound", tr("Play sound"), sound)
                        .with_default(SettingValue::Bool(false)),
                ),
        )
        .with_section(
            SettingsSection::new("system", tr("System"))
                .with_item(
                    SettingItem::text("name", tr("Device name"), name)
                        .with_default(SettingValue::Text(tr("My computer").into())),
                )
                .with_item(SettingItem::link("advanced", tr("Advanced"), advanced)),
        )
}

pub fn build_settings_page_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(Label::new(tr(
        "Search for an option, open \"Advanced\" or change a value to see \"Restore default\".",
    )));
    col.add_child(Md3SettingsPage::new(sample_schema()));
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn page_shows_sections_and_items() {
        let mut root = build_settings_page_demo();
        let mut f = Frame::default();
        f.draw(&mut root);
        let texts: Vec<&str> = f.text.iter().map(|t| t.text.as_str()).collect();
        assert!(texts.iter().any(|t| t.contains("Appearance")), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("Dark theme")), "{texts:?}");
    }
}
