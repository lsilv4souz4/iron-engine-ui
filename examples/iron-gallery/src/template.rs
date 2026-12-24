//! Page template of the gallery: one layout for every component page.
//!
//! Following component showcases (Material 3 catalog, Flutter Gallery,
//! Storybook, Fluent UI gallery), every page has the same structure:
//!
//! - header: title, one-line description and metadata chips (category,
//!   platform from the library catalog `iron_engine_ui::catalog`, keyboard);
//! - tabs: **Example** (the live demo, its sections built with [`section`]),
//!   **Playground** (only pages registered with `Page::with_playground`:
//!   a [`Playground`] whose property controls drive the live widget through
//!   signals), **Code** (read-only Rust editor with a copy button),
//!   **Accessibility** (components used, their roles, keyboard rows) and
//!   **Related** (other pages of the same category).
//!
//! Everything here composes public library components (`Md3Card`,
//! `Md3Chip`, `Md3CodeEditor`, `DynamicView`, `Md3Switch`, `Md3Select`,
//! `Md3Slider`, `Md3Button`, `Md3Text`); there is no custom painting.
//! Spacing and type roles are the constants below, used by every page.

use crate::catalog::{get_catalog, GallerySection};
use crate::i18n::{is_pt, tr};
use crate::page::{Page, PagePlatform};
use crate::presentation::Label;
use iron_engine_ui::catalog::{self as lib_catalog, ComponentInfo};
use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::flexbox::FlexDivStyle;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::design::color::Argb;
use iron_engine_ui::prelude::{Language, Signal, TypeRole};
use iron_engine_ui::widgets::{
    ButtonVariant, CardVariant, DynamicView, Md3Button, Md3Card, Md3Chip, Md3CodeEditor, Md3Select,
    Md3Slider, Md3Surface, Md3Switch, SnackbarController, SnackbarMessage,
};
use md3_icons::Md3IconPaths;

/// Gap between the blocks of a page (header, tabs, panel) and between sections.
pub const GAP_PAGE: f32 = 16.0;
/// Gap inside a section (title, description, content).
pub const GAP_SECTION: f32 = 8.0;
/// Gap between chips and between controls of a row.
pub const GAP_INLINE: f32 = 8.0;
/// Corner radius of the panels (MD3 large shape).
pub const PANEL_RADIUS: f32 = 16.0;

/// Tabs of a component page, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PageTab {
    Example,
    Playground,
    Code,
    Accessibility,
    Related,
}

impl PageTab {
    pub fn label(self) -> &'static str {
        match self {
            PageTab::Example => tr("Example"),
            PageTab::Playground => "Playground",
            PageTab::Code => tr("Code"),
            PageTab::Accessibility => tr("Accessibility"),
            PageTab::Related => tr("Related"),
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            PageTab::Example => Md3IconPaths::WIDGETS,
            PageTab::Playground => Md3IconPaths::SETTINGS,
            PageTab::Code => Md3IconPaths::CODE,
            PageTab::Accessibility => Md3IconPaths::ACCESSIBILITY,
            PageTab::Related => Md3IconPaths::ARROW_FORWARD,
        }
    }
}

/// Tabs `page` shows: Playground only when the page registered one.
pub fn tabs_for(page: &Page) -> Vec<PageTab> {
    [
        PageTab::Example,
        PageTab::Playground,
        PageTab::Code,
        PageTab::Accessibility,
        PageTab::Related,
    ]
    .into_iter()
    .filter(|tab| *tab != PageTab::Playground || page.playground.is_some())
    .collect()
}

pub fn text(content: impl Into<String>, role: TypeRole) -> Label {
    Label::new(content.into()).with_role(role)
}

pub fn muted(content: impl Into<String>, role: TypeRole) -> Label {
    text(content, role).with_color_role(iron_engine_ui::design::ColorRole::OnSurfaceVariant)
}

/// Row that wraps, with `gap` between items and lines.
pub fn wrap(gap: f32) -> FlexContainer {
    let mut row = FlexContainer::row();
    row.style = row
        .style
        .with_gap(gap)
        .with_align_items(iron_engine_ui::layout::AlignItems::Center);
    row.style.wrap = iron_engine_ui::layout::FlexWrap::Wrap;
    row
}

/// A painted sample of `color`, `width` x `height` dp, outlined so that a
/// color close to the panel's still shows. Assistive technology reads `name`.
pub fn swatch(color: Argb, name: impl Into<String>, width: f32, height: f32) -> FlexContainer {
    let mut size = FlexDivStyle::row()
        .with_width(CssValue::Dp(width))
        .with_height(CssValue::Dp(height));
    size.flex_shrink = 0.0;
    let mut sample = FlexContainer::new(size.clone())
        .with_accessible_role(AccessibilityRole::Image)
        .with_group_label(name.into());
    sample.add_child(Md3Surface {
        bg_color: Some(color),
        style: iron_engine_ui::design::app_style::StyleOverride::NONE
            .radii(iron_engine_ui::design::tokens::CornerRadius4::all(4.0))
            .border(iron_engine_ui::design::app_style::BorderRole::Outline, 1.0),
        flex_style: size,
        ..Md3Surface::default()
    });
    sample
}

/// A cell of a row that wraps, for a `child` that fills it: the cells whose
/// `min` dp fit in a line share it, one alone takes it whole, and a line
/// narrower than `min` narrows the cell.
pub fn line_cell(min: f32, child: impl Widget + 'static) -> FlexContainer {
    let mut cell = FlexContainer::col();
    cell.style.flex_basis = CssValue::Dp(min);
    cell.style.flex_grow = 1.0;
    cell.style.min_width = CssValue::Dp(0.0);
    cell.style.max_width = CssValue::Percent(100.0);
    cell.add_child(child);
    cell
}

/// Column with `gap` that never shrinks below its content.
pub fn column(gap: f32) -> FlexContainer {
    let mut col = FlexContainer::col();
    col.style = col.style.with_gap(gap);
    col.style.flex_shrink = 0.0;
    col
}

/// Flat panel of the page (tab content, playground stage and properties).
pub fn panel(narrow: bool, min_height: f32) -> Md3Card {
    let mut style = FlexDivStyle::col()
        .with_width(CssValue::Percent(100.0))
        .with_padding_all(if narrow { 16.0 } else { 24.0 })
        .with_gap(12.0);
    style.flex_shrink = 0.0;
    style.min_height = CssValue::Dp(min_height);
    Md3Card::new(CardVariant::Filled)
        .with_color_role(iron_engine_ui::design::ColorRole::SurfaceContainerLow)
        .with_style(
            iron_engine_ui::design::app_style::StyleOverride::NONE.radii(
                iron_engine_ui::design::tokens::CornerRadius4::all(PANEL_RADIUS),
            ),
        )
        .with_hover_lift(false)
        .with_layout_style(style)
}

/// A titled section of a demo ("Variants", "States"...): title, optional
/// one-line description and the content below.
pub fn section(title: &str, description: &str, content: impl Widget + 'static) -> FlexContainer {
    // The section is a group named by its title, so the same control
    // in two sections is told apart by the section it sits in.
    let mut col = column(GAP_SECTION).with_group_label(title);
    col.add_child(text(title, TypeRole::TitleMedium));
    if !description.is_empty() {
        col.add_child(muted(description, TypeRole::BodyMedium));
    }
    col.add_child(content);
    col
}

// ------------------------------------------------------------- metadata

/// Library catalog entries of the `Md3*` types the page's code sample uses.
pub fn components_used(page: &Page) -> Vec<&'static ComponentInfo> {
    let mut found: Vec<&'static ComponentInfo> = Vec::new();
    let snippet = page.code_snippet;
    for (start, _) in snippet.match_indices("Md3") {
        let name: String = snippet[start..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        if let Some(info) = lib_catalog::find(&name) {
            if !found.iter().any(|f| f.name == info.name) {
                found.push(info);
            }
        }
    }
    found
}

/// Header: title, description and the metadata chips.
pub fn header(page: &Page) -> FlexContainer {
    let mut col = column(GAP_SECTION);
    col.add_child(Label::heading(tr(page.title)));
    col.add_child(muted(tr(page.description), TypeRole::BodyLarge));
    // Plain facts, not chips: nothing here can be pressed.
    let mut facts = vec![
        tr(page.category),
        match page.platform {
            PagePlatform::Both => tr("Desktop and web"),
            PagePlatform::Desktop => tr("Requires desktop"),
        },
    ];
    if page.a11y.is_some() {
        facts.push(tr("Keyboard documented"));
    }
    if page.playground.is_some() {
        facts.push("Playground");
    }
    col.add_child(muted(facts.join(" · "), TypeRole::LabelLarge));
    col
}

// ------------------------------------------------------------- tab bodies

/// Read-only Rust editor sized to `code` (one line is ~20 dp).
pub fn code_view(title: &str, code: &str) -> Md3CodeEditor {
    let lines = code.lines().count().max(1) as f32;
    Md3CodeEditor::from_text(code)
        .with_language(Language::Rust)
        .with_title(title)
        .with_readonly(true)
        .with_height(CssValue::Dp(lines * 20.0 + 56.0))
}

/// Button that copies `code` to the clipboard.
pub fn copy_button(code: impl Into<String>) -> Md3Button {
    let code = code.into();
    Md3Button::new(tr("Copy code"), ButtonVariant::Tonal)
        .with_icon(Md3IconPaths::FILTER_NONE)
        .with_on_click(move || {
            notify(
                match iron_engine_ui::services::widget_clipboard().set_text(&code) {
                    Ok(_) => tr("Code copied"),
                    Err(_) => tr("Could not copy"),
                },
            );
        })
}

thread_local! {
    /// The one queue of the shell's confirmations.
    static NOTICES: SnackbarController = SnackbarController::new();
}

/// The controller the shell's snackbar shows.
pub fn notices() -> SnackbarController {
    NOTICES.with(SnackbarController::clone)
}

/// Confirms an action on screen and to the screen reader.
pub fn notify(message: &str) {
    NOTICES.with(|notices| {
        // A repeated action answers at once instead of waiting in the queue.
        notices.dismiss();
        notices.show(SnackbarMessage::new(message));
    });
}

/// Code tab: the sample of the page and a copy action.
pub fn code_tab(page: &Page) -> Vec<Box<dyn Widget>> {
    let mut out: Vec<Box<dyn Widget>> = Vec::new();
    let mut bar = wrap(GAP_INLINE);
    bar.style.justify_content = Some(iron_engine_ui::layout::JustifyContent::SpaceBetween);
    bar.add_child(muted(tr("How to build it"), TypeRole::LabelLarge));
    if page.code_snippet.is_empty() {
        out.push(Box::new(bar));
        out.push(Box::new(muted(
            tr("This page has no code sample."),
            TypeRole::BodyMedium,
        )));
        return out;
    }
    bar.add_child(copy_button(page.code_snippet));
    out.push(Box::new(bar));
    out.push(Box::new(code_view(tr("example.rs"), page.code_snippet)));
    out
}

/// Accessibility tab: components and their roles, keyboard rows.
pub fn a11y_tab(page: &Page) -> Vec<Box<dyn Widget>> {
    let mut out: Vec<Box<dyn Widget>> = Vec::new();
    let used = components_used(page);
    if !used.is_empty() {
        out.push(Box::new(muted(
            tr("Components on this page (library catalog)"),
            TypeRole::LabelLarge,
        )));
        let mut chips = wrap(GAP_INLINE);
        for info in used {
            chips.add_child(Md3Chip::assist(format!(
                "{} · {} · {}",
                info.name,
                info.category.label(),
                info.platform.label()
            )));
        }
        out.push(Box::new(chips));
    }
    out.push(Box::new(muted(
        tr("Keyboard on this page (APG patterns of the library)"),
        TypeRole::LabelLarge,
    )));
    for (keys, effect) in page.keyboard_notes() {
        let mut row = wrap(12.0);
        row.add_child(Md3Chip::assist(tr(keys)));
        row.add_child(text(tr(effect), TypeRole::BodyMedium));
        out.push(Box::new(row));
    }
    out.push(Box::new(muted(
        tr(
            "Every control exposes its name, role and state to the accessibility tree; \
         the visible focus follows the theme and the contrast.",
        ),
        TypeRole::BodySmall,
    )));
    out
}

/// Related tab: the other pages of the same category; `open` navigates.
pub fn related_tab(
    page: &Page,
    open: impl Fn(GallerySection, &'static str) + Clone + 'static,
) -> Vec<Box<dyn Widget>> {
    let mut out: Vec<Box<dyn Widget>> = Vec::new();
    out.push(Box::new(muted(
        if is_pt() {
            format!("Outras páginas de {}", tr(page.category))
        } else {
            format!("Other pages in {}", page.category)
        },
        TypeRole::LabelLarge,
    )));
    // 32 dp chips 16 dp apart: 48 dp from one row to the next.
    let mut chips = wrap(16.0);
    let mut count = 0;
    for other in get_catalog()
        .into_iter()
        .filter(|o| o.category == page.category && o.id != page.id)
    {
        let open = open.clone();
        let (section, id) = (other.section, other.id);
        chips.add_child(
            Md3Chip::suggestion(tr(other.title))
                .with_leading_icon(Md3IconPaths::ARROW_FORWARD)
                .with_on_click(move || open(section, id)),
        );
        count += 1;
    }
    if count == 0 {
        out.push(Box::new(muted(
            tr("No other page in this category."),
            TypeRole::BodyMedium,
        )));
    } else {
        out.push(Box::new(chips));
    }
    out
}

// ------------------------------------------------------------- playground

/// Interactive playground: a live stage rebuilt from the property signals,
/// a properties panel and the code those properties produce.
///
/// The stage and the code are `DynamicView`s keyed on the values the
/// closures read, so nothing runs while the properties stay the same.
pub struct Playground {
    stage: Box<dyn Widget>,
    properties: FlexContainer,
    code: Option<Box<dyn Widget>>,
}

impl Playground {
    /// `key` reads the property signals; `build` makes the widget for them.
    pub fn new<K: PartialEq + Clone + 'static>(
        key: impl Fn() -> K + 'static,
        build: impl Fn(&K) -> Box<dyn Widget> + 'static,
    ) -> Self {
        let mut stage = DynamicView::new(key, move |k| vec![build(k)]);
        stage.style.align_items = Some(iron_engine_ui::layout::AlignItems::Center);
        stage.style.justify_content = Some(iron_engine_ui::layout::JustifyContent::Center);
        let mut properties = column(12.0);
        properties.add_child(text(tr("Properties"), TypeRole::TitleSmall));
        Self {
            stage: Box::new(stage),
            properties,
            code: None,
        }
    }

    /// On/off property.
    pub fn switch(mut self, label: &str, value: Signal<bool>) -> Self {
        let mut row = FlexContainer::row();
        row.style = row
            .style
            .with_gap(12.0)
            .with_align_items(iron_engine_ui::layout::AlignItems::Center)
            .with_justify_content(iron_engine_ui::layout::JustifyContent::SpaceBetween);
        row.add_child(text(label, TypeRole::BodyMedium));
        let mut switch = Md3Switch::new(value);
        switch.label = Some(label.to_owned());
        row.add_child(switch);
        self.properties.add_child(row);
        self
    }

    /// One-of-many property.
    pub fn select(mut self, label: &str, options: &[&str], value: Signal<usize>) -> Self {
        let mut select = Md3Select::new(label, options.to_vec());
        let _ = select.set_selected_index(value.try_get());
        self.properties
            .add_child(select.with_on_change(move |selected| {
                if let Some(&index) = selected.first() {
                    value.set(index);
                }
            }));
        self
    }

    /// Numeric property.
    pub fn slider(mut self, label: &str, min: f32, max: f32, value: Signal<f32>) -> Self {
        let current = value.try_get().unwrap_or(min);
        self.properties.add_child(
            Md3Slider::new(label, min, max, current)
                .with_value_formatter(|v| format!("{v:.0}"))
                .with_on_change(move |v| value.set(v)),
        );
        self
    }

    /// Live code: `code` reads the same signals as the stage.
    pub fn code(mut self, code: impl Fn() -> String + 'static) -> Self {
        let view = DynamicView::new(code, |code: &String| {
            vec![
                Box::new(copy_button(code.clone())) as Box<dyn Widget>,
                Box::new(code_view("playground.rs", code)),
            ]
        });
        self.code = Some(Box::new(view));
        self
    }

    pub fn build(self) -> Box<dyn Widget> {
        let mut root = column(GAP_PAGE);
        let mut top = FlexContainer::row();
        top.style = top.style.with_gap(GAP_PAGE);
        top.style.wrap = iron_engine_ui::layout::FlexWrap::Wrap;
        let mut stage_style = FlexDivStyle::col()
            .with_padding_all(24.0)
            .with_align_items(iron_engine_ui::layout::AlignItems::Center)
            .with_justify_content(iron_engine_ui::layout::JustifyContent::Center);
        stage_style.flex_grow = 1.0;
        stage_style.min_width = CssValue::Dp(280.0);
        stage_style.min_height = CssValue::Dp(200.0);
        let mut stage = Md3Card::new(CardVariant::Outlined)
            .with_style(
                iron_engine_ui::design::app_style::StyleOverride::NONE.radii(
                    iron_engine_ui::design::tokens::CornerRadius4::all(PANEL_RADIUS),
                ),
            )
            .with_hover_lift(false)
            .with_layout_style(stage_style);
        stage.add_child_box(self.stage);
        top.add_child(stage);
        let mut props_style = FlexDivStyle::col()
            .with_width(CssValue::Dp(280.0))
            .with_padding_all(16.0);
        props_style.flex_shrink = 0.0;
        let mut props = Md3Card::new(CardVariant::Filled)
            .with_color_role(iron_engine_ui::design::ColorRole::SurfaceContainer)
            .with_style(
                iron_engine_ui::design::app_style::StyleOverride::NONE.radii(
                    iron_engine_ui::design::tokens::CornerRadius4::all(PANEL_RADIUS),
                ),
            )
            .with_hover_lift(false)
            .with_layout_style(props_style);
        props.add_child(self.properties);
        top.add_child(props);
        root.add_child(top);
        if let Some(code) = self.code {
            root.add_child(muted(tr("Generated code"), TypeRole::LabelLarge));
            root.add_child_box(code);
        }
        Box::new(root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_has_the_fixed_tabs() {
        for page in get_catalog() {
            let tabs = tabs_for(&page);
            assert_eq!(tabs.first(), Some(&PageTab::Example), "{}", page.id);
            assert!(tabs.contains(&PageTab::Code) && tabs.contains(&PageTab::Related));
            assert_eq!(
                tabs.contains(&PageTab::Playground),
                page.playground.is_some()
            );
        }
    }

    #[test]
    fn components_used_reads_the_library_catalog() -> Result<(), String> {
        let page = get_catalog()
            .into_iter()
            .find(|p| p.id == "buttons")
            .ok_or("buttons")?;
        let names: Vec<&str> = components_used(&page).iter().map(|c| c.name).collect();
        assert!(names.contains(&"Md3Button"), "{names:?}");
        Ok(())
    }
}
#[cfg(test)]
mod swatch_tests {
    use super::*;
    use iron_engine_ui::core::accessibility::AccessibleNode;
    use iron_engine_ui::layout::LayoutRect;

    /// A color sample is a painted box with a name, not a row of characters.
    #[test]
    fn a_swatch_is_a_named_image_painted_with_its_color() {
        let color = Argb::from_rgb(0x67, 0x50, 0xA4);
        let sample = swatch(color, "primary", 40.0, 20.0);
        let node: Option<AccessibleNode> = sample.accessible_node(LayoutRect::default());
        assert_eq!(
            node.map(|n| (n.role, n.label)),
            Some((AccessibilityRole::Image, Some("primary".to_owned())))
        );
        let painted = sample.children().iter().find_map(|c| {
            c.as_any()
                .downcast_ref::<Md3Surface>()
                .and_then(|s| s.bg_color)
        });
        assert_eq!(painted, Some(color));
    }
}
