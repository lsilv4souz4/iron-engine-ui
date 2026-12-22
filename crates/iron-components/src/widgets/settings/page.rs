//! `Md3SettingsPage`: the widget built from a [`SettingsSchema`].

use std::rc::Rc;

use iron_engine_core::layout::NodeId;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::RetainedContainer;
use iron_engine_core::core::graph::{Owner, Signal};
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::prop::Prop;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::css::WindowSizeClass;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::UiStrings;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_icons::Md3IconPaths;

use super::schema::{
    SettingItem, SettingKind, SettingValue, SettingsSchema, SettingsSection, ValueRef,
};
use super::slot::Slot;
use crate::widgets::actions::{ButtonVariant, Md3Button};
use crate::widgets::empty_state::{EmptyStateVariant, Md3EmptyState};
use crate::widgets::inputs::{Md3Select, Md3TextField};
use crate::widgets::list::{ListItem, ListSelection, ListTrailing, Md3List};
use crate::widgets::scroll::Md3ScrollView;
use crate::widgets::selection::Md3Switch;
use crate::widgets::slider::Md3Slider;
use crate::widgets::text::Md3Text;

/// Width of the side list of sections in the expanded layout.
const NAV_WIDTH: f32 = 280.0;
/// Space between rows and around the content.
const PAD: f32 = 16.0;
/// Separator of a section path in search results ("Display › Advanced").
const PATH_SEPARATOR: &str = " › ";

/// The page's own state, shared with the closures of its controls.
#[derive(Clone, Copy)]
struct PageState {
    /// Search text.
    query: Signal<String>,
    /// Open subpages (section ids), innermost last.
    stack: Signal<Vec<String>>,
    /// Top-level section shown in the expanded layout.
    current: Signal<usize>,
    /// Expanded layout (side list of sections).
    expanded: Signal<bool>,
    /// Localized labels, refreshed when the locale changes.
    back: Signal<String>,
    reset_all: Signal<String>,
    reset_one: Signal<String>,
    no_results: Signal<String>,
}

impl PageState {
    fn new(owner: &Owner) -> Self {
        Self {
            query: Signal::new_in(owner, String::new()),
            stack: Signal::new_in(owner, Vec::new()),
            current: Signal::new_in(owner, 0),
            expanded: Signal::new_in(owner, false),
            back: Signal::new_in(owner, String::new()),
            reset_all: Signal::new_in(owner, String::new()),
            reset_one: Signal::new_in(owner, String::new()),
            no_results: Signal::new_in(owner, String::new()),
        }
    }

    fn set_strings(&self, s: &UiStrings) {
        self.back.set_if_changed(s.back.to_owned());
        self.reset_all
            .set_if_changed(s.settings_reset_all.to_owned());
        self.reset_one
            .set_if_changed(s.settings_reset_one.to_owned());
        self.no_results
            .set_if_changed(s.settings_no_results.to_owned());
    }

    /// Normalized search text, tracked.
    fn needle(&self) -> String {
        self.query.with(|q| q.trim().to_lowercase())
    }
}

/// A section flattened out of the schema, with what its visibility needs.
struct SectionInfo {
    id: String,
    /// Index among the top-level sections; `None` for a subpage.
    top: Option<usize>,
    /// "Parent › Child" path, shown in search results.
    path: String,
    /// Lowercase search text of each item.
    haystacks: Vec<String>,
}

impl SectionInfo {
    fn visible(&self, state: &PageState) -> bool {
        let needle = state.needle();
        if !needle.is_empty() {
            return self.haystacks.iter().any(|h| h.contains(&needle));
        }
        if let Some(open) = state.stack.with(|s| s.last().cloned()) {
            return open == self.id;
        }
        match self.top {
            Some(index) => !state.expanded.get() || state.current.get() == index,
            None => false,
        }
    }
}

/// A settings screen built from a [`SettingsSchema`].
///
/// Each item becomes an existing control bound to the item's signal
/// (`Md3Switch`, `Md3Select`, `Md3Slider`, `Md3TextField`, an `Md3List` row
/// for links), so changing a value updates the signal and repaints that
/// control only: the page is never rebuilt.
///
/// - **Layout.** Compact and medium windows show one list where sections
///   are headed groups; a link pushes its subpage (with a back button).
///   Expanded and wider windows add a side list of the top-level sections
///   next to the content pane.
/// - **Search.** The field on top filters items by title, description and
///   keywords across every section and subpage; matches are listed under
///   their section path, and an inline `Md3EmptyState` says when nothing
///   matched. Filtering only toggles the visibility of mounted rows.
/// - **Defaults.** "Restore defaults" resets every item that has a default;
///   a per-item "Restore default" button appears only while the value
///   differs from its default.
/// - **Accessibility.** The page is a group named `settings_label`, each
///   section a group named by its title, each control is named by its item
///   title and described by its description. Every control is reachable
///   with Tab and operated with its own keys.
///
/// - **Search highlight.** While searching, the matched part of every item
///   title and description is marked (a `tertiary_container` background),
///   in place: the texts, the choice label, the text field label and
///   supporting text, the link rows, and the section headings and search
///   paths. A change of the search only repaints, never relays out.
/// - **Scrolling.** The content pane scrolls by itself (a vertical
///   `Md3ScrollView` filling the page's height) and goes back to the top
///   when another section or subpage is shown; the side list of the
///   expanded layout has its own vertical scroll too. A page the app already put
///   in an `Md3ScrollView` still scrolls once: there the inner view takes
///   the content's height. [`with_scroll(false)`](Self::with_scroll) turns
///   the own scroll off.
///
/// ```
/// use iron_components::widgets::settings::{
///     Md3SettingsPage, SettingItem, SettingsSchema, SettingsSection,
/// };
/// use iron_engine_core::core::graph::Signal;
///
/// let dark = Signal::new(false);
/// let schema = SettingsSchema::new().with_section(
///     SettingsSection::new("display", "Display")
///         .with_item(SettingItem::toggle("dark", "Dark theme", dark).with_default(false)),
/// );
/// let page = Md3SettingsPage::new(schema);
/// # let _ = page;
/// ```
pub struct Md3SettingsPage {
    id: WidgetId,
    schema: Rc<SettingsSchema>,
    state: PageState,
    /// Owns the page's signals: freed with the page.
    _owner: Owner,
    strings: Option<&'static UiStrings>,
    search_id: WidgetId,
    back_id: WidgetId,
    /// The content pane sits in an own vertical `Md3ScrollView`.
    scroll: bool,
    /// Section and subpage shown at the last layout (top-level index, open
    /// subpage), to scroll back to the top when it changes.
    shown: Option<(usize, Option<String>)>,
    children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    retained: RetainedContainer,
}

impl std::fmt::Debug for Md3SettingsPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3SettingsPage")
            .field("id", &self.id)
            .field("sections", &self.schema.sections.len())
            .field("mounted", &self.strings.is_some())
            .finish_non_exhaustive()
    }
}

impl Md3SettingsPage {
    /// A page for `schema`. The controls are mounted in the first layout
    /// pass (the default texts come from the layout's locale).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(schema: SettingsSchema) -> Self {
        let owner = Owner::new();
        let state = PageState::new(&owner);
        Self {
            id: WidgetId::next(),
            schema: Rc::new(schema),
            state,
            _owner: owner,
            strings: None,
            search_id: WidgetId::next(),
            back_id: WidgetId::next(),
            scroll: true,
            shown: None,
            children: Vec::new(),
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
        }
    }

    with_id_builder!();

    /// Whether the content pane scrolls by itself (builder; default `true`).
    ///
    /// With `true` the page takes the height of its parent and its content
    /// (and the side list of the expanded layout) sits in a vertical
    /// `Md3ScrollView`. Inside a parent of unbounded
    /// height (an app that already wraps the page in an `Md3ScrollView`)
    /// that view takes the content's height and never scrolls, so there is
    /// still one scroll. `false` keeps the content at its natural height,
    /// for a page laid out inside another scrolling layout. Set it before
    /// the first layout.
    pub fn with_scroll(mut self, scroll: bool) -> Self {
        self.scroll = scroll;
        self
    }

    /// The schema the page was built from.
    pub fn schema(&self) -> &SettingsSchema {
        &self.schema
    }

    /// The search text (two-way with the search field); set it to search
    /// from code.
    pub fn query(&self) -> Signal<String> {
        self.state.query
    }

    /// Opens the subpage `section_id` (a section reached through a link).
    pub fn open_subpage(&self, section_id: impl Into<String>) {
        open(&self.state, section_id.into());
    }

    /// Closes the innermost subpage; false when none is open.
    pub fn back(&self) -> bool {
        go_back(&self.state)
    }

    /// Id of the innermost open subpage.
    pub fn open_section(&self) -> Option<String> {
        self.state.stack.with(|s| s.last().cloned())
    }

    /// Shows top-level section `index` in the expanded layout (and closes
    /// any subpage).
    pub fn select_section(&self, index: usize) {
        self.state.stack.set_if_changed(Vec::new());
        self.state.current.set_if_changed(index);
    }

    /// True when the last layout used the expanded layout (side list).
    pub fn is_expanded(&self) -> bool {
        self.state.expanded.get_untracked()
    }

    /// Restores every item that has a default; returns how many were reset.
    pub fn reset_all(&self) -> usize {
        self.schema.reset_all()
    }

    /// Id of the search field.
    pub fn search_field_id(&self) -> WidgetId {
        self.search_id
    }

    /// Id of the back button shown on a subpage.
    pub fn back_button_id(&self) -> WidgetId {
        self.back_id
    }

    /// Mounts every control once, in the first layout pass.
    fn assemble(&mut self, s: &'static UiStrings) {
        if self.strings.is_some() {
            return;
        }
        self.strings = Some(s);
        self.state.set_strings(s);
        let state = self.state;
        let schema = self.schema.clone();

        // Side list of the top-level sections (expanded layout only).
        let titles: Vec<ListItem> = schema
            .sections
            .iter()
            .map(|section| ListItem::new(section.title.clone()))
            .collect();
        let nav = Md3List::new(s.settings_label, titles)
            .with_selection(ListSelection::Single)
            .with_selected_indices(vec![0])
            .with_on_click(move |index| {
                state.query.set_if_changed(String::new());
                state.stack.set_if_changed(Vec::new());
                state.current.set_if_changed(index);
            });
        let mut nav_style = FlexDivStyle {
            flex_shrink: 0.0,
            ..FlexDivStyle::col()
                .with_width(CssValue::Dp(NAV_WIDTH))
                .with_padding_all(PAD * 0.5)
        };
        let nav: Box<dyn Widget> = if self.scroll {
            // Its own vertical scroll, like the content pane: bounded by the
            // page's height, or the list's height inside an app's scroll view.
            nav_style.height = CssValue::Percent(100.0);
            nav_style.min_height = CssValue::Dp(0.0);
            Box::new(Md3ScrollView::new(nav))
        } else {
            Box::new(nav)
        };
        let nav = Slot::col()
            .with_style(nav_style)
            .visible_when(Prop::derived(move || state.expanded.get()))
            .child_box(nav);

        // Header: back button (on a subpage) and the search field.
        let back = Md3Button::new(state.back, ButtonVariant::Text)
            .with_id(self.back_id)
            .with_icon(Md3IconPaths::ARROW_BACK)
            .with_on_click(move || {
                go_back(&state);
            });
        let back = Slot::col()
            .visible_when(Prop::derived(move || {
                state.needle().is_empty() && state.stack.with(|s| !s.is_empty())
            }))
            .child(back);
        let search = Md3TextField::new(s.settings_search)
            .with_id(self.search_id)
            .with_leading_icon(Md3IconPaths::SEARCH)
            .with_value(state.query);
        let header = Slot::row()
            .with_style(
                FlexDivStyle::row()
                    .with_align_items(iron_engine_core::layout::AlignItems::Center)
                    .with_gap(8.0)
                    .with_padding(0.0, 0.0, PAD, 0.0),
            )
            .child(back)
            .child(grow(vec![Box::new(search)]));

        let mut content = FlexContainer::col();
        content.style = FlexDivStyle {
            flex_grow: 1.0,
            flex_shrink: 1.0,
            min_width: CssValue::Dp(0.0),
            ..FlexDivStyle::col().with_padding_all(PAD)
        };
        content.add_child(header);

        let mut sections = Vec::new();
        for (index, section) in schema.sections.iter().enumerate() {
            flatten(section, Some(index), &[], &mut sections);
        }
        let mut all_haystacks = Vec::new();
        for (section, info) in &sections {
            all_haystacks.extend(info.haystacks.iter().cloned());
            content.add_child(build_section(section, info.clone(), state));
        }

        // "No results": shown while a search matches nothing.
        let all_haystacks = Rc::new(all_haystacks);
        let empty = Md3EmptyState::new(state.no_results)
            .with_variant(EmptyStateVariant::Inline)
            .with_icon("search_off");
        content.add_child(
            Slot::col()
                .visible_when(Prop::derived(move || {
                    let needle = state.needle();
                    !needle.is_empty() && !all_haystacks.iter().any(|h| h.contains(&needle))
                }))
                .child(empty),
        );

        // "Restore defaults".
        let defaults: Vec<(ValueRef, SettingValue)> = schema
            .all_items()
            .into_iter()
            .filter_map(|item| Some((item.kind.value_ref()?, item.default.clone()?)))
            .collect();
        if !defaults.is_empty() {
            let reset =
                Md3Button::new(state.reset_all, ButtonVariant::Text).with_on_click(move || {
                    for (target, value) in &defaults {
                        target.write(value);
                    }
                });
            let mut footer = FlexContainer::row();
            footer.style = FlexDivStyle::row()
                .with_justify_content(iron_engine_core::layout::JustifyContent::FlexEnd);
            footer.add_child(reset);
            content.add_child(footer);
        }

        let content: Box<dyn Widget> = if self.scroll {
            // Own vertical scroll: the pane takes the page's height; with an
            // unbounded height (the page inside the app's own scroll view)
            // it takes the content's height and does not scroll.
            let mut view = Md3ScrollView::new(content);
            view.style = FlexDivStyle {
                flex_grow: 1.0,
                flex_shrink: 1.0,
                min_width: CssValue::Dp(0.0),
                ..FlexDivStyle::col().with_height(CssValue::Percent(100.0))
            };
            Box::new(view)
        } else {
            Box::new(content)
        };
        self.children = vec![Box::new(nav), content];
    }

    /// Back to the top of the content when another section or subpage is
    /// shown (the scroll offset belongs to what was on screen).
    fn follow_view(&mut self) {
        let view = (
            self.state.current.get_untracked(),
            self.state.stack.get_untracked().last().cloned(),
        );
        if self.shown.as_ref() == Some(&view) {
            return;
        }
        let first = self.shown.is_none();
        self.shown = Some(view);
        if first {
            return;
        }
        if let Some(scroll) = self
            .children
            .get_mut(1)
            .and_then(|c| c.as_any_mut().downcast_mut::<Md3ScrollView>())
        {
            scroll.scroll_to(0.0);
        }
    }

    /// Follows a locale change after mounting: labels are signals, the
    /// search field label is set in place.
    fn follow_locale(&mut self, s: &'static UiStrings) {
        if self.strings.is_some_and(|old| std::ptr::eq(old, s)) {
            return;
        }
        self.strings = Some(s);
        self.state.set_strings(s);
        let id = self.search_id;
        for child in &mut self.children {
            if let Some(field) = find_mut(child.as_mut(), id) {
                if let Some(field) = field.downcast_mut::<Md3TextField>() {
                    field.set_label(s.settings_search.to_owned());
                }
            }
        }
    }

    fn flex_style(&self) -> FlexDivStyle {
        let style = FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_align_items(iron_engine_core::layout::AlignItems::FlexStart);
        if !self.scroll {
            return style;
        }
        // The height of the parent (bounded: the content scrolls inside;
        // unbounded: the content's height), shrinking next to siblings.
        FlexDivStyle {
            flex_shrink: 1.0,
            min_height: CssValue::Dp(0.0),
            ..style.with_height(CssValue::Percent(100.0))
        }
    }
}

/// Pushes `id` on the subpage stack and leaves the search.
fn open(state: &PageState, id: String) {
    state.query.set_if_changed(String::new());
    state.stack.update(|stack| stack.push(id));
}

fn go_back(state: &PageState) -> bool {
    let mut popped = false;
    if state.stack.with(|s| !s.is_empty()) {
        state.stack.update(|stack| popped = stack.pop().is_some());
    }
    popped
}

/// Depth first walk of the sections, subpages after their parent.
fn flatten<'a>(
    section: &'a SettingsSection,
    top: Option<usize>,
    parents: &[String],
    out: &mut Vec<(&'a SettingsSection, Rc<SectionInfo>)>,
) {
    let mut path: Vec<String> = parents.to_vec();
    path.push(section.title.clone());
    out.push((
        section,
        Rc::new(SectionInfo {
            id: section.id.clone(),
            top,
            path: path.join(PATH_SEPARATOR),
            haystacks: section.items.iter().map(SettingItem::haystack).collect(),
        }),
    ));
    for item in &section.items {
        if let Some(page) = item.kind.subpage() {
            flatten(page, None, &path, out);
        }
    }
}

/// A column that takes the free width of a row.
#[cfg_attr(feature = "inspector", track_caller)]
fn grow(children: Vec<Box<dyn Widget>>) -> FlexContainer {
    let mut column = FlexContainer::col();
    column.style = FlexDivStyle {
        flex_grow: 1.0,
        flex_shrink: 1.0,
        min_width: CssValue::Dp(0.0),
        ..FlexDivStyle::col()
    };
    column.children = children;
    column
}

const MUTED: md3_design::ColorRole = md3_design::ColorRole::OnSurfaceVariant;

/// Title and description of an item; both mark the search matches.
fn texts(item: &SettingItem, state: PageState) -> Vec<Box<dyn Widget>> {
    let mut out: Vec<Box<dyn Widget>> = vec![Box::new(
        Md3Text::new(item.title.clone())
            .with_role(TypeRole::BodyLarge)
            .with_search_highlight(state.query),
    )];
    if let Some(description) = &item.description {
        out.push(Box::new(
            Md3Text::new(description.clone())
                .with_role(TypeRole::BodyMedium)
                .with_color_role(MUTED)
                .with_search_highlight(state.query),
        ));
    }
    out
}

/// One section: heading (its path while searching), description and rows.
#[cfg_attr(feature = "inspector", track_caller)]
fn build_section(section: &SettingsSection, info: Rc<SectionInfo>, state: PageState) -> Slot {
    let heading = {
        let (title, path) = (section.title.clone(), info.path.clone());
        Prop::derived(move || {
            if state.needle().is_empty() {
                title.clone()
            } else {
                path.clone()
            }
        })
    };
    let visible = {
        let info = info.clone();
        Prop::derived(move || info.visible(&state))
    };
    let mut slot = Slot::col()
        .with_style(FlexDivStyle::col().with_padding(0.0, 0.0, PAD, 0.0))
        .group(section.title.clone())
        .visible_when(visible)
        .child(
            Md3Text::new(heading)
                .with_role(TypeRole::TitleMedium)
                .with_heading_level(2)
                // The section title, or its path while searching: the
                // matched part is marked too.
                .with_search_highlight(state.query),
        );
    if let Some(description) = &section.description {
        slot = slot.child(
            Md3Text::new(description.clone())
                .with_role(TypeRole::BodyMedium)
                .with_color_role(MUTED),
        );
    }
    for (item, haystack) in section.items.iter().zip(info.haystacks.iter().cloned()) {
        let row = build_row(item, state);
        let visible = Prop::derived(move || {
            let needle = state.needle();
            needle.is_empty() || haystack.contains(&needle)
        });
        slot = slot.child(row.visible_when(visible));
    }
    slot
}

/// The "Restore default" button of an item, shown while the value differs
/// from the default; `None` when the item has no default.
fn reset_button(item: &SettingItem, state: PageState) -> Option<Slot> {
    let target = item.kind.value_ref()?;
    let default = item.default.clone()?;
    let differs = {
        let default = default.clone();
        Prop::derived(move || target.read(true) != default)
    };
    let title = item.title.clone();
    let button = Md3Button::new(state.reset_one, ButtonVariant::Text)
        .with_accessible_label(Prop::derived(move || {
            format!("{} – {}", state.reset_one.get(), title)
        }))
        .with_on_click(move || {
            target.write(&default);
        });
    Some(Slot::col().visible_when(differs).child(button))
}

/// One item row, mapped to the existing control of its kind.
#[cfg_attr(feature = "inspector", track_caller)]
fn build_row(item: &SettingItem, state: PageState) -> Slot {
    let description = item.description.clone().unwrap_or_default();
    let mut row = Slot::row().with_style(
        FlexDivStyle::row()
            .with_align_items(iron_engine_core::layout::AlignItems::Center)
            .with_gap(8.0)
            .with_padding(PAD * 0.5, 0.0, PAD * 0.5, 0.0),
    );
    match &item.kind {
        SettingKind::Toggle(value) => {
            row = row.child(grow(texts(item, state))).child(
                Md3Switch::new(*value)
                    .with_label(item.title.clone())
                    .with_accessible_description(description),
            );
        }
        SettingKind::Slider { range, step, value } => {
            let (min, max) = (*range.start(), *range.end());
            let steps = if *step > 0.0 && max > min {
                (((max - min) / step).round() as u32).saturating_sub(1)
            } else {
                0
            };
            let slider = Md3Slider::new(item.title.clone(), min, max, *value)
                .with_steps(steps)
                .with_accessible_description(description);
            let mut column = texts(item, state);
            column.push(Box::new(slider));
            row = row.child(grow(column));
        }
        SettingKind::Choice { options, selected } => {
            let picked = *selected;
            let mut select = Md3Select::new(item.title.clone(), options.iter().cloned())
                .with_accessible_description(description)
                .with_search_highlight(state.query)
                .with_on_change(move |selected| {
                    if let Some(&index) = selected.first() {
                        picked.set_if_changed(index);
                    }
                });
            let _ = select.set_selected_index(Some(selected.get_untracked()));
            let mut column: Vec<Box<dyn Widget>> = vec![Box::new(
                Slot::col().choice(Prop::from(*selected)).child(select),
            )];
            if let Some(text) = &item.description {
                column.push(Box::new(
                    Md3Text::new(text.clone())
                        .with_role(TypeRole::BodySmall)
                        .with_color_role(MUTED)
                        .with_search_highlight(state.query),
                ));
            }
            row = row.child(grow(column));
        }
        SettingKind::Text(value) => {
            let mut field = Md3TextField::new(item.title.clone())
                .with_value(*value)
                .with_search_highlight(state.query);
            if let Some(text) = &item.description {
                field = field.with_supporting_text(text.clone());
            }
            row = row.child(grow(vec![Box::new(field)]));
        }
        SettingKind::Link { page, on_click } => {
            let mut entry = ListItem::new(item.title.clone())
                .with_trailing(ListTrailing::Icon(Md3IconPaths::ARROW_FORWARD));
            if let Some(text) = &item.description {
                entry = entry.with_supporting(text.clone());
            }
            let (target, on_click) = (page.id.clone(), on_click.clone());
            let list = Md3List::new(item.title.clone(), vec![entry])
                .with_search_highlight(state.query)
                .with_on_click(move |_| {
                    if let Some(callback) = &on_click {
                        callback();
                    }
                    open(&state, target.clone());
                });
            row = row.child(grow(vec![Box::new(list)]));
        }
        SettingKind::Custom(build) => {
            let mut column = texts(item, state);
            column.push(build());
            row = row.child(grow(column));
        }
    }
    if let Some(reset) = reset_button(item, state) {
        row = row.child(reset);
    }
    row
}

/// The descendant with `id`, searching hidden slots too.
fn find_mut<'a>(
    widget: &'a mut (dyn Widget + 'static),
    id: WidgetId,
) -> Option<&'a mut (dyn Widget + 'static)> {
    if widget.id() == id {
        return Some(widget);
    }
    let mut found: Option<&'a mut (dyn Widget + 'static)> = None;
    widget.visit_children_mut(&mut |child| {
        if found.is_none() {
            found = find_mut(child, id);
        }
    });
    found
}

impl Widget for Md3SettingsPage {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let strings = ctx.strings();
        self.assemble(strings);
        self.follow_locale(strings);
        self.follow_view();
        // Signals the visibility of the side list and of the sections; only
        // the slots that change are marked.
        self.state
            .expanded
            .set_if_changed(ctx.size_class() >= WindowSizeClass::Expanded);
        let style = self.flex_style();
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_node_ids.clear();
        for child in &mut self.children {
            let node = child.laid_out(engine, ctx);
            self.child_node_ids.push(node);
        }
        let parent = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(parent, &self.child_node_ids);
        self.retained
            .record(engine, start, parent, ctx, &style, key)
    }

    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn paints_self(&self) -> bool {
        false
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let s = self
            .strings
            .unwrap_or_else(|| UiStrings::of(iron_engine_core::locale::Locale::default()));
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
                .with_label(s.settings_label),
        )
    }
}
