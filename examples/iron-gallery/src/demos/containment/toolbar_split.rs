//! Generic toolbar (`Md3Toolbar`) with menu overflow and a three-pane split
//! pane (`Md3SplitPane`) with APG dividers.

use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use crate::presentation::Label;
use crate::template::section;
use iron_engine_ui::core::metrics::TypeRole;
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::widgets::{Md3SplitPane, Md3Toolbar, SplitPaneAxis, ToolbarItem, ToolbarSlot};
use md3_icons::Md3IconPaths;

fn pane(text: &str) -> Box<dyn Widget> {
    let mut col = FlexContainer::col();
    col.style = col.style.with_padding_all(12.0);
    col.add_child(Label::new(text));
    Box::new(col)
}

/// Demo page of the toolbar and the split pane.
pub fn toolbar_split_demo() -> Box<dyn Widget> {
    let mut col = page();
    // A text editor bar. The icons come from the Material Symbols catalog by
    // name ("undo") or from an SVG path (`Md3IconPaths::SHARE`); the visible
    // label says what each one does.
    let status = Label::new(tr("Goal: edit a document — undo, redo, change the text style, copy, share. Click a button to see the action here."));
    let acted = status.signal();
    let actions = [
        tr("Undo"),
        tr("Redo"),
        "",
        tr("Bold"),
        tr("Italic"),
        tr("Underline"),
        tr("Untitled document"),
        tr("Copy"),
        tr("Share"),
        tr("Delete"),
    ];
    let mut bar = Md3Toolbar::new(tr("Editor"))
        .with_items(
            ToolbarSlot::Start,
            vec![
                ToolbarItem::icon("undo", tr("Undo")),
                ToolbarItem::icon("redo", tr("Redo")),
                ToolbarItem::separator(),
            ],
        )
        .with_group(
            ToolbarSlot::Start,
            tr("Style"),
            vec![
                ToolbarItem::toggle("format_bold", tr("Bold"), false),
                ToolbarItem::toggle("format_italic", tr("Italic"), false),
                ToolbarItem::toggle("format_underlined", tr("Underline"), false),
            ],
        )
        .with_item(
            ToolbarSlot::Center,
            ToolbarItem::button(tr("Untitled document")),
        )
        .with_items(
            ToolbarSlot::End,
            vec![
                ToolbarItem::icon("content_copy", tr("Copy")),
                ToolbarItem::icon(Md3IconPaths::SHARE, tr("Share")),
                ToolbarItem::icon(Md3IconPaths::DELETE, tr("Delete")).with_disabled(true),
            ],
        );
    let on_action = acted;
    bar = bar.with_on_action(move |i| {
        let name = actions.get(i).copied().unwrap_or("");
        on_action.set(if is_pt() {
            format!("Ação: {name}")
        } else {
            format!("Action: {name}")
        });
    });
    bar = bar.with_on_toggle(move |i, on| {
        let name = actions.get(i).copied().unwrap_or("");
        acted.set(if is_pt() {
            let state = if on { "ligado" } else { "desligado" };
            format!("Estilo {name}: {state}")
        } else {
            let state = if on { "on" } else { "off" };
            format!("Style {name}: {state}")
        });
    });
    let mut toolbar_block = FlexContainer::col();
    toolbar_block.style = toolbar_block.style.with_gap(8.0);
    toolbar_block.add_child(bar);
    let mut legend = FlexContainer::row();
    legend.style = legend.style.with_gap(16.0);
    legend.style.wrap = iron_engine_ui::layout::FlexWrap::Wrap;
    for (icon, text) in [
        ("undo", tr("Undo")),
        ("redo", tr("Redo")),
        ("format_bold", tr("Bold")),
        ("format_italic", tr("Italic")),
        ("format_underlined", tr("Underline")),
        ("content_copy", tr("Copy")),
    ] {
        legend.add_child(Label::new(format!("{text} ({icon})")).with_role(TypeRole::LabelMedium));
    }
    toolbar_block.add_child(legend);
    toolbar_block.add_child(status);
    col.add_child(section(
        tr("Toolbar"),
        tr("Toolbar: one Tab stop, arrows/Home/End; what does not fit goes to the menu"),
        toolbar_block,
    ));
    let mut area = FlexContainer::col();
    area.style = area.style.with_height(CssValue::Dp(320.0));
    area.add_child(
        Md3SplitPane::new(
            tr("Work area"),
            SplitPaneAxis::Horizontal,
            vec![pane(tr("Files")), pane(tr("Code")), pane(tr("Output"))],
        )
        .with_pane_labels(&[tr("Files"), tr("Code"), tr("Output")])
        .with_ratios(&[0.25, 0.5, 0.25])
        // Together with the dividers they fit the narrowest phone.
        .with_pane_limits(0, 72.0, 360.0)
        .with_pane_limits(1, 64.0, f32::INFINITY)
        .with_pane_limits(2, 76.0, f32::INFINITY),
    );
    col.add_child(section(
        tr("Split pane"),
        tr("Split pane: drag the dividers; arrows 8 px, Shift 1 px, Enter collapses, F6 switches"),
        area,
    ));
    Box::new(col)
}
