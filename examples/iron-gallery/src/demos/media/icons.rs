//! Icon data/presets and composition through public library components only.
use crate::catalog::GallerySection;
use crate::demos::common::wrap_row;
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::template::{section, Playground};
use iron_engine_ui::prelude::*;
pub const PAGE: Page = Page::new("icons",build_icons_demo,GallerySection::Components,"Media and icons","Material icons","Official Material Symbols catalog: search, styles, sizes and selection.","if let Some(symbol) = find_symbol(\"home\") {\n    let icon = Md3Icon::from_symbol(symbol).with_size(32.0);\n}").with_playground(build_icon_playground);

/// Icons offered by the playground (all exist in the Material Symbols catalog).
const ICON_NAMES: [&str; 5] = ["home", "settings", "favorite", "search", "star"];
/// Color roles of the icon: primary, secondary and tertiary.
const ROLE_OPTIONS: [&str; 3] = ["Primary", "Secondary", "Tertiary"];

/// Playground: catalog icon, size and color role.
pub fn build_icon_playground() -> Box<dyn Widget> {
    let symbol = Signal::new(0usize);
    let size = Signal::new(32.0f32);
    let role = Signal::new(0usize);
    let key = move || {
        (
            symbol.try_get().unwrap_or(0),
            size.try_get().unwrap_or(32.0),
            role.try_get().unwrap_or(0),
        )
    };
    Playground::new(key, |&(symbol, size, role)| -> Box<dyn Widget> {
        let name = ICON_NAMES.get(symbol).copied().unwrap_or(ICON_NAMES[0]);
        match find_symbol(name) {
            Some(found) => {
                let icon = Md3Icon::from_symbol(found).with_size(size);
                let icon = match role {
                    1 => icon.with_color_role(iron_engine_ui::design::ColorRole::Secondary),
                    2 => icon.with_color_role(iron_engine_ui::design::ColorRole::Tertiary),
                    _ => icon.with_color_role(iron_engine_ui::design::ColorRole::Primary),
                };
                Box::new(icon)
            }
            None => Box::new(Md3Text::new(tr("Icon unavailable."))),
        }
    })
    .select(tr("Icon"), &ICON_NAMES, symbol)
    .slider(tr("Size"), 16.0, 64.0, size)
    .select(
        tr("Color"),
        &[
            tr(ROLE_OPTIONS[0]),
            tr(ROLE_OPTIONS[1]),
            tr(ROLE_OPTIONS[2]),
        ],
        role,
    )
    .code(move || {
        let (symbol, size, role) = key();
        let name = ICON_NAMES.get(symbol).copied().unwrap_or(ICON_NAMES[0]);
        let field = match role {
            1 => "Secondary",
            2 => "Tertiary",
            _ => "Primary",
        };
        format!(
            "let icon = Md3Icon::from_symbol(find_symbol(\"{name}\")?)\n    .with_color_role(ColorRole::{field})\n    .with_size({size:.0}.0);"
        )
    })
    .build()
}

const PAGE_SIZE: usize = 24;
#[derive(Debug, Clone, PartialEq)]
struct State {
    query: String,
    pagination: Pagination,
    size: u32,
    style: MaterialSymbolStyle,
    selected: Option<&'static MaterialSymbol>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            query: String::new(),
            pagination: Pagination::new(PAGE_SIZE, MATERIAL_SYMBOLS.len()),
            size: 32,
            style: MaterialSymbolStyle::Outlined,
            selected: find_symbol("home"),
        }
    }
}
impl State {
    fn query_of(value: &str) -> String {
        value.trim().to_ascii_lowercase().replace(' ', "_")
    }
    fn search(&mut self, value: &str) {
        let query = Self::query_of(value);
        if query != self.query {
            self.query = query;
            self.pagination.set_page(0);
            let total = MATERIAL_SYMBOLS
                .iter()
                .filter(|s| s.name.contains(&self.query))
                .count();
            self.pagination.set_total(total);
        }
    }
    fn next(&mut self) {
        self.pagination.next_page();
    }
}
fn selection(
    label: &str,
    width: f32,
    selected: impl Fn() -> bool + 'static,
    activate: impl Fn() + 'static,
) -> Md3SelectableTile {
    let mut tile = Md3SelectableTile::new(label)
        .with_child(
            Md3Text::new(label)
                .with_font_size(14, 20.0)
                .with_overflow(TextOverflow::Ellipsis),
        )
        .with_selected_when(selected)
        .with_on_activate(activate);
    tile.style_mut().width = CssValue::Dp(width);
    tile.style_mut().height = CssValue::Dp(48.0);
    tile.style_mut().min_height = CssValue::Dp(48.0);
    tile.style_mut().padding_top = CssValue::Dp(8.0);
    tile.style_mut().padding_bottom = CssValue::Dp(8.0);
    tile
}
pub fn build_icons_demo() -> Box<dyn Widget> {
    // The state is a signal, so the views keyed by it and the tiles
    // that read it are told of every change (a `RefCell` told nobody: the
    // views were read again on every layout pass and the page never rested).
    let state = Signal::new(State::default());
    let mut root = FlexContainer::col();
    root.style = root.style.with_gap(12.0);
    let st = state;
    root.add_child(StateObserver::new(
        Md3TextField::new(tr("Search icon")).with_placeholder("home, settings, arrow..."),
        move |input| {
            // The projection runs on every event and layout: write only a
            // new query, so an unchanged one notifies nobody.
            if st.get_untracked().query != State::query_of(input.value()) {
                st.update(|s| s.search(input.value()));
            }
        },
    ));
    let mut styles = wrap_row(8.0);
    for (label, style) in [
        ("Outlined", MaterialSymbolStyle::Outlined),
        ("Rounded", MaterialSymbolStyle::Rounded),
        ("Sharp", MaterialSymbolStyle::Sharp),
    ] {
        let (select, read) = (state, state);
        styles.add_child(selection(
            label,
            120.0,
            move || read.with(|s| s.style == style),
            move || select.update(|s| s.style = style),
        ));
    }
    root.add_child(section(tr("Style"), "", styles));
    let mut sizes = wrap_row(8.0);
    for size in [16, 24, 32, 48] {
        let (select, read) = (state, state);
        sizes.add_child(selection(
            &format!("{size} dp"),
            84.0,
            move || read.with(|s| s.size == size),
            move || select.update(|s| s.size = size),
        ));
    }
    root.add_child(section(tr("Size"), "", sizes));
    let mut pages = wrap_row(8.0);
    let st = state;
    pages.add_child(
        Md3Button::new(tr("Previous page"), ButtonVariant::Text).with_on_click(move || {
            st.update(|s| {
                s.pagination.previous_page();
            })
        }),
    );
    let st = state;
    pages.add_child(
        Md3Button::new(tr("Next page"), ButtonVariant::Text)
            .with_on_click(move || st.update(State::next)),
    );
    root.add_child(pages);
    let st = state;
    root.add_child(DynamicView::new(move ||st.get(),move |s:&State| {
        let mut items:Vec<Box<dyn Widget>>=vec![Box::new(Md3Text::new(if is_pt() {format!("{} resultados · página {} / {} · {:?} · {} dp",s.pagination.total_items(),s.pagination.page()+1,s.pagination.page_count(),s.style,s.size)} else {format!("{} results · page {} / {} · {:?} · {} dp",s.pagination.total_items(),s.pagination.page()+1,s.pagination.page_count(),s.style,s.size)}))];
        if let Some(symbol)=s.selected {
            let mut info=FlexContainer::col();info.style=info.style.with_gap(8.0);
            info.add_child(Md3Text::new(symbol.name).with_font_size(18,24.0));
            info.add_child(Md3Text::new(format!("U+{:04X}",symbol.codepoint as u32)).with_font_size(12,18.0));
            let mut row=FlexContainer::row();row.style=row.style.with_gap(16.0);
            row.add_child(Md3Icon::from_symbol(symbol).with_theme_color().with_symbol_style(s.style).with_size(64.0));row.add_child(info);
            items.push(Box::new(row));
            items.push(Box::new(Md3Text::new(format!("find_symbol(\"{}\")",symbol.name)).with_font_size(13,20.0)));
            items.push(Box::new(Md3Text::new(format!("Md3Icon::from_symbol(symbol).with_theme_color().with_symbol_style(MaterialSymbolStyle::{:?}).with_size({}.0)",s.style,s.size)).with_font_size(13,20.0)));
        }
        items
    }));
    let st = state;
    let grid_state = state;
    let mut grid = DynamicView::new(
        move || {
            let s = st.get();
            (s.query, s.pagination, s.size, s.style)
        },
        move |key: &(String, Pagination, u32, MaterialSymbolStyle)| {
            let mut items: Vec<Box<dyn Widget>> = Vec::new();
            for symbol in MATERIAL_SYMBOLS
                .iter()
                .filter(|s| s.name.contains(&key.0))
                .skip(key.1.visible_range().start)
                .take(key.1.visible_range().len())
            {
                let (select, read) = (grid_state, grid_state);
                let mut tile = Md3SelectableTile::new(symbol.name)
                    .with_child(
                        Md3Icon::from_symbol(symbol)
                            .with_theme_color()
                            .with_symbol_style(key.3)
                            .with_size(key.2 as f32),
                    )
                    .with_child(
                        Md3Text::new(symbol.name.replace('_', " "))
                            .with_font_size(11, 16.0)
                            .with_overflow(TextOverflow::Ellipsis),
                    )
                    .with_selected_when(move || read.with(|s| s.selected == Some(symbol)))
                    .with_on_activate(move || select.update(|s| s.selected = Some(symbol)));
                tile.style_mut().max_width = CssValue::Percent(100.0);
                items.push(Box::new(tile));
            }
            if items.is_empty() {
                items.push(Box::new(Md3Text::new(tr("No icon found."))));
            }
            items
        },
    );
    grid.style = FlexDivStyle::row().with_gap(12.0);
    grid.style.flex_shrink = 0.0;
    grid.style.wrap = iron_engine_ui::layout::FlexWrap::Wrap;
    root.add_child(section(tr("Catalog"), "", grid));
    Box::new(root)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composed_catalog_search_and_family_use_public_widgets() -> Result<(), String> {
        use iron_engine_ui::{
            core::{interaction::InteractionManager, widget::RenderOutput},
            js::events::{DomEvent, DomEventKind},
            layout::LayoutEngine,
        };
        use std::collections::HashMap;
        let mut root = build_icons_demo();
        let mut engine = LayoutEngine::new();
        let (mut p, mut text, mut overlay, mut overlay_text, mut hits, mut boxes) = (
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            HashMap::new(),
        );
        let mut draw = |root: &mut Box<dyn Widget>| {
            render_widget_tree(
                root,
                &mut engine,
                &CssContext::new(800.0, 1200.0),
                &ThemeManager::default(),
                800.0,
                1200.0,
                &mut RenderOutput::new(
                    &mut p,
                    &mut text,
                    &mut overlay,
                    &mut overlay_text,
                    &mut hits,
                    &mut boxes,
                ),
            );
            (text.clone(), hits.clone(), boxes.clone())
        };
        let (text, hits, boxes) = draw(&mut root);
        assert_eq!(
            text.iter().filter(|c| c.material_symbol.is_some()).count(),
            PAGE_SIZE + 1
        );
        let input = root.children()[0].id();
        let input_rect = boxes[&input];
        let point = LogicalPoint::new(input_rect.x + 20.0, input_rect.y + 24.0);
        let mut manager = InteractionManager::new();
        manager.on_pointer_down(point, 0, &hits, &mut root, &boxes);
        manager.on_pointer_up(point, 0, &hits, &mut root, &boxes);
        assert_ne!(
            manager.dispatch_key_event(
                &DomEvent::new(DomEventKind::TextInput("home".into())),
                &mut root,
                &boxes
            ),
            EventResponse::Ignored
        );
        let (text, hits, boxes) = draw(&mut root);
        let expected = MATERIAL_SYMBOLS
            .iter()
            .filter(|s| s.name.contains("home"))
            .count();
        assert!(text
            .iter()
            .any(|c| c.text.starts_with(&format!("{expected} results"))));
        assert_eq!(
            text.iter().filter(|c| c.material_symbol.is_some()).count(),
            expected.min(PAGE_SIZE) + 1
        );
        let sharp = text
            .iter()
            .find(|c| c.text == "Sharp")
            .ok_or("Sharp label")?;
        let point = LogicalPoint::new(sharp.x + 3.0, sharp.baseline_y - 5.0);
        let family_id = InteractionManager::hit_test(&hits, point)
            .ok_or("Sharp tile")?
            .id;
        manager.on_pointer_down(point, 0, &hits, &mut root, &boxes);
        manager.on_pointer_up(point, 0, &hits, &mut root, &boxes);
        let (text, _, boxes) = draw(&mut root);
        assert!(text
            .iter()
            .filter_map(|c| c.material_symbol)
            .all(|(_, style)| style == MaterialSymbolStyle::Sharp));
        assert_eq!(manager.focused_widget, Some(family_id));
        assert!(boxes.contains_key(&family_id));
        Ok(())
    }
    #[test]
    fn playground_icon_draws_the_selected_symbol() -> Result<(), String> {
        use crate::demos::common::test_frame::Frame;
        let mut root = build_icon_playground();
        let mut f = Frame::default();
        f.draw(&mut root);
        let symbols = f
            .text
            .iter()
            .filter(|c| c.material_symbol.is_some())
            .count();
        assert_eq!(symbols, 1, "the stage draws one icon");
        Ok(())
    }
    #[test]
    fn search_resets_pagination_and_pages_are_bounded() {
        let mut state = State::default();
        state.pagination.set_page(12);
        state.search(" HOME ");
        assert_eq!(state.query, "home");
        assert_eq!(state.pagination.page(), 0);
        assert!(state.pagination.total_items() > 0);
        for _ in 0..500 {
            state.next();
        }
        assert!(state.pagination.page() < state.pagination.page_count());
        state.search("no-such-material-symbol-xyz");
        assert_eq!(state.pagination.total_items(), 0);
        state.next();
        assert_eq!(state.pagination.page(), 0);
    }
}
