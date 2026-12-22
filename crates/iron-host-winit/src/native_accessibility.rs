//! AccessKit bridge. All actions are queued onto the existing host task queue;
//! native callbacks never access UI-thread widgets or perform user callbacks.
use accesskit::{Action, ActionRequest, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use iron_engine_core::core::{
    accessibility::{
        AccessibilityTree, AccessibleCurrent, AccessibleHasPopup, AccessibleLive, AccessibleNode,
        AccessibleOrientation, AccessibleSort, AccessibleToggled, NativeRole,
    },
    widget::WidgetId,
};
use iron_engine_core::layout::engine::LayoutBoxes;
// The system adapter (not built in the browser; see build.rs).
#[cfg(native_adapter)]
use crate::app::host_job;
#[cfg(native_adapter)]
use accesskit::{ActionHandler, ActivationHandler, DeactivationHandler};
#[cfg(native_adapter)]
use iron_engine_core::core::conductor::{MainHandle, Priority};
#[cfg(native_adapter)]
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
#[cfg(native_adapter)]
use winit::window::{Window, WindowId};

/// AccessKit role for a native role of the role table. The `match` has no
/// wildcard arm: a new [`NativeRole`] does not compile until it is converted
/// here. A text field is refined by the node's password and multiline flags.
fn accesskit_role(native: NativeRole, src: &AccessibleNode) -> Role {
    match native {
        NativeRole::Window => Role::Window,
        NativeRole::Dialog => Role::Dialog,
        NativeRole::Button => Role::Button,
        NativeRole::CheckBox => Role::CheckBox,
        NativeRole::RadioButton => Role::RadioButton,
        NativeRole::Switch => Role::Switch,
        NativeRole::TextInput => {
            if src.is_password {
                Role::PasswordInput
            } else if src.multiline {
                Role::MultilineTextInput
            } else {
                Role::TextInput
            }
        }
        NativeRole::Table => Role::Table,
        NativeRole::Row => Role::Row,
        NativeRole::Cell => Role::Cell,
        NativeRole::ColumnHeader => Role::ColumnHeader,
        NativeRole::RowHeader => Role::RowHeader,
        NativeRole::Tree => Role::Tree,
        NativeRole::TreeItem => Role::TreeItem,
        NativeRole::TreeGrid => Role::TreeGrid,
        NativeRole::SpinButton => Role::SpinButton,
        NativeRole::Meter => Role::Meter,
        NativeRole::MenuBar => Role::MenuBar,
        NativeRole::MenuItemCheckBox => Role::MenuItemCheckBox,
        NativeRole::MenuItemRadio => Role::MenuItemRadio,
        // AccessKit has no plain separator role; Chromium maps ARIA
        // `separator` to its splitter role too (not focusable here).
        NativeRole::Splitter => Role::Splitter,
        NativeRole::Tab => Role::Tab,
        NativeRole::TabList => Role::TabList,
        NativeRole::TabPanel => Role::TabPanel,
        NativeRole::Menu => Role::Menu,
        NativeRole::MenuItem => Role::MenuItem,
        NativeRole::List => Role::List,
        NativeRole::ListItem => Role::ListItem,
        NativeRole::Label => Role::Label,
        NativeRole::ProgressIndicator => Role::ProgressIndicator,
        NativeRole::Slider => Role::Slider,
        NativeRole::Group => Role::Group,
        NativeRole::RadioGroup => Role::RadioGroup,
        NativeRole::Heading => Role::Heading,
        NativeRole::Link => Role::Link,
        NativeRole::Image => Role::Image,
        NativeRole::ComboBox => Role::ComboBox,
        NativeRole::ListBox => Role::ListBox,
        NativeRole::ListBoxOption => Role::ListBoxOption,
        NativeRole::Toolbar => Role::Toolbar,
        NativeRole::Tooltip => Role::Tooltip,
        NativeRole::Alert => Role::Alert,
        NativeRole::Status => Role::Status,
        NativeRole::Grid => Role::Grid,
        NativeRole::GridCell => Role::GridCell,
        NativeRole::ScrollBar => Role::ScrollBar,
        NativeRole::Navigation => Role::Navigation,
    }
}

/// AccessKit conversion of the portable [`AccessibilityTree`] (an extension
/// trait because the tree lives in `iron-engine-core`, which has no accesskit).
pub trait AccessKitExt {
    /// IDs and logical bounds are shared with input. Scale is applied once at
    /// the AccessKit root transform, as required by its winit adapters.
    fn to_accesskit(&self, scale: f64) -> Option<TreeUpdate>;
}

impl AccessKitExt for AccessibilityTree {
    fn to_accesskit(&self, scale: f64) -> Option<TreeUpdate> {
        let root = self.root.as_ref()?;
        let mut nodes = Vec::new();
        let mut ids: Vec<_> = self.nodes.keys().copied().collect();
        ids.sort_by_key(|id| id.0);
        for id in ids {
            let Some(src) = self.nodes.get(&id) else {
                continue;
            };
            let role = accesskit_role(src.role.native(), src);
            let mut node = Node::new(role);
            let r = src.bounds;
            node.set_bounds(accesskit::Rect::new(
                r.x as f64,
                r.y as f64,
                (r.x + r.width) as f64,
                (r.y + r.height) as f64,
            ));
            if let Some(label) = &src.label {
                node.set_label(label.clone());
            }
            if let Some(value) = &src.value {
                node.set_value(value.clone());
            }
            if let Some(description) = &src.description {
                node.set_description(description.clone());
            }
            if let Some(keys) = &src.key_shortcuts {
                node.set_keyboard_shortcut(keys.clone());
            }
            if let Some(active) = src
                .active_descendant
                .filter(|id| self.nodes.contains_key(id))
            {
                node.set_active_descendant(NodeId(active.0));
            }
            if src.is_invalid {
                node.set_invalid(accesskit::Invalid::True);
            }
            if src.is_disabled {
                node.set_disabled();
            }
            if let Some(selected) = src.selected {
                node.set_selected(selected);
            }
            if src.is_focusable && !src.is_disabled {
                node.add_action(Action::Focus);
            }
            if src.activates() && !src.is_disabled {
                node.add_action(Action::Click);
                // Disclosure (sheet handle, menu button, accordion): the
                // reader offers Expand or Collapse, and either toggles it.
                match src.expanded {
                    Some(false) => node.add_action(Action::Expand),
                    Some(true) => node.add_action(Action::Collapse),
                    None => {}
                }
            }
            // Typed state; nothing is inferred from the text of `value`.
            if let Some(toggled) = src.toggled {
                node.set_toggled(match toggled {
                    AccessibleToggled::True => accesskit::Toggled::True,
                    AccessibleToggled::Mixed => accesskit::Toggled::Mixed,
                    AccessibleToggled::False => accesskit::Toggled::False,
                });
            }
            if let Some(expanded) = src.expanded {
                node.set_expanded(expanded);
            }
            // Aria-busy (skeleton, blocked UI).
            if src.busy {
                node.set_busy();
            }
            // Modal dialogs, declared orientation, hidden nodes.
            if src.modal {
                node.set_modal();
            }
            if src.hidden {
                node.set_hidden();
            }
            if let Some(orientation) = src.orientation {
                node.set_orientation(match orientation {
                    AccessibleOrientation::Horizontal => accesskit::Orientation::Horizontal,
                    AccessibleOrientation::Vertical => accesskit::Orientation::Vertical,
                });
            }
            if let Some(live) = src.live {
                node.set_live(match live {
                    AccessibleLive::Off => accesskit::Live::Off,
                    AccessibleLive::Polite => accesskit::Live::Polite,
                    AccessibleLive::Assertive => accesskit::Live::Assertive,
                });
            }
            if let Some(level) = src.level {
                node.set_level(level);
            }
            // Table, set, popup and form semantics.
            if let Some(sort) = src.sort {
                node.set_sort_direction(match sort {
                    AccessibleSort::Ascending => accesskit::SortDirection::Ascending,
                    AccessibleSort::Descending => accesskit::SortDirection::Descending,
                    AccessibleSort::Other => accesskit::SortDirection::Other,
                });
            }
            if let Some(current) = src.current {
                node.set_aria_current(match current {
                    AccessibleCurrent::True => accesskit::AriaCurrent::True,
                    AccessibleCurrent::Page => accesskit::AriaCurrent::Page,
                    AccessibleCurrent::Step => accesskit::AriaCurrent::Step,
                    AccessibleCurrent::Location => accesskit::AriaCurrent::Location,
                    AccessibleCurrent::Date => accesskit::AriaCurrent::Date,
                    AccessibleCurrent::Time => accesskit::AriaCurrent::Time,
                });
            }
            if let Some(pos) = src.pos_in_set {
                node.set_position_in_set(pos);
            }
            if let Some(size) = src.set_size {
                node.set_size_of_set(size);
            }
            if src.multiselectable {
                node.set_multiselectable();
            }
            if src.required {
                node.set_required();
            }
            if let Some(v) = src.row_index {
                node.set_row_index(v);
            }
            if let Some(v) = src.column_index {
                node.set_column_index(v);
            }
            if let Some(v) = src.row_span {
                node.set_row_span(v);
            }
            if let Some(v) = src.column_span {
                node.set_column_span(v);
            }
            let controls: Vec<_> = src
                .controls
                .iter()
                .filter(|id| self.nodes.contains_key(id))
                .map(|id| NodeId(id.0))
                .collect();
            if !controls.is_empty() {
                node.set_controls(controls);
            }
            if let Some(popup) = src.has_popup {
                node.set_has_popup(match popup {
                    AccessibleHasPopup::Menu => accesskit::HasPopup::Menu,
                    AccessibleHasPopup::ListBox => accesskit::HasPopup::Listbox,
                    AccessibleHasPopup::Tree => accesskit::HasPopup::Tree,
                    AccessibleHasPopup::Grid => accesskit::HasPopup::Grid,
                    AccessibleHasPopup::Dialog => accesskit::HasPopup::Dialog,
                });
            }
            if let Some(range) = src.range {
                node.set_numeric_value(range.value);
                // An unbounded side is left out (it was ±f64::MAX).
                if let Some(min) = range.min_bound() {
                    node.set_min_numeric_value(min);
                }
                if let Some(max) = range.max_bound() {
                    node.set_max_numeric_value(max);
                }
                node.set_numeric_value_step(range.effective_step());
                if !src.is_disabled {
                    node.add_action(Action::Increment);
                    node.add_action(Action::Decrement);
                    node.add_action(Action::SetValue);
                }
            }
            // A scrolling node: its offsets, their range and the page
            // actions; every node can be scrolled into view.
            if let Some(scroll) = src.scroll {
                node.set_scroll_x(f64::from(scroll.x) * scale);
                node.set_scroll_x_min(0.0);
                node.set_scroll_x_max(f64::from(scroll.x_max) * scale);
                node.set_scroll_y(f64::from(scroll.y) * scale);
                node.set_scroll_y_min(0.0);
                node.set_scroll_y_max(f64::from(scroll.y_max) * scale);
                if !src.is_disabled {
                    if scroll.can_scroll_back() {
                        node.add_action(Action::ScrollUp);
                    }
                    if scroll.can_scroll_forward() {
                        node.add_action(Action::ScrollDown);
                    }
                }
            }
            node.add_action(Action::ScrollIntoView);
            if let Some(children) = self.children.get(&id) {
                node.set_children(children.iter().map(|id| NodeId(id.0)).collect::<Vec<_>>());
                // A child scrolled out keeps its real place; the
                // parent clips, so the platform reports that child offscreen
                // (UIA `IsOffscreen`, Android `isVisibleToUser`).
                if children
                    .iter()
                    .any(|c| self.nodes.get(c).is_some_and(|n| n.offscreen))
                {
                    node.set_clips_children();
                }
            }
            if let Some(text) = &src.text {
                use unicode_segmentation::UnicodeSegmentation;
                // AccessKit encodes the length of each
                // character in a u8. A grapheme longer than 255 bytes (a pathological
                // combining sequence) does not fit; this used to drop the
                // TextRun of the whole field. Now only the affected run is left out
                // and the selection is anchored at the nearest emitted run.
                let runs: Vec<_> = text
                    .native_runs()
                    .into_iter()
                    .filter(|(_, value, _)| value.graphemes(true).all(|g| g.len() <= 255))
                    .collect();
                if let Some(first_run) = runs.first() {
                    let mut children = self
                        .children
                        .get(&id)
                        .map(|ids| ids.iter().map(|id| NodeId(id.0)).collect::<Vec<_>>())
                        .unwrap_or_default();
                    for (run_id, value, _) in &runs {
                        let mut run = Node::new(Role::TextRun);
                        run.set_value(value.clone());
                        run.set_character_lengths(
                            value
                                .graphemes(true)
                                .map(|g| g.len() as u8)
                                .collect::<Vec<_>>(),
                        );
                        if let Some(geometry) = text.geometry.iter().find(|g| g.id == *run_id) {
                            run.set_bounds(accesskit::Rect {
                                x0: geometry.bounds.x as f64,
                                y0: geometry.bounds.y as f64,
                                x1: (geometry.bounds.x + geometry.bounds.width) as f64,
                                y1: (geometry.bounds.y + geometry.bounds.height) as f64,
                            });
                            run.set_character_positions(geometry.positions.clone());
                            run.set_character_widths(geometry.widths.clone());
                            run.set_text_direction(if geometry.rtl {
                                accesskit::TextDirection::RightToLeft
                            } else {
                                accesskit::TextDirection::LeftToRight
                            });
                            run.set_transform(accesskit::Affine::new(
                                geometry.transform.0.map(|v| v as f64),
                            ));
                        } else {
                            run.set_bounds(node.bounds().unwrap_or_default());
                        }
                        node.set_clips_children();
                        nodes.push((NodeId(run_id.0), run));
                        children.push(NodeId(run_id.0));
                    }
                    node.set_children(children);
                    let position =
                        |index: usize, affinity: iron_engine_core::text::layout::CaretAffinity| {
                            let (run, value, start) = runs
                                .iter()
                                .rev()
                                .find(|(_, _, offset)| {
                                    if affinity
                                        == iron_engine_core::text::layout::CaretAffinity::Trailing
                                        && index > 0
                                    {
                                        *offset < index
                                    } else {
                                        *offset <= index
                                    }
                                })
                                .unwrap_or(first_run);
                            accesskit::TextPosition {
                                node: NodeId(run.0),
                                character_index: index
                                    .saturating_sub(*start)
                                    .min(iron_engine_core::text::grapheme_count(value)),
                            }
                        };
                    node.set_text_selection(accesskit::TextSelection {
                        anchor: position(text.anchor, text.anchor_affinity),
                        focus: position(text.focus, text.focus_affinity),
                    });
                    if !src.is_disabled {
                        node.add_action(Action::SetTextSelection);
                    }
                }
                if text.readonly {
                    node.set_read_only();
                } else if !src.is_disabled {
                    node.add_action(Action::SetValue);
                }
            }
            if id == root.id {
                node.set_transform(accesskit::Affine::scale(
                    if scale.is_finite() && scale > 0.0 {
                        scale
                    } else {
                        1.0
                    },
                ));
            }
            nodes.push((NodeId(id.0), node));
        }
        Some(TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(NodeId(root.id.0))),
            tree_id: TreeId::ROOT,
            focus: NodeId(self.find_focused().map_or(root.id, |n| n.id).0),
        })
    }
}

/// Where what the screen reader receives (`update`) differs from what the
/// widgets declared (`tree`), one line per problem: a declared node that
/// is missing, a name that changed, an action that was dropped, an
/// interactive node with no name or no role, children out of order.
/// Hidden nodes are left out (the reader skips them).
pub fn platform_mismatches(tree: &AccessibilityTree, update: &TreeUpdate) -> Vec<String> {
    let sent: std::collections::HashMap<u64, &Node> =
        update.nodes.iter().map(|(id, node)| (id.0, node)).collect();
    let mut ids: Vec<_> = tree.nodes.keys().copied().collect();
    ids.sort_by_key(|id| id.0);
    let mut out = Vec::new();
    for id in ids {
        let Some(src) = tree.nodes.get(&id).filter(|n| !n.hidden) else {
            continue;
        };
        let name = src.label.as_deref().unwrap_or("");
        let at = format!("#{} {:?} \"{name}\"", id.0, src.role);
        let Some(node) = sent.get(&id.0) else {
            out.push(format!("{at}: declared but not sent to the screen reader"));
            continue;
        };
        if node.label() != src.label.as_deref() {
            out.push(format!(
                "{at}: the screen reader gets the name {:?}",
                node.label()
            ));
        }
        let usable = !src.is_disabled;
        if usable && src.activates() && !node.supports_action(Action::Click) {
            out.push(format!("{at}: activates, but the reader has no click"));
        }
        if usable && src.is_focusable && !node.supports_action(Action::Focus) {
            out.push(format!(
                "{at}: takes focus, but the reader cannot move it there"
            ));
        }
        let interactive = node.supports_action(Action::Click)
            || node.supports_action(Action::Focus)
            || node.supports_action(Action::SetValue);
        if interactive {
            let named = node.label().is_some_and(|l| !l.trim().is_empty())
                || node.value().is_some_and(|v| !v.trim().is_empty())
                || node.description().is_some_and(|d| !d.trim().is_empty());
            if !named {
                out.push(format!("{at}: interactive with no name the reader can say"));
            }
            if matches!(node.role(), Role::Unknown | Role::GenericContainer) {
                out.push(format!(
                    "{at}: interactive with no role (the reader says {:?})",
                    node.role()
                ));
            }
        }
        let declared: Vec<u64> = tree
            .children
            .get(&id)
            .map(|c| c.iter().map(|c| c.0).collect())
            .unwrap_or_default();
        let given: Vec<u64> = node.children().iter().map(|c| c.0).collect();
        if !given.starts_with(&declared) {
            out.push(format!(
                "{at}: children {declared:?} reach the reader as {given:?}"
            ));
        }
    }
    out
}

#[cfg(native_adapter)]
/// State shared between the adapter's handlers (called by the platform on
/// the main thread) and the host's publication.
#[derive(Clone)]
struct BridgeState {
    /// Last full tree published while an assistive technology listened; the
    /// answer to the next `request_initial_tree`. `None` when it may be stale.
    snapshot: Arc<Mutex<Option<Arc<TreeUpdate>>>>,
    /// The next publication sends the whole tree, not a delta.
    need_full: Arc<AtomicBool>,
    /// An assistive technology requested the tree.
    active: Arc<AtomicBool>,
    /// After the next full publication, tell the platform the
    /// whole screen changed.
    screen_changed: Arc<AtomicBool>,
}

#[cfg(native_adapter)]
impl BridgeState {
    fn new() -> Self {
        Self {
            snapshot: Arc::new(Mutex::new(None)),
            need_full: Arc::new(AtomicBool::new(true)),
            active: Arc::new(AtomicBool::new(false)),
            screen_changed: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Answer to `request_initial_tree` and whether the host must be woken
    /// for a full publication.
    fn initial_tree(&self) -> (Option<TreeUpdate>, bool) {
        // The host skips semantic work while no assistive technology listens,
        // so any stored snapshot may be stale: wake it for a full publish.
        let was_active = self.active.swap(true, Ordering::AcqRel);
        let snapshot = self
            .snapshot
            .lock()
            .ok()
            .and_then(|s| s.as_deref().cloned());
        let wake = snapshot.is_none() || !was_active;
        if wake {
            self.need_full.store(true, Ordering::Release);
        }
        (snapshot, wake)
    }

    /// The platform switched the adapter off (iOS: any
    /// accessibility status notification with VoiceOver off). The host stops
    /// building the tree, so the snapshot ages from here: drop it. The next
    /// activation answers with no tree (a placeholder) and the full tree
    /// follows on the next frame, instead of a tree from before the pause.
    fn deactivate(&self) {
        self.active.store(false, Ordering::Release);
        if let Ok(mut snapshot) = self.snapshot.lock() {
            *snapshot = None;
        }
        self.need_full.store(true, Ordering::Release);
    }

    /// The window came back (resume, a modal dismissed). The
    /// next publication is the whole tree, followed by ScreenChanged; until
    /// then no stale snapshot is handed out.
    fn invalidate(&self) {
        if let Ok(mut snapshot) = self.snapshot.lock() {
            *snapshot = None;
        }
        self.need_full.store(true, Ordering::Release);
        self.screen_changed.store(true, Ordering::Release);
    }

    /// The tree to publish, made by `convert`, and the one published last.
    /// `None`, with nothing converted and nothing kept, while no assistive
    /// technology listens: the tree may be built for an automation client or
    /// the inspector alone, and what was kept from it would be old when one
    /// comes (it is woken for a whole tree, see [`Self::initial_tree`]).
    fn next(
        &self,
        previous: &mut Option<Arc<TreeUpdate>>,
        convert: impl FnOnce() -> Option<TreeUpdate>,
    ) -> Option<(Arc<TreeUpdate>, Option<Arc<TreeUpdate>>)> {
        if !self.active.load(Ordering::Acquire) {
            *previous = None;
            return None;
        }
        let full = Arc::new(convert()?);
        if let Ok(mut snapshot) = self.snapshot.lock() {
            *snapshot = Some(full.clone());
        }
        Some((full.clone(), previous.replace(full)))
    }

    /// What the platform is told: the whole of `full` when it needs it, else
    /// the nodes that are not as they were in `previous`.
    fn update(&self, full: &TreeUpdate, previous: Option<&TreeUpdate>) -> TreeUpdate {
        let whole = self.need_full.swap(false, Ordering::AcqRel);
        let Some(previous) = previous.filter(|p| !whole && p.tree == full.tree) else {
            return full.clone();
        };
        let old: std::collections::HashMap<_, _> = previous
            .nodes
            .iter()
            .map(|(id, node)| (*id, node))
            .collect();
        TreeUpdate {
            nodes: full
                .nodes
                .iter()
                .filter(|(id, node)| old.get(id).is_none_or(|old| *old != node))
                .cloned()
                .collect(),
            tree: None,
            tree_id: full.tree_id,
            focus: full.focus,
        }
    }
}

#[cfg(native_adapter)]
struct Activate {
    state: BridgeState,
    sender: MainHandle,
}
#[cfg(native_adapter)]
impl ActivationHandler for Activate {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        let (snapshot, wake) = self.state.initial_tree();
        crate::log::log_info!(
            "[iron-engine-ui] accessibility: request_initial_tree ({})",
            if snapshot.is_some() {
                "snapshot"
            } else {
                "placeholder, full tree next frame"
            }
        );
        if wake {
            let _ = self.sender.post(|ctx| ctx.request_redraw());
        }
        snapshot
    }
}
#[cfg(native_adapter)]
struct Actions {
    sender: MainHandle,
    window: WindowId,
}
#[cfg(native_adapter)]
impl ActionHandler for Actions {
    fn do_action(&mut self, request: ActionRequest) {
        let id = self.window;
        // An action may change any widget state: redraw and rebind like the
        // legacy task queue did.
        let _ = self.sender.post_with(
            Priority::Urgent,
            host_job(move |app| {
                app.dispatch_accessibility_action(id, request);
                app.after_external_change();
            }),
        );
    }
}
#[cfg(native_adapter)]
struct Deactivate(BridgeState);
#[cfg(native_adapter)]
impl DeactivationHandler for Deactivate {
    fn deactivate_accessibility(&mut self) {
        crate::log::log_info!("[iron-engine-ui] accessibility: deactivated by the platform");
        self.0.deactivate();
    }
}
#[cfg(native_adapter)]
pub(crate) struct NativeAccessibility {
    pub adapter: crate::system_adapter::SystemAdapter,
    /// The system adapter is empty on Android; there the tree goes to
    /// TalkBack and UI tests through the activity view instead.
    #[cfg(target_os = "android")]
    android: Option<iron_platform_android::a11y::AndroidAccessibility>,
    state: BridgeState,
    previous: Option<Arc<TreeUpdate>>,
}
#[cfg(native_adapter)]
impl std::fmt::Debug for NativeAccessibility {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeAccessibility")
            .finish_non_exhaustive()
    }
}
#[cfg(native_adapter)]
impl NativeAccessibility {
    pub fn new(window: &Window, sender: MainHandle) -> Self {
        let state = BridgeState::new();
        #[cfg(target_os = "android")]
        let android = iron_platform_android::a11y::AndroidAccessibility::new(
            Activate {
                state: state.clone(),
                sender: sender.clone(),
            },
            Actions {
                sender: sender.clone(),
                window: window.id(),
            },
        )
        .map_err(|error| crate::log::log_warn!("[iron-engine-ui] Android accessibility: {error}"))
        .ok();
        let adapter = crate::system_adapter::SystemAdapter::new(
            window,
            Activate {
                state: state.clone(),
                sender: sender.clone(),
            },
            Actions {
                sender,
                window: window.id(),
            },
            Deactivate(state.clone()),
        );
        Self {
            adapter,
            #[cfg(target_os = "android")]
            android,
            state,
            previous: None,
        }
    }
    /// True once an assistive technology asked for the tree. Hosts build the
    /// semantic tree only then; until that request, `request_initial_tree`
    /// answers with no tree and wakes the host, which publishes a full one.
    pub fn is_active(&self) -> bool {
        self.state.active.load(Ordering::Acquire)
    }
    /// The next publication must send the whole tree (first request,
    /// the window came back, the platform dropped the snapshot). A frame in
    /// which nothing changed still publishes then: the tree published last
    /// is no longer what the platform holds.
    pub fn needs_full(&self) -> bool {
        self.state.need_full.load(Ordering::Acquire)
    }
    /// The window came back to the screen (resume, a full-screen
    /// modal dismissed). The next publication sends the whole tree and then
    /// posts ScreenChanged, so VoiceOver and XCTest read it again.
    pub fn screen_changed(&mut self) {
        self.state.invalidate();
    }
    /// Hands the tree to the platform. Nothing is done while no assistive
    /// technology listens, whoever else the tree was built for.
    pub fn publish(&mut self, tree: &AccessibilityTree, scale: f64) {
        let state = &self.state;
        let Some((full, previous)) = state.next(&mut self.previous, || tree.to_accesskit(scale))
        else {
            return;
        };
        let update = || state.update(&full, previous.as_deref());
        #[cfg(target_os = "android")]
        if let Some(android) = &mut self.android {
            android.update_if_active(update);
            return;
        }
        self.adapter.update_if_active(update);
        if state.screen_changed.swap(false, Ordering::AcqRel) {
            // Unsupported off iOS: nothing to tell.
            let _ = crate::platform::shared().window.post_screen_changed();
        }
    }
}

/// Validated action delivery independent of the native adapter, for custom hosts
/// and deterministic tests. Unsupported actions do nothing. The request is
/// turned into a [`SemanticAction`](iron_engine_core::core::accessibility::SemanticAction)
/// (or a text selection) and delivered by
/// [`iron_engine_core::core::semantic_dispatch`], the same dispatcher as the page
/// bridge (`web_bridge::dispatch_semantic_action`).
pub fn dispatch_action(
    request: &ActionRequest,
    root: &mut Box<dyn iron_engine_core::core::widget::Widget>,
    manager: &mut iron_engine_core::core::interaction::InteractionManager,
    hits: &[iron_engine_core::core::interaction::WidgetHitBox],
    boxes: &LayoutBoxes,
) -> bool {
    use iron_engine_core::core::accessibility::SemanticAction;
    use iron_engine_core::core::semantic_dispatch::{
        dispatch_semantic_action, dispatch_text_selection,
    };
    if request.target_tree != TreeId::ROOT {
        return false;
    }
    let id = WidgetId(request.target_node.0);
    let action = match (request.action, &request.data) {
        (Action::Focus, _) => SemanticAction::Focus(id),
        (Action::Click, _) => SemanticAction::Click(id),
        (Action::Expand, _) => SemanticAction::Expand(id),
        (Action::Collapse, _) => SemanticAction::Collapse(id),
        (Action::Increment, _) => SemanticAction::Increment(id),
        (Action::Decrement, _) => SemanticAction::Decrement(id),
        (Action::ScrollUp, _) => SemanticAction::ScrollUp(id),
        (Action::ScrollDown, _) => SemanticAction::ScrollDown(id),
        (Action::ScrollIntoView, _) => SemanticAction::ScrollIntoView(id),
        (Action::SetValue, Some(accesskit::ActionData::NumericValue(v))) => {
            SemanticAction::SetNumeric(id, *v)
        }
        (Action::SetValue, Some(accesskit::ActionData::Value(v))) => {
            SemanticAction::SetValue(id, v.to_string())
        }
        (Action::SetTextSelection, Some(accesskit::ActionData::SetTextSelection(selection))) => {
            let selection = *selection;
            // AccessKit positions name a text run node and a grapheme in it.
            let resolve = |text: &iron_engine_core::core::accessibility::AccessibleText| {
                let runs = text.native_runs();
                let position = |point: accesskit::TextPosition| {
                    runs.iter()
                        .find(|(id, _, _)| NodeId(id.0) == point.node)
                        .and_then(|(_, value, offset)| {
                            (point.character_index <= iron_engine_core::text::grapheme_count(value))
                                .then_some(offset + point.character_index)
                        })
                };
                Some((position(selection.anchor)?, position(selection.focus)?))
            };
            return dispatch_text_selection(id, resolve, root, manager, hits, boxes);
        }
        _ => return false,
    };
    dispatch_semantic_action(&action, root, manager, hits, boxes)
}

// The adapter's state: built where the adapter is.
#[cfg(test)]
#[allow(clippy::expect_used)]
mod mismatch_tests {
    use super::*;
    use iron_engine_core::core::accessibility::AccessibilityRole;

    fn node(id: u64, role: AccessibilityRole, label: &str) -> AccessibleNode {
        let bounds = iron_engine_core::layout::engine::LayoutRect {
            x: 0.0,
            y: id as f32 * 40.0,
            width: 100.0,
            height: 40.0,
        };
        let mut node = AccessibleNode::new(WidgetId(id), role, bounds);
        if !label.is_empty() {
            node.label = Some(label.to_owned());
        }
        node
    }

    fn tree(nodes: Vec<AccessibleNode>) -> AccessibilityTree {
        let mut tree = AccessibilityTree::new();
        tree.insert_node(node(1, AccessibilityRole::Window, "App"), None);
        for n in nodes {
            tree.insert_node(n, Some(WidgetId(1)));
        }
        tree
    }

    #[test]
    fn what_the_widgets_declare_reaches_the_reader_unchanged() {
        let mut save = node(2, AccessibilityRole::Button, "Save");
        save.is_focusable = true;
        let tree = tree(vec![save, node(3, AccessibilityRole::StaticText, "Hello")]);
        let update = tree.to_accesskit(1.0).expect("a tree");
        assert_eq!(platform_mismatches(&tree, &update), Vec::<String>::new());
    }

    #[test]
    fn a_dropped_node_a_new_name_and_a_nameless_button_are_named() {
        let mut save = node(2, AccessibilityRole::Button, "Save");
        save.is_focusable = true;
        let mut blank = node(3, AccessibilityRole::Button, "");
        blank.is_focusable = true;
        let tree = tree(vec![
            save,
            blank,
            node(4, AccessibilityRole::StaticText, "Hello"),
        ]);
        let mut update = tree.to_accesskit(1.0).expect("a tree");
        update.nodes.retain(|(id, _)| id.0 != 4);
        for (id, node) in &mut update.nodes {
            if id.0 == 2 {
                node.set_label("Sav".to_owned());
            }
        }
        let found = platform_mismatches(&tree, &update);
        let has = |text: &str| found.iter().any(|f| f.contains(text));
        assert!(has("#4") && has("not sent"), "{found:?}");
        assert!(has("#2") && has("\"Sav\""), "{found:?}");
        assert!(has("#3") && has("no name"), "{found:?}");
        assert_eq!(found.len(), 3, "{found:?}");
    }
}

#[cfg(all(test, native_adapter))]
#[allow(clippy::expect_used)]
mod bridge_tests {
    use super::*;

    fn tree(label: &str) -> TreeUpdate {
        let mut root = Node::new(Role::Window);
        root.set_label(label.to_owned());
        TreeUpdate {
            nodes: vec![(NodeId(1), root)],
            tree: Some(TreeInfo::new(NodeId(1))),
            tree_id: TreeId::ROOT,
            focus: NodeId(1),
        }
    }

    #[test]
    fn after_the_platform_deactivates_the_bridge_no_stale_tree_is_handed_out() {
        let state = BridgeState::new();
        let (first, wake) = state.initial_tree();
        assert!(
            first.is_none() && wake,
            "first request: placeholder and a wake"
        );
        state.need_full.store(false, Ordering::Release);
        assert!(state
            .next(&mut None, || Some(tree("before the picker")))
            .is_some());

        // iOS StatusObserver with VoiceOver off: the host stops publishing.
        state.deactivate();
        assert!(!state.active.load(Ordering::Acquire));

        // XCTest asks again after the picker: no tree from before the pause.
        let (snapshot, wake) = state.initial_tree();
        assert!(
            snapshot.is_none(),
            "a stale snapshot would show pre-picker frames"
        );
        assert!(wake, "the host is woken");
        assert!(
            state.need_full.load(Ordering::Acquire),
            "and publishes the whole tree"
        );
    }

    #[test]
    fn coming_back_to_the_screen_sends_the_whole_tree_then_screen_changed_once() {
        let state = BridgeState::new();
        let _ = state.initial_tree();
        state.need_full.store(false, Ordering::Release);
        assert!(state.next(&mut None, || Some(tree("editor"))).is_some());

        state.invalidate();
        assert!(
            state.need_full.load(Ordering::Acquire),
            "full tree, not a delta"
        );
        assert!(state.screen_changed.swap(false, Ordering::AcqRel));
        assert!(!state.screen_changed.load(Ordering::Acquire), "posted once");
        let (snapshot, wake) = state.initial_tree();
        assert!(
            snapshot.is_none() && wake,
            "no snapshot from before the pause"
        );
    }

    #[test]
    fn a_tree_built_for_someone_else_is_not_converted_until_a_reader_asks() {
        let state = BridgeState::new();
        let (mut previous, mut converted) = (None, 0);
        for _ in 0..5 {
            let told = state.next(&mut previous, || {
                converted += 1;
                Some(tree("for an automation client"))
            });
            assert!(told.is_none());
        }
        assert_eq!(converted, 0);

        let (snapshot, wake) = state.initial_tree();
        assert!(snapshot.is_none() && wake, "nothing old, and a wake");
        let whole = tree("as it is now");
        let (full, last) = state
            .next(&mut previous, || Some(whole.clone()))
            .expect("a reader listens");
        assert_eq!(state.update(&full, last.as_deref()), whole);
        assert_eq!(state.initial_tree(), (Some(whole.clone()), false));

        // From then on, only what changed.
        let (full, last) = state
            .next(&mut previous, || Some(whole.clone()))
            .expect("a reader listens");
        let update = state.update(&full, last.as_deref());
        assert!(update.nodes.is_empty() && update.tree.is_none());
        let mut changed = whole.clone();
        changed
            .nodes
            .push((NodeId(77), accesskit::Node::new(accesskit::Role::Button)));
        let (full, last) = state
            .next(&mut previous, || Some(changed.clone()))
            .expect("a reader listens");
        let update = state.update(&full, last.as_deref());
        assert_eq!(update.nodes, changed.nodes[whole.nodes.len()..]);
        assert_eq!(update.focus, changed.focus);
    }
}
