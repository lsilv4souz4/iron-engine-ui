//! Unit tests of the settings page.

use iron_engine_core::core::accessibility::AccessibilityTreeBuild;
use iron_engine_core::layout::engine::LayoutBoxes;
use std::collections::HashSet;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibilityTree};
use iron_engine_core::core::graph::Signal;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{render_widget_tree, RenderOutput, Widget, WidgetId};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::layout::engine::LayoutEngine;
use iron_engine_core::locale::Locale;

use super::slot::Slot;
use super::*;
use crate::widgets::empty_state::Md3EmptyState;
use crate::widgets::inputs::Md3Select;
use crate::widgets::list::Md3List;
use crate::widgets::selection::Md3Switch;
use crate::widgets::text::Md3Text;

const COMPACT: f32 = 360.0;
const EXPANDED: f32 = 1280.0;
const HEIGHT: f32 = 2000.0;

struct Fixture {
    wifi: Signal<bool>,
    theme: Signal<usize>,
    volume: Signal<f32>,
    name: Signal<String>,
    developer: Signal<bool>,
}

fn fixture() -> (Fixture, SettingsSchema) {
    let f = Fixture {
        wifi: Signal::new(true),
        theme: Signal::new(2),
        volume: Signal::new(50.0),
        name: Signal::new("Iron".to_string()),
        developer: Signal::new(false),
    };
    let advanced = SettingsSection::new("advanced", "Advanced").with_item(
        SettingItem::toggle("developer", "Developer mode", f.developer)
            .with_description("Show debug tools")
            .with_keywords(["debug"])
            .with_default(false),
    );
    let schema = SettingsSchema::new()
        .with_section(
            SettingsSection::new("general", "General")
                .with_item(
                    SettingItem::toggle("wifi", "Wi-Fi", f.wifi)
                        .with_description("Connect to known networks")
                        .with_keywords(["wireless"])
                        .with_default(true),
                )
                .with_item(
                    SettingItem::choice("theme", "Theme", ["Light", "Dark", "System"], f.theme)
                        .with_description("Colors of the app")
                        .with_default(2usize),
                )
                .with_item(
                    SettingItem::slider("volume", "Volume", 0.0..=100.0, 10.0, f.volume)
                        .with_default(50.0f32),
                )
                .with_item(SettingItem::text("name", "Device name", f.name).with_default("Iron"))
                .with_item(SettingItem::link("open-advanced", "Advanced", advanced)),
        )
        .with_section(
            SettingsSection::new("about", "About").with_item(SettingItem::custom(
                "version",
                "Version",
                || Box::new(Md3Text::new("1.0")),
            )),
        );
    (f, schema)
}

struct Harness {
    root: Box<dyn Widget>,
    engine: LayoutEngine,
    boxes: LayoutBoxes,
}

impl Harness {
    fn new(page: Md3SettingsPage) -> Self {
        Self {
            root: Box::new(page),
            engine: LayoutEngine::new(),
            boxes: LayoutBoxes::default(),
        }
    }

    fn frame(&mut self, width: f32, locale: Locale) {
        let _ = self.frame_sized(width, HEIGHT, locale);
    }

    /// Draws two frames of `width` x `height`; returns the text commands
    /// and the instances of the last one.
    fn frame_sized(
        &mut self,
        width: f32,
        height: f32,
        locale: Locale,
    ) -> (
        Vec<iron_engine_core::core::widget::TextDrawCommand>,
        Vec<iron_engine_core::scene::instance::GpuPrimitiveInstance>,
    ) {
        // The frame takes the locale from the theme.
        let ctx = CssContext::new(width, height);
        let mut theme = ThemeManager::default();
        theme.set_locale_tag(locale.tag());
        let (mut texts, mut instances) = (Vec::new(), Vec::new());
        for _ in 0..2 {
            self.boxes.clear();
            texts.clear();
            instances.clear();
            render_widget_tree(
                &mut self.root,
                &mut self.engine,
                &ctx,
                &theme,
                width,
                height,
                &mut RenderOutput::new(
                    &mut instances,
                    &mut texts,
                    &mut Vec::new(),
                    &mut Vec::new(),
                    &mut Vec::new(),
                    &mut self.boxes,
                ),
            );
        }
        (texts, instances)
    }

    fn page(&self) -> Option<&Md3SettingsPage> {
        self.root.downcast_ref::<Md3SettingsPage>()
    }

    fn page_or_panic(&self) -> Result<&Md3SettingsPage, String> {
        self.page()
            .ok_or_else(|| "root is not the page".to_string())
    }

    /// Ids of every widget currently exposed (visible).
    fn visible_ids(&self) -> HashSet<WidgetId> {
        let mut out = HashSet::new();
        walk(self.root.as_ref(), &mut |w| {
            out.insert(w.id());
        });
        out
    }

    /// Texts of every visible `Md3Text`.
    fn texts(&self) -> Vec<String> {
        let mut out = Vec::new();
        walk(self.root.as_ref(), &mut |w| {
            if let Some(text) = w.downcast_ref::<Md3Text>() {
                out.push(text.text());
            }
        });
        out
    }

    fn count<T: Widget + 'static>(&self) -> usize {
        let mut n = 0;
        walk(self.root.as_ref(), &mut |w| {
            if w.downcast_ref::<T>().is_some() {
                n += 1;
            }
        });
        n
    }

    fn a11y(&self) -> AccessibilityTree {
        AccessibilityTree::build_from_tree(self.root.as_ref(), &self.boxes)
    }
}

fn walk(widget: &dyn Widget, f: &mut dyn FnMut(&dyn Widget)) {
    f(widget);
    for child in widget.children() {
        walk(child.as_ref(), f);
    }
}

fn switch_mut<'a>(widget: &'a mut dyn Widget, label: &str) -> Option<&'a mut Md3Switch> {
    if widget
        .downcast_ref::<Md3Switch>()
        .is_some_and(|s| s.label.as_deref() == Some(label))
    {
        return widget.downcast_mut::<Md3Switch>();
    }
    for child in widget.children_mut() {
        if let Some(found) = switch_mut(child.as_mut(), label) {
            return Some(found);
        }
    }
    None
}

fn find_node<'a>(
    tree: &'a AccessibilityTree,
    role: AccessibilityRole,
    label: &str,
) -> Option<&'a iron_engine_core::core::accessibility::AccessibleNode> {
    tree.nodes
        .values()
        .find(|n| n.role == role && n.label.as_deref() == Some(label))
}

#[test]
fn toggling_a_switch_updates_the_signal_without_rebuilding_the_page() -> Result<(), String> {
    let (f, schema) = fixture();
    let mut h = Harness::new(Md3SettingsPage::new(schema));
    h.frame(COMPACT, Locale::EnUs);
    let before = h.visible_ids();
    let switch = switch_mut(h.root.as_mut(), "Wi-Fi").ok_or("no Wi-Fi switch")?;
    let switch_id = switch.id;
    switch.toggle();
    assert!(!f.wifi.get_untracked(), "the toggle reached the signal");
    h.frame(COMPACT, Locale::EnUs);
    let after = h.visible_ids();
    let lost: Vec<_> = before.difference(&after).collect();
    assert!(lost.is_empty(), "widgets were rebuilt: {lost:?}");
    assert!(after.contains(&switch_id));
    // The other way: the app changes the signal, the same switch follows.
    f.wifi.set(true);
    h.frame(COMPACT, Locale::EnUs);
    let switch = switch_mut(h.root.as_mut(), "Wi-Fi").ok_or("no Wi-Fi switch")?;
    assert_eq!(switch.id, switch_id);
    assert!(switch.is_selected);
    assert!(before.is_subset(&h.visible_ids()));
    Ok(())
}

#[test]
fn choice_follows_its_signal_in_place() -> Result<(), String> {
    let (f, schema) = fixture();
    let mut h = Harness::new(Md3SettingsPage::new(schema));
    h.frame(COMPACT, Locale::EnUs);
    let mut selected = Vec::new();
    walk(h.root.as_ref(), &mut |w| {
        if let Some(select) = w.downcast_ref::<Md3Select>() {
            selected.push((select.id, select.selected_index()));
        }
    });
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].1, Some(2));
    f.theme.set(0);
    h.frame(COMPACT, Locale::EnUs);
    let mut now = Vec::new();
    walk(h.root.as_ref(), &mut |w| {
        if let Some(select) = w.downcast_ref::<Md3Select>() {
            now.push((select.id, select.selected_index()));
        }
    });
    assert_eq!(now, vec![(selected[0].0, Some(0))]);
    Ok(())
}

#[test]
fn search_finds_an_item_in_a_subpage_and_hides_the_others() -> Result<(), String> {
    let (_f, schema) = fixture();
    let mut h = Harness::new(Md3SettingsPage::new(schema));
    h.frame(COMPACT, Locale::EnUs);
    let ids = h.visible_ids();
    assert!(!h.texts().contains(&"Developer mode".to_string()));
    h.page_or_panic()?.query().set("DEBUG".to_string());
    h.frame(COMPACT, Locale::EnUs);
    let texts = h.texts();
    assert!(texts.contains(&"Developer mode".to_string()), "{texts:?}");
    assert!(
        texts.contains(&"General › Advanced".to_string()),
        "the match shows its section path: {texts:?}"
    );
    assert!(!texts.contains(&"Wi-Fi".to_string()), "{texts:?}");
    assert!(!texts.contains(&"About".to_string()), "{texts:?}");
    assert_eq!(h.count::<Md3Switch>(), 1);
    // A keyword of a top-level item, case-insensitive.
    h.page_or_panic()?.query().set("Wireless".to_string());
    h.frame(COMPACT, Locale::EnUs);
    let texts = h.texts();
    assert!(texts.contains(&"Wi-Fi".to_string()), "{texts:?}");
    assert!(!texts.contains(&"Developer mode".to_string()), "{texts:?}");
    // Clearing the search brings back the same widgets.
    h.page_or_panic()?.query().set(String::new());
    h.frame(COMPACT, Locale::EnUs);
    assert_eq!(h.visible_ids(), ids);
    Ok(())
}

#[test]
fn no_results_shows_the_inline_empty_state() -> Result<(), String> {
    let (_f, schema) = fixture();
    let mut h = Harness::new(Md3SettingsPage::new(schema));
    h.frame(COMPACT, Locale::EnUs);
    assert_eq!(h.count::<Md3EmptyState>(), 0);
    h.page_or_panic()?.query().set("zzz".to_string());
    h.frame(COMPACT, Locale::EnUs);
    assert_eq!(h.count::<Md3EmptyState>(), 1);
    assert_eq!(h.count::<Md3Switch>(), 0);
    let tree = h.a11y();
    assert!(
        find_node(&tree, AccessibilityRole::Status, "No settings found").is_some(),
        "the empty state is announced"
    );
    Ok(())
}

#[test]
fn restore_defaults_resets_every_value() -> Result<(), String> {
    let (f, schema) = fixture();
    let mut h = Harness::new(Md3SettingsPage::new(schema));
    h.frame(COMPACT, Locale::EnUs);
    f.wifi.set(false);
    f.theme.set(1);
    f.volume.set(80.0);
    f.name.set("Other".to_string());
    f.developer.set(true);
    assert_eq!(h.page_or_panic()?.reset_all(), 5);
    assert!(f.wifi.get_untracked());
    assert_eq!(f.theme.get_untracked(), 2);
    assert_eq!(f.volume.get_untracked(), 50.0);
    assert_eq!(f.name.get_untracked(), "Iron");
    assert!(!f.developer.get_untracked(), "subpage items are reset too");
    Ok(())
}

#[test]
fn restore_one_appears_only_while_the_value_differs() -> Result<(), String> {
    let (f, schema) = fixture();
    let mut h = Harness::new(Md3SettingsPage::new(schema));
    h.frame(COMPACT, Locale::EnUs);
    let reset_label = "Restore default – Wi-Fi";
    assert!(find_node(&h.a11y(), AccessibilityRole::Button, reset_label).is_none());
    f.wifi.set(false);
    h.frame(COMPACT, Locale::EnUs);
    assert!(find_node(&h.a11y(), AccessibilityRole::Button, reset_label).is_some());
    let item = h
        .page_or_panic()?
        .schema()
        .item("wifi")
        .ok_or("no wifi item")?;
    assert!(!item.is_default());
    assert!(item.reset());
    h.frame(COMPACT, Locale::EnUs);
    assert!(find_node(&h.a11y(), AccessibilityRole::Button, reset_label).is_none());
    Ok(())
}

#[test]
fn compact_layout_is_one_list_and_subpages_push() -> Result<(), String> {
    let (_f, schema) = fixture();
    let mut h = Harness::new(Md3SettingsPage::new(schema));
    h.frame(COMPACT, Locale::EnUs);
    assert!(!h.page_or_panic()?.is_expanded());
    let texts = h.texts();
    assert!(texts.contains(&"General".to_string()) && texts.contains(&"About".to_string()));
    let back = h.page_or_panic()?.back_button_id();
    assert!(!h.visible_ids().contains(&back));
    h.page_or_panic()?.open_subpage("advanced");
    h.frame(COMPACT, Locale::EnUs);
    let texts = h.texts();
    assert!(texts.contains(&"Developer mode".to_string()), "{texts:?}");
    assert!(!texts.contains(&"Wi-Fi".to_string()), "{texts:?}");
    assert!(
        h.visible_ids().contains(&back),
        "a subpage shows the back button"
    );
    assert!(h.page_or_panic()?.back());
    h.frame(COMPACT, Locale::EnUs);
    assert!(h.texts().contains(&"Wi-Fi".to_string()));
    assert!(!h.visible_ids().contains(&back));
    Ok(())
}

#[test]
fn expanded_layout_has_a_side_list_and_one_section() -> Result<(), String> {
    let (_f, schema) = fixture();
    let mut h = Harness::new(Md3SettingsPage::new(schema));
    h.frame(COMPACT, Locale::EnUs);
    assert_eq!(h.count::<Md3List>(), 1, "only the link row in compact");
    let compact_ids = h.visible_ids();
    h.frame(EXPANDED, Locale::EnUs);
    assert!(h.page_or_panic()?.is_expanded());
    assert_eq!(
        h.count::<Md3List>(),
        2,
        "side list of sections plus the link row"
    );
    let texts = h.texts();
    assert!(texts.contains(&"Wi-Fi".to_string()), "{texts:?}");
    assert!(!texts.contains(&"About".to_string()), "{texts:?}");
    h.page_or_panic()?.select_section(1);
    h.frame(EXPANDED, Locale::EnUs);
    let texts = h.texts();
    assert!(texts.contains(&"About".to_string()), "{texts:?}");
    assert!(!texts.contains(&"Wi-Fi".to_string()), "{texts:?}");
    // Back to compact: the same widgets, nothing rebuilt.
    h.frame(COMPACT, Locale::EnUs);
    assert!(!h.page_or_panic()?.is_expanded());
    assert_eq!(h.visible_ids(), compact_ids);
    Ok(())
}

#[test]
fn accessibility_roles_and_labels_in_en_us_and_pt_br() -> Result<(), String> {
    for (locale, page_label, search_label) in [
        (Locale::EnUs, "Settings", "Search settings"),
        (Locale::PtBr, "Configurações", "Buscar configurações"),
    ] {
        let (_f, schema) = fixture();
        let mut h = Harness::new(Md3SettingsPage::new(schema));
        h.frame(COMPACT, locale);
        let tree = h.a11y();
        let root = tree.root.as_ref().ok_or("no root")?;
        assert_eq!(root.role, AccessibilityRole::Group);
        assert_eq!(root.label.as_deref(), Some(page_label));
        assert!(find_node(&tree, AccessibilityRole::Group, "General").is_some());
        assert!(find_node(&tree, AccessibilityRole::TextField, search_label).is_some());
        let switch = find_node(&tree, AccessibilityRole::Switch, "Wi-Fi").ok_or("no switch")?;
        assert_eq!(
            switch.description.as_deref(),
            Some("Connect to known networks")
        );
        assert!(switch.is_focusable);
        let select = find_node(&tree, AccessibilityRole::ComboBox, "Theme").ok_or("no select")?;
        assert_eq!(select.description.as_deref(), Some("Colors of the app"));
        assert!(find_node(&tree, AccessibilityRole::Slider, "Volume").is_some());
        assert!(find_node(&tree, AccessibilityRole::TextField, "Device name").is_some());
        assert!(find_node(&tree, AccessibilityRole::List, "Advanced").is_some());
    }
    Ok(())
}

#[test]
fn the_locale_change_follows_without_rebuilding() -> Result<(), String> {
    let (_f, schema) = fixture();
    let mut h = Harness::new(Md3SettingsPage::new(schema));
    h.frame(COMPACT, Locale::EnUs);
    let ids = h.visible_ids();
    h.frame(COMPACT, Locale::PtBr);
    let tree = h.a11y();
    assert!(find_node(&tree, AccessibilityRole::TextField, "Buscar configurações").is_some());
    assert_eq!(h.visible_ids(), ids);
    Ok(())
}

#[test]
fn tick_is_false_at_rest() -> Result<(), String> {
    let (_f, schema) = fixture();
    let mut h = Harness::new(Md3SettingsPage::new(schema));
    h.frame(COMPACT, Locale::EnUs);
    for _ in 0..3 {
        let _ = iron_engine_core::core::widget::tick_child(h.root.as_mut(), 1.0);
        h.frame(COMPACT, Locale::EnUs);
    }
    assert!(!iron_engine_core::core::widget::tick_child(
        h.root.as_mut(),
        0.016
    ));
    assert!(!h.root.tick(0.016));
    Ok(())
}

#[test]
fn a_hidden_slot_exposes_no_children() {
    let visible = Signal::new(true);
    let slot = Slot::col()
        .visible_when(visible.into())
        .child(Md3Text::new("x"));
    assert!(slot.is_visible());
    assert_eq!(slot.children().len(), 1);
    let hidden = Slot::col()
        .visible_when(false.into())
        .child(Md3Text::new("x"));
    assert!(!hidden.is_visible());
    assert!(hidden.children().is_empty());
}

#[test]
fn schema_search_and_defaults() {
    let (f, schema) = fixture();
    let found: Vec<&str> = schema
        .search("debug")
        .iter()
        .map(|i| i.id.as_str())
        .collect();
    assert_eq!(found, vec!["developer"]);
    assert_eq!(schema.search("").len(), schema.all_items().len());
    f.volume.set(10.0);
    assert!(schema.item("volume").is_some_and(|i| !i.is_default()));
    assert!(schema.item("version").is_some_and(SettingItem::is_default));
}

#[cfg(feature = "security")]
#[test]
fn security_settings_fit_as_a_section() -> Result<(), String> {
    use crate::security::{Md3SecuritySettings, SecurityPolicy};
    let policy = std::rc::Rc::new(std::cell::RefCell::new(SecurityPolicy::default()));
    let section = SettingsSection::security("security", policy, Locale::EnUs);
    assert_eq!(section.title, "Security");
    let schema = SettingsSchema::new().with_section(section);
    let audit = iron_engine_core::locale::UiStrings::of(Locale::EnUs).security_audit_label;
    assert_eq!(
        schema.search(audit).len(),
        1,
        "the security labels feed the search"
    );
    let mut h = Harness::new(Md3SettingsPage::new(schema));
    h.frame(COMPACT, Locale::EnUs);
    assert_eq!(h.count::<Md3SecuritySettings>(), 1);
    Ok(())
}

#[test]
fn search_highlights_the_matched_part_in_place() -> Result<(), String> {
    let (_f, schema) = fixture();
    let mut h = Harness::new(Md3SettingsPage::new(schema));
    h.frame(COMPACT, Locale::EnUs);
    let description_id = |h: &Harness| {
        let mut id = None;
        walk(h.root.as_ref(), &mut |w| {
            if let Some(text) = w.downcast_ref::<Md3Text>() {
                if text.text() == "Connect to known networks" {
                    id = Some(text.id());
                }
            }
        });
        id
    };
    let before = description_id(&h).ok_or("no description")?;
    h.page_or_panic()?.query().set("NET".to_string());
    let (texts, _) = h.frame_sized(COMPACT, HEIGHT, Locale::EnUs);
    let run = |s: &str| texts.iter().find(|c| c.text == *s);
    let matched = run("net").ok_or_else(|| {
        let all: Vec<&str> = texts.iter().map(|c| &*c.text).collect();
        format!("the match is not its own run: {all:?}")
    })?;
    let plain = run("Connect to known ").ok_or("no run before the match")?;
    assert!(run("works").is_some(), "run after the match");
    assert_ne!(matched.color, plain.color, "the match stands out");
    // The same text widget: highlighted in place, not rebuilt.
    assert_eq!(description_id(&h), Some(before));
    // Clearing the search draws the text in one run again.
    h.page_or_panic()?.query().set(String::new());
    let (texts, _) = h.frame_sized(COMPACT, HEIGHT, Locale::EnUs);
    assert!(texts.iter().any(|c| c.text == "Connect to known networks"));
    assert!(!texts.iter().any(|c| c.text == "net"));
    Ok(())
}

#[test]
fn search_highlights_the_controls_headings_and_paths() -> Result<(), String> {
    let (_f, schema) = fixture();
    let mut h = Harness::new(Md3SettingsPage::new(schema));
    h.frame(COMPACT, Locale::EnUs);
    let theme = ThemeManager::default();
    let marked = theme.scheme().on_tertiary_container.to_linear_f32_rgba();
    let mut check = |query: &str, runs: &[&str]| -> Result<(), String> {
        h.page_or_panic()?.query().set(query.to_string());
        let (texts, _) = h.frame_sized(COMPACT, HEIGHT, Locale::EnUs);
        for run in runs {
            if !texts.iter().any(|c| c.text == **run && c.color == marked) {
                let all: Vec<&str> = texts.iter().map(|c| &*c.text).collect();
                return Err(format!("{query:?}: no marked run {run:?} in {all:?}"));
            }
        }
        Ok(())
    };
    // The choice label (header "Theme: System").
    check("THE", &["The"])?;
    // The text field label.
    check("devi", &["Devi"])?;
    // The link row (an Md3List headline).
    check("ce", &["ce"])?;
    // The search path of a subpage section and the item title in it.
    check("er", &["er"])?;
    let (texts, _) = h.frame_sized(COMPACT, HEIGHT, Locale::EnUs);
    let runs: Vec<&str> = texts.iter().map(|c| &*c.text).collect();
    assert!(
        runs.contains(&"Gen"),
        "the path is cut at the match: {runs:?}"
    );
    assert!(runs.contains(&"Develop"), "{runs:?}");
    Ok(())
}

fn scroll_views(root: &dyn Widget) -> Vec<(WidgetId, bool)> {
    let mut out = Vec::new();
    walk(root, &mut |w| {
        if let Some(view) = w.downcast_ref::<crate::widgets::scroll::Md3ScrollView>() {
            out.push((w.id(), view.controller().can_scroll()));
        }
    });
    out
}

fn collect_scroll_mut(
    widget: &mut dyn Widget,
    f: &mut dyn FnMut(&mut crate::widgets::scroll::Md3ScrollView),
) {
    if let Some(view) = widget.downcast_mut::<crate::widgets::scroll::Md3ScrollView>() {
        f(view);
    }
    for child in widget.children_mut() {
        collect_scroll_mut(child.as_mut(), f);
    }
}

/// Twelve top-level sections: a side list taller than a short window.
fn many_sections() -> SettingsSchema {
    (0..12).fold(SettingsSchema::new(), |schema, i| {
        schema.with_section(
            SettingsSection::new(format!("s{i}"), format!("Section {i}")).with_item(
                SettingItem::toggle(format!("t{i}"), format!("Toggle {i}"), Signal::new(false)),
            ),
        )
    })
}

/// (id, can scroll) of the scroll view holding an `Md3List` (the side list).
fn side_list_scroll(root: &dyn Widget) -> Option<(WidgetId, bool)> {
    let mut found = None;
    walk(root, &mut |w| {
        if let Some(view) = w.downcast_ref::<crate::widgets::scroll::Md3ScrollView>() {
            let mut has_list = false;
            walk(w, &mut |inner| {
                has_list |= inner.downcast_ref::<Md3List>().is_some()
            });
            let mut nested = false;
            for child in w.children() {
                walk(child.as_ref(), &mut |inner| {
                    nested |= inner
                        .downcast_ref::<crate::widgets::scroll::Md3ScrollView>()
                        .is_some();
                });
            }
            if has_list && !nested {
                found = Some((w.id(), view.controller().can_scroll()));
            }
        }
    });
    found
}

#[test]
fn the_side_list_scrolls_by_itself_and_stays_single_when_wrapped() {
    use crate::widgets::scroll::Md3ScrollView;
    const SHORT: f32 = 300.0;
    let mut h = Harness::new(Md3SettingsPage::new(many_sections()));
    let _ = h.frame_sized(EXPANDED, SHORT, Locale::EnUs);
    assert!(h.page().is_some_and(Md3SettingsPage::is_expanded));
    let side = side_list_scroll(h.root.as_ref());
    assert!(
        side.is_some_and(|(_, can)| can),
        "the side list taller than the window scrolls: {side:?}"
    );
    // In the app's scroll view: the side list takes its height.
    let mut h = Harness::new(Md3SettingsPage::new(many_sections()));
    h.root = Box::new(Md3ScrollView::new(Md3SettingsPage::new(many_sections())));
    let _ = h.frame_sized(EXPANDED, SHORT, Locale::EnUs);
    let side = side_list_scroll(h.root.as_ref());
    assert!(side.is_some_and(|(_, can)| !can), "{side:?}");
    let views = scroll_views(h.root.as_ref());
    assert_eq!(
        views.iter().filter(|(_, can)| *can).count(),
        1,
        "one scroll only: {views:?}"
    );
    // Opt-out: no own scroll at all.
    let mut h = Harness::new(Md3SettingsPage::new(many_sections()).with_scroll(false));
    let _ = h.frame_sized(EXPANDED, SHORT, Locale::EnUs);
    assert!(scroll_views(h.root.as_ref()).is_empty());
}

/// A page and a subpage, each with `n` toggles: both taller than a short
/// window.
fn tall_with_subpage(n: usize) -> SettingsSchema {
    let toggles = |prefix: &str, section: SettingsSection| {
        (0..n).fold(section, |section, i| {
            section.with_item(SettingItem::toggle(
                format!("{prefix}{i}"),
                format!("{prefix} {i}"),
                Signal::new(false),
            ))
        })
    };
    let sub = toggles("Sub", SettingsSection::new("sub", "Subpage"));
    SettingsSchema::new().with_section(
        toggles("Main", SettingsSection::new("main", "Main")).with_item(SettingItem::link(
            "open-sub",
            "Open subpage",
            sub,
        )),
    )
}

/// Vertical offset and maximum offset of the page's own scroll view.
fn content_scroll(h: &mut Harness) -> Option<(f32, f32)> {
    let mut found = None;
    collect_scroll_mut(h.root.as_mut(), &mut |v| {
        found = Some((v.scroll_offset(), v.controller().max_offset().1));
    });
    found
}

#[test]
fn opening_or_leaving_a_tall_subpage_starts_at_the_top() -> Result<(), String> {
    const SHORT: f32 = 300.0;
    const DOWN: f32 = 120.0;
    let mut h = Harness::new(Md3SettingsPage::new(tall_with_subpage(15)));
    let _ = h.frame_sized(COMPACT, SHORT, Locale::EnUs);
    collect_scroll_mut(h.root.as_mut(), &mut |v| v.scroll_to(DOWN));
    let _ = h.frame_sized(COMPACT, SHORT, Locale::EnUs);
    let (offset, _) = content_scroll(&mut h).ok_or("no scroll view")?;
    assert_eq!(offset, DOWN, "the main page scrolled down");
    h.page_or_panic()?.open_subpage("sub");
    let _ = h.frame_sized(COMPACT, SHORT, Locale::EnUs);
    let (offset, max) = content_scroll(&mut h).ok_or("no scroll view")?;
    // The subpage could stay at DOWN (it is that tall), yet starts on top.
    assert!(max > DOWN, "the subpage really scrolls: max {max}");
    assert_eq!(offset, 0.0);
    // Scrolled in the subpage, Back starts the main page on top too.
    collect_scroll_mut(h.root.as_mut(), &mut |v| v.scroll_to(DOWN));
    let _ = h.frame_sized(COMPACT, SHORT, Locale::EnUs);
    assert_eq!(content_scroll(&mut h).map(|s| s.0), Some(DOWN));
    assert!(h.page_or_panic()?.back());
    let _ = h.frame_sized(COMPACT, SHORT, Locale::EnUs);
    let (offset, max) = content_scroll(&mut h).ok_or("no scroll view")?;
    assert!(max > DOWN, "the main page really scrolls: max {max}");
    assert_eq!(offset, 0.0);
    Ok(())
}

#[test]
fn the_page_scrolls_by_itself_and_stays_single_when_wrapped() {
    use crate::widgets::scroll::Md3ScrollView;
    const SHORT: f32 = 300.0;
    // Alone in a short window: its own vertical scroll.
    let (_f, schema) = fixture();
    let mut h = Harness::new(Md3SettingsPage::new(schema));
    let _ = h.frame_sized(COMPACT, SHORT, Locale::EnUs);
    let own = scroll_views(h.root.as_ref());
    assert_eq!(own.len(), 1, "{own:?}");
    assert!(own[0].1, "the content taller than the window scrolls");
    // Wrapped by the app in a scroll view (the usual advice): only the outer
    // one scrolls, the page's own takes its content height.
    let (_f, schema) = fixture();
    let mut h = Harness::new(Md3SettingsPage::new(schema));
    h.root = Box::new(Md3ScrollView::new(Md3SettingsPage::new(fixture().1)));
    let _ = h.frame_sized(COMPACT, SHORT, Locale::EnUs);
    let views = scroll_views(h.root.as_ref());
    assert_eq!(views.len(), 2, "{views:?}");
    assert!(views[0].1, "the app's scroll view scrolls");
    assert!(!views[1].1, "no second scroll inside");
    // Opt-out: no scroll view of its own.
    let (_f, schema) = fixture();
    let mut h = Harness::new(Md3SettingsPage::new(schema).with_scroll(false));
    let _ = h.frame_sized(COMPACT, SHORT, Locale::EnUs);
    assert!(scroll_views(h.root.as_ref()).is_empty());
}
