//! New roles and fields, `announce()` with the host's `Status` node and the
//! consumers (`Md3Snackbar`, `pos_in_set`/`set_size` in `Md3List` and
//! `Md3Tabs`).

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::{
    announce, pending_announcements, take_announcements, AccessibilityRole, AccessibilityTree,
    AccessibleCurrent, AccessibleHasPopup, AccessibleLive, AccessibleNode, AccessibleSort,
    Announcer, ANNOUNCER_NODE_ID, ANNOUNCE_CAPACITY,
};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{ListItem, ListSelection, Md3List};

fn tree_with_root() -> AccessibilityTree {
    let mut tree = AccessibilityTree::new();
    tree.insert_node(
        AccessibleNode::new(
            WidgetId::next(),
            AccessibilityRole::Window,
            LayoutRect::default(),
        ),
        None,
    );
    tree
}

#[test]
fn announce_queue_is_capped_and_drains_without_allocating_when_empty() {
    let _ = take_announcements();
    for i in 0..ANNOUNCE_CAPACITY + 3 {
        announce(format!("m{i}"), AccessibleLive::Polite);
    }
    announce("   ", AccessibleLive::Polite);
    announce("silence", AccessibleLive::Off);
    assert_eq!(pending_announcements(), ANNOUNCE_CAPACITY);
    let all = take_announcements();
    assert_eq!(all.first().map(|a| a.text.as_str()), Some("m3"));
    let empty = take_announcements();
    assert!(empty.is_empty() && empty.capacity() == 0);
}

#[test]
fn announcer_publishes_a_hidden_status_node_and_repeats_identical_text() -> Result<(), String> {
    let _ = take_announcements();
    let mut announcer = Announcer::new();
    assert!(!announcer.drain());
    let mut tree = tree_with_root();
    announcer.apply(&mut tree);
    assert!(!tree.nodes.contains_key(&ANNOUNCER_NODE_ID));

    announce("Saved", AccessibleLive::Polite);
    announce("Failed", AccessibleLive::Assertive);
    assert!(announcer.drain());
    announcer.apply(&mut tree);
    announcer.apply(&mut tree);
    let node = tree.nodes.get(&ANNOUNCER_NODE_ID).cloned();
    let node = node.as_ref();
    assert_eq!(node.map(|n| n.role), Some(AccessibilityRole::Status));
    assert_eq!(node.and_then(|n| n.live), Some(AccessibleLive::Assertive));
    let first = node.and_then(|n| n.label.clone()).unwrap_or_default();
    assert!(first.starts_with("Saved. Failed"));
    assert_eq!(node.map(|n| n.bounds.width), Some(0.0));
    let root = tree
        .root
        .as_ref()
        .map(|r| r.id)
        .unwrap_or(ANNOUNCER_NODE_ID);
    let listed = tree.children.get(&root).map_or(0, |c| {
        c.iter().filter(|id| **id == ANNOUNCER_NODE_ID).count()
    });
    assert_eq!(listed, 1);
    A11yQuery::from_tree(tree.clone()).assert_tree_valid()?;

    // The same sentence again must still change the node so it is re-read.
    announce("Saved. Failed", AccessibleLive::Assertive);
    assert!(announcer.drain());
    announcer.apply(&mut tree);
    let second = tree
        .nodes
        .get(&ANNOUNCER_NODE_ID)
        .and_then(|n| n.label.clone())
        .unwrap_or_default();
    assert_ne!(first, second);
    assert_eq!(announcer.count(), 2);
    Ok(())
}

#[test]
fn snackbar_announces_each_new_message_once() -> Result<(), String> {
    let _ = take_announcements();
    let controller = SnackbarController::new();
    let mut s = Md3Snackbar::new(controller.clone());
    controller.show(SnackbarMessage::new("File saved").with_duration(SnackbarDuration::Indefinite));
    settle(&mut s);
    let said = take_announcements();
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].text, "File saved");
    assert_eq!(said[0].live, AccessibleLive::Polite);
    let rect = std_layout(&mut s, 400.0)?;
    let node = s.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.live, None, "no second live region");
    assert!(!s.tick(FRAME));
    assert_eq!(pending_announcements(), 0);
    Ok(())
}

#[test]
fn list_and_tabs_publish_position_in_set() -> Result<(), String> {
    let mut list = Md3List::new(
        "Items",
        vec![ListItem::new("a"), ListItem::new("b"), ListItem::new("c")],
    )
    .with_selection(ListSelection::Multi);
    let rect = std_layout(&mut list, 300.0)?;
    let q = A11yQuery::of_widget(&list, rect);
    q.assert_tree_valid()?;
    let options = q.by_role(AccessibilityRole::ListBoxOption);
    let positions: Vec<_> = options.iter().map(|n| (n.pos_in_set, n.set_size)).collect();
    assert_eq!(
        positions,
        vec![(Some(1), Some(3)), (Some(2), Some(3)), (Some(3), Some(3))]
    );
    assert!(q.by_role(AccessibilityRole::ListBox)[0].multiselectable);

    let tabs_items = (0..4).map(|i| TabItem::new(format!("Tab {i}"))).collect();
    let mut tabs = Md3Tabs::new("Sections", tabs_items, TabsVariant::Primary);
    let rect = std_layout(&mut tabs, 600.0)?;
    let q = A11yQuery::of_widget(&tabs, rect);
    q.assert_tree_valid()?;
    let last = q.by_label("Tab 3").ok_or("tab")?;
    assert_eq!((last.pos_in_set, last.set_size), (Some(4), Some(4)));
    Ok(())
}

#[test]
fn tree_validation_rejects_a_position_outside_the_set() {
    let mut tree = tree_with_root();
    let root = tree.root.as_ref().map(|r| r.id);
    tree.insert_node(
        AccessibleNode::new(
            WidgetId::next(),
            AccessibilityRole::TreeItem,
            LayoutRect::default(),
        )
        .with_position(5, 4),
        root,
    );
    assert!(A11yQuery::from_tree(tree).assert_tree_valid().is_err());
}

#[test]
fn new_roles_and_fields_build_and_activate() {
    let header = AccessibleNode::new(
        WidgetId::next(),
        AccessibilityRole::ColumnHeader,
        LayoutRect::default(),
    )
    .with_sort(AccessibleSort::Ascending)
    .with_cell(0, 2)
    .with_span(1, 2);
    assert_eq!(header.sort, Some(AccessibleSort::Ascending));
    assert_eq!((header.row_index, header.column_span), (Some(0), Some(2)));
    let crumb = AccessibleNode::new(
        WidgetId::next(),
        AccessibilityRole::Link,
        LayoutRect::default(),
    )
    .with_current(AccessibleCurrent::Page)
    .with_has_popup(AccessibleHasPopup::Menu)
    .with_required(true)
    .with_multiline(true)
    .with_controls(vec![header.id]);
    assert_eq!(crumb.controls, vec![header.id]);
    assert!(AccessibilityRole::TreeItem.is_activatable());
    assert!(AccessibilityRole::Disclosure.is_activatable());
    assert!(!AccessibilityRole::Meter.is_activatable());
}

#[cfg(feature = "native-accessibility")]
#[test]
fn accesskit_receives_the_new_roles_and_fields() -> Result<(), String> {
    use accesskit::{HasPopup, Role, SortDirection};
    use iron_engine_ui::core::native_accessibility::AccessKitExt;
    let mut tree = tree_with_root();
    let root = tree.root.as_ref().map(|r| r.id);
    let roles = [
        (AccessibilityRole::Table, Role::Table),
        (AccessibilityRole::Row, Role::Row),
        (AccessibilityRole::Cell, Role::Cell),
        (AccessibilityRole::ColumnHeader, Role::ColumnHeader),
        (AccessibilityRole::RowHeader, Role::RowHeader),
        (AccessibilityRole::Tree, Role::Tree),
        (AccessibilityRole::TreeItem, Role::TreeItem),
        (AccessibilityRole::TreeGrid, Role::TreeGrid),
        (AccessibilityRole::SpinButton, Role::SpinButton),
        (AccessibilityRole::Meter, Role::Meter),
        (AccessibilityRole::Disclosure, Role::Button),
        (AccessibilityRole::MenuBar, Role::MenuBar),
        (AccessibilityRole::MenuItemCheckBox, Role::MenuItemCheckBox),
        (AccessibilityRole::MenuItemRadio, Role::MenuItemRadio),
    ];
    let mut ids = Vec::new();
    for (role, _) in roles {
        let id = WidgetId::next();
        ids.push(id);
        tree.insert_node(
            AccessibleNode::new(id, role, LayoutRect::default())
                .with_label("x")
                .with_position(1, 2)
                .with_sort(AccessibleSort::Descending)
                .with_has_popup(AccessibleHasPopup::Dialog)
                .with_cell(3, 4)
                .with_multiselectable(true)
                .with_required(true),
            root,
        );
    }
    let update = tree.to_accesskit(1.0);
    let nodes = update.map(|u| u.nodes).unwrap_or_default();
    for ((_, expected), id) in roles.iter().zip(&ids) {
        let node = nodes
            .iter()
            .find(|(n, _)| n.0 == id.0)
            .map(|(_, n)| n.clone())
            .ok_or(format!("{expected:?} missing"))?;
        assert_eq!(node.role(), *expected);
        assert_eq!(node.position_in_set(), Some(1));
        assert_eq!(node.size_of_set(), Some(2));
        assert_eq!(node.sort_direction(), Some(SortDirection::Descending));
        assert_eq!(node.has_popup(), Some(HasPopup::Dialog));
        assert_eq!((node.row_index(), node.column_index()), (Some(3), Some(4)));
        assert!(node.is_multiselectable() && node.is_required());
    }
    Ok(())
}

/// A list item with a click handler takes the reader's activate
/// action (TalkBack double tap, MCP `click`) and calls it with its index;
/// without a handler the item stays a plain list item.
#[test]
fn a_click_action_on_a_list_item_calls_on_click_with_its_index() {
    use iron_engine_ui::core::accessibility::SemanticAction;
    #[cfg(target_arch = "wasm32")]
    use iron_engine_ui::time::Instant;
    use iron_engine_ui::widgets::{ListItem, Md3List};
    use std::time::Duration;
    #[cfg(not(target_arch = "wasm32"))]
    use std::time::Instant;
    let clicked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = clicked.clone();
    let list = Md3List::new(
        "Recent projects",
        vec![ListItem::new("Beach"), ListItem::new("Trip")],
    )
    .with_on_click(move |i| log.borrow_mut().push(i));
    let ids = list.item_ids().to_vec();
    let nodes = list.virtual_accessibility_nodes(LayoutRect::new(0.0, 0.0, 400.0, 200.0));
    assert!(nodes.iter().all(|n| n.activates()));
    let mut app = WinitApp::new("list activate", 400, 400).with_root(list);
    let now = Instant::now();
    for i in 1..4 {
        app.step_frame_with_now(now + Duration::from_millis(16 * i));
        assert!(app.build_main_scene(400, 400));
    }
    assert!(app.dispatch_semantic_action(&SemanticAction::Click(ids[1])));
    assert_eq!(*clicked.borrow(), vec![1]);

    let plain = Md3List::new("L", vec![ListItem::new("A")]);
    let nodes = plain.virtual_accessibility_nodes(LayoutRect::new(0.0, 0.0, 400.0, 200.0));
    assert!(nodes.iter().all(|n| !n.activates()));
}

/// A second `click` on an open select's combobox changed its value with no
/// choice. The click went to the middle of the grown box, an option; it now
/// goes to the header and closes.
#[test]
fn a_second_click_on_an_open_select_closes_it_without_choosing() {
    use iron_engine_ui::core::accessibility::SemanticAction;
    #[cfg(target_arch = "wasm32")]
    use iron_engine_ui::time::Instant;
    use iron_engine_ui::widgets::Md3Select;
    use std::time::Duration;
    #[cfg(not(target_arch = "wasm32"))]
    use std::time::Instant;
    let changes = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = changes.clone();
    let select = Md3Select::new("Animation", ["None", "Fade", "Slide", "Zoom", "Typewriter"])
        .with_on_change(move |selected| log.borrow_mut().extend_from_slice(selected));
    let id = select.id();
    let mut app = WinitApp::new("select", 400, 600).with_root(select);
    let now = Instant::now();
    let mut frame = 0;
    let mut settle = |app: &mut WinitApp| {
        for _ in 0..3 {
            frame += 1;
            app.step_frame_with_now(now + Duration::from_millis(16 * frame));
            assert!(app.build_main_scene(400, 600));
        }
    };
    settle(&mut app);
    assert!(
        app.dispatch_semantic_action(&SemanticAction::Click(id)),
        "opens"
    );
    settle(&mut app);
    assert!(
        app.dispatch_semantic_action(&SemanticAction::Click(id)),
        "closes"
    );
    settle(&mut app);
    assert!(
        changes.borrow().is_empty(),
        "no option chosen: {:?}",
        changes.borrow()
    );
}

/// TEMPORARY: the 49 `AccessibilityRole` variants, in declaration
/// order. The enum has no list of its own yet; a role table will replace
/// this constant. The count assertion in the test below fails when a variant
/// is added and not listed here.
const TEMPORARY_ALL_ROLES: &[AccessibilityRole] = &[
    AccessibilityRole::Window,
    AccessibilityRole::Dialog,
    AccessibilityRole::Button,
    AccessibilityRole::CheckBox,
    AccessibilityRole::RadioButton,
    AccessibilityRole::Switch,
    AccessibilityRole::TextField,
    AccessibilityRole::Tab,
    AccessibilityRole::TabList,
    AccessibilityRole::TabPanel,
    AccessibilityRole::Splitter,
    AccessibilityRole::Menu,
    AccessibilityRole::MenuItem,
    AccessibilityRole::List,
    AccessibilityRole::ListItem,
    AccessibilityRole::StaticText,
    AccessibilityRole::ProgressBar,
    AccessibilityRole::Slider,
    AccessibilityRole::Group,
    AccessibilityRole::RadioGroup,
    AccessibilityRole::Heading,
    AccessibilityRole::Link,
    AccessibilityRole::Image,
    AccessibilityRole::ComboBox,
    AccessibilityRole::ListBox,
    AccessibilityRole::ListBoxOption,
    AccessibilityRole::Toolbar,
    AccessibilityRole::Tooltip,
    AccessibilityRole::Alert,
    AccessibilityRole::Status,
    AccessibilityRole::Grid,
    AccessibilityRole::GridCell,
    AccessibilityRole::ScrollBar,
    AccessibilityRole::Navigation,
    AccessibilityRole::Table,
    AccessibilityRole::Row,
    AccessibilityRole::Cell,
    AccessibilityRole::ColumnHeader,
    AccessibilityRole::RowHeader,
    AccessibilityRole::Tree,
    AccessibilityRole::TreeItem,
    AccessibilityRole::TreeGrid,
    AccessibilityRole::SpinButton,
    AccessibilityRole::Meter,
    AccessibilityRole::Disclosure,
    AccessibilityRole::MenuBar,
    AccessibilityRole::MenuItemCheckBox,
    AccessibilityRole::MenuItemRadio,
    AccessibilityRole::Separator,
];

/// Every role reaches AccessKit as a real role. A role that falls
/// into the `_ => Role::Unknown` arm of the host mapping is reported. Passes
/// today: every variant has an explicit arm, so this is a guard for new roles.
#[cfg(feature = "native-accessibility")]
#[test]
fn every_engine_role_reaches_accesskit_as_a_real_role() -> Result<(), String> {
    use accesskit::Role;
    use iron_engine_ui::core::native_accessibility::AccessKitExt;
    assert_eq!(
        TEMPORARY_ALL_ROLES.len(),
        49,
        "a variant of AccessibilityRole is missing from the list"
    );
    let mut tree = tree_with_root();
    let root = tree.root.as_ref().map(|r| r.id);
    let mut ids = Vec::new();
    for role in TEMPORARY_ALL_ROLES.iter().copied() {
        let id = WidgetId::next();
        ids.push((id, role));
        tree.insert_node(AccessibleNode::new(id, role, LayoutRect::default()), root);
    }
    let update = tree
        .to_accesskit(1.0)
        .ok_or_else(|| "the tree produced no AccessKit update".to_owned())?;
    let mut unknown = Vec::new();
    for (id, role) in ids {
        let node = update
            .nodes
            .iter()
            .find(|(n, _)| n.0 == id.0)
            .map(|(_, n)| n.clone())
            .ok_or_else(|| format!("{role:?} is missing from the AccessKit update"))?;
        if node.role() == Role::Unknown {
            unknown.push(format!("{role:?}"));
        }
    }
    assert!(
        unknown.is_empty(),
        "roles that fell into the AccessKit `_` arm: {}",
        unknown.join(", ")
    );
    Ok(())
}

/// Mirror of `accesskit_android` 0.9.1 `class_name` (the crate
/// picks the Android class from the AccessKit role alone, and its function is
/// private). Only the roles that matter to the engine are listed; everything
/// else is `android.view.View`, as upstream.
#[cfg(feature = "native-accessibility")]
fn android_class(role: accesskit::Role, toggle: bool) -> &'static str {
    use accesskit::Role;
    match role {
        Role::TextInput | Role::MultilineTextInput | Role::PasswordInput => {
            "android.widget.EditText"
        }
        Role::Slider => "android.widget.SeekBar",
        Role::ComboBox => "android.widget.Spinner",
        Role::Button if toggle => "android.widget.ToggleButton",
        Role::Button => "android.widget.Button",
        Role::CheckBox => "android.widget.CheckBox",
        Role::RadioButton => "android.widget.RadioButton",
        Role::RadioGroup => "android.widget.RadioGroup",
        Role::Switch => "android.widget.ToggleButton",
        Role::Image => "android.widget.ImageView",
        Role::Meter | Role::ProgressIndicator => "android.widget.ProgressBar",
        Role::TabList => "android.widget.TabWidget",
        Role::Grid | Role::Table | Role::TreeGrid => "android.widget.GridView",
        Role::List | Role::ListBox => "android.widget.ListView",
        Role::Dialog => "android.app.Dialog",
        Role::MenuItem | Role::MenuItemCheckBox | Role::MenuItemRadio => "android.view.MenuItem",
        Role::Label => "android.widget.TextView",
        _ => "android.view.View",
    }
}

/// Mirror of `accesskit_windows` 0.35 `control_type` for the roles whose
/// AccessKit role this change touches (node.rs: `Button` and
/// `DisclosureTriangle` both give `UIA_ButtonControlTypeId`).
#[cfg(feature = "native-accessibility")]
fn uia_control_type(role: accesskit::Role) -> &'static str {
    use accesskit::Role;
    match role {
        Role::Button | Role::DisclosureTriangle => "Button",
        Role::Link => "Hyperlink",
        Role::Tab => "TabItem",
        Role::TreeItem => "TreeItem",
        Role::SpinButton => "Spinner",
        Role::ListBoxOption => "ListItem",
        Role::Meter | Role::ProgressIndicator => "ProgressBar",
        Role::Splitter => "Separator",
        _ => "other",
    }
}

#[cfg(feature = "native-accessibility")]
fn published_role(role: AccessibilityRole) -> Result<accesskit::Role, String> {
    use iron_engine_ui::core::native_accessibility::AccessKitExt;
    let mut tree = tree_with_root();
    let root = tree.root.as_ref().map(|r| r.id);
    let id = WidgetId::next();
    tree.insert_node(AccessibleNode::new(id, role, LayoutRect::default()), root);
    let update = tree.to_accesskit(1.0).ok_or("no AccessKit update")?;
    update
        .nodes
        .iter()
        .find(|(n, _)| n.0 == id.0)
        .map(|(_, n)| n.role())
        .ok_or_else(|| format!("{role:?} missing"))
}

/// A disclosure must not reach TalkBack as a generic view.
#[cfg(feature = "native-accessibility")]
#[test]
fn disclosure_is_not_a_generic_android_view() -> Result<(), String> {
    let class = android_class(published_role(AccessibilityRole::Disclosure)?, false);
    assert_ne!(
        class, "android.view.View",
        "Disclosure reaches Android as a generic view"
    );
    Ok(())
}

/// Non-regression: what Windows (UI Automation) publishes per role
/// that the Android work looked at. Disclosure stays a Button control; the
/// others are unchanged because no Android-friendly role is also good for
/// Narrator.
#[cfg(feature = "native-accessibility")]
#[test]
fn windows_control_types_of_the_android_candidates_do_not_regress() -> Result<(), String> {
    for (role, expected) in [
        (AccessibilityRole::Disclosure, "Button"),
        (AccessibilityRole::Link, "Hyperlink"),
        (AccessibilityRole::Tab, "TabItem"),
        (AccessibilityRole::TreeItem, "TreeItem"),
        (AccessibilityRole::SpinButton, "Spinner"),
        (AccessibilityRole::ListBoxOption, "ListItem"),
        (AccessibilityRole::Meter, "ProgressBar"),
        (AccessibilityRole::Splitter, "Separator"),
        (AccessibilityRole::Separator, "Separator"),
    ] {
        assert_eq!(
            uia_control_type(published_role(role)?),
            expected,
            "{role:?}"
        );
    }
    Ok(())
}

/// Roles with no good choice for both systems stay generic views on
/// Android (registered, not forgotten). If AccessKit gains a class for one of
/// them this test says so.
#[cfg(feature = "native-accessibility")]
#[test]
fn android_roles_left_as_generic_views_are_registered() -> Result<(), String> {
    for role in [
        AccessibilityRole::Link,
        AccessibilityRole::Tab,
        AccessibilityRole::TreeItem,
        AccessibilityRole::SpinButton,
        AccessibilityRole::ListBoxOption,
        AccessibilityRole::Heading,
    ] {
        assert_eq!(
            android_class(published_role(role)?, false),
            "android.view.View",
            "{role:?}"
        );
    }
    Ok(())
}

/// The fixed separator and the draggable splitter already differ in the
/// native tree by actions and value, though both are `Splitter` (UIA
/// Separator).
#[cfg(feature = "native-accessibility")]
#[test]
fn fixed_separator_and_draggable_splitter_differ_in_the_native_tree() -> Result<(), String> {
    use accesskit::Action;
    use iron_engine_ui::core::native_accessibility::AccessKitExt;
    let mut tree = tree_with_root();
    let root = tree.root.as_ref().map(|r| r.id);
    let fixed = WidgetId::next();
    let drag = WidgetId::next();
    tree.insert_node(
        AccessibleNode::new(fixed, AccessibilityRole::Separator, LayoutRect::default())
            .with_focusable(false),
        root,
    );
    tree.insert_node(
        AccessibleNode::new(drag, AccessibilityRole::Splitter, LayoutRect::default())
            .with_focusable(true)
            .with_range(iron_engine_ui::core::accessibility::AccessibleRange::new(
                50.0, 0.0, 100.0,
            )),
        root,
    );
    let update = tree.to_accesskit(1.0).ok_or("no AccessKit update")?;
    let get = |id: WidgetId| {
        update
            .nodes
            .iter()
            .find(|(n, _)| n.0 == id.0)
            .map(|(_, n)| n.clone())
            .ok_or("node missing")
    };
    let (fixed, drag) = (get(fixed)?, get(drag)?);
    assert!(!fixed.supports_action(Action::Focus) && fixed.numeric_value().is_none());
    assert!(drag.supports_action(Action::Focus) && drag.numeric_value().is_some());
    Ok(())
}

/// The strength meter is published as a meter, not as a progress
/// bar, by the engine (the progress look comes from the OS libraries).
#[test]
fn meter_is_a_meter_and_not_a_progress_bar_in_the_engine() {
    assert_eq!(AccessibilityRole::Meter.aria(), Some("meter"));
    assert_ne!(
        AccessibilityRole::Meter.aria(),
        AccessibilityRole::ProgressBar.aria()
    );
}
