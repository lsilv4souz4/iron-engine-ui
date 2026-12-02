//! Tree (`Md3TreeView`) with lazy `TreeProvider` and `VecTreeProvider`
//! adapter: virtualization of 100,000 flattened nodes, APG treeview
//! keyboard, tri-state checkbox, lazy loading on the virtual clock,
//! accessibility, matrix and rest.

use crate::support;
use support::*;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleToggled};
use iron_engine_ui::core::conductor::{HeadlessHost, MainHandle, TaskHandle, TestRuntime};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::tree_view::{
    ChildReply, ChildState, Md3TreeView, NodeId, TreeNode, TreeProvider, TreeSelection,
    VecTreeProvider,
};
use iron_engine_ui::widgets::CheckState;

const W: f32 = 400.0;
const H: f32 = 400.0;

fn tree(root: &dyn Widget) -> Result<&Md3TreeView, String> {
    root.downcast_ref::<Md3TreeView>()
        .ok_or_else(|| "root is not Md3TreeView".to_string())
}

fn tree_mut(root: &mut Box<dyn Widget>) -> Result<&mut Md3TreeView, String> {
    root.downcast_mut::<Md3TreeView>()
        .ok_or_else(|| "root is not Md3TreeView".to_string())
}

fn text(s: &str) -> DomEvent {
    DomEvent::new(DomEventKind::TextInput(s.to_owned()))
}

fn press(root: &mut Box<dyn Widget>, code: u32) -> EventResponse {
    root.handle_event(&key(code), LayoutRect::default())
}

/// src/{main.rs, lib.rs, util/{a.rs, b.rs}}, docs/{guia.md}, Cargo.toml, README.md
fn project() -> VecTreeProvider {
    VecTreeProvider::new(vec![
        TreeNode::new("src").with_children(vec![
            TreeNode::new("main.rs"),
            TreeNode::new("lib.rs"),
            TreeNode::new("util").with_children(vec![TreeNode::new("a.rs"), TreeNode::new("b.rs")]),
        ]),
        TreeNode::new("docs").with_child(TreeNode::new("guia.md")),
        TreeNode::new("Cargo.toml"),
        TreeNode::new("README.md"),
    ])
}

fn labels(t: &Md3TreeView) -> Vec<String> {
    (0..t.visible_len())
        .filter_map(|i| t.visible_label(i))
        .collect()
}

fn focused_label(root: &dyn Widget) -> Option<String> {
    let t = root.downcast_ref::<Md3TreeView>()?;
    t.visible_label(t.focus_index())
}

#[test]
fn a_hundred_thousand_flattened_nodes_create_at_most_forty_rows() -> Result<(), String> {
    let roots: Vec<TreeNode> = (0..100)
        .map(|r| {
            TreeNode::new(format!("Pasta {r:03}")).with_children(
                (0..999)
                    .map(|f| TreeNode::new(format!("arquivo-{r:03}-{f:03}.txt")))
                    .collect(),
            )
        })
        .collect();
    let provider = VecTreeProvider::new(roots);
    let expanded: Vec<NodeId> = (0..100).collect();
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeView::new(provider)
            .with_expanded(expanded)
            .with_height(H),
    );
    assert_eq!(tree(root.as_ref())?.visible_len(), 100_000);
    let frame = Frame::draw(&mut root, W, H);
    let t = tree(root.as_ref())?;
    assert!(t.mounted_count() > 0);
    assert!(t.build_count() <= 40, "{} rows created", t.build_count());
    assert!(frame.boxes.len() <= 100, "{} caixas", frame.boxes.len());
    assert!(frame.text.iter().any(|c| c.text.as_ref() == "Pasta 000"));
    // End jumps to the last of 100 000 rows: still only the window is built.
    let before = t.build_count();
    press(&mut root, END);
    let frame = Frame::draw(&mut root, W, H);
    let t = tree(root.as_ref())?;
    assert_eq!(t.focus_index(), 99_999);
    assert!(t.mounted_count() <= 40);
    assert!(t.build_count() - before <= 40);
    assert!(frame
        .text
        .iter()
        .any(|c| c.text.as_ref() == "arquivo-099-998.txt"));
    eprintln!(
        "100 000 flattened nodes, {} rows mounted, {} created",
        t.mounted_count(),
        t.build_count()
    );
    Ok(())
}

#[test]
fn apg_keyboard_moves_expands_collapses_and_searches() -> Result<(), String> {
    let activated = Rc::new(RefCell::new(Vec::new()));
    let log = activated.clone();
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeView::new(project())
            .with_selection(TreeSelection::Single)
            .with_on_activate(move |n| log.borrow_mut().push(n)),
    );
    Frame::draw(&mut root, W, H);
    root.handle_event(&DomEvent::new(DomEventKind::Focus), LayoutRect::default());
    assert_eq!(
        labels(tree(root.as_ref())?),
        ["src", "docs", "Cargo.toml", "README.md"]
    );
    // Right on a closed branch expands, again goes to the first child.
    assert_eq!(press(&mut root, RIGHT), EventResponse::Consumed);
    assert_eq!(tree(root.as_ref())?.visible_len(), 7);
    assert_eq!(focused_label(root.as_ref()).as_deref(), Some("src"));
    press(&mut root, RIGHT);
    assert_eq!(focused_label(root.as_ref()).as_deref(), Some("main.rs"));
    // Right on a leaf does nothing; Down/Up move.
    press(&mut root, RIGHT);
    assert_eq!(focused_label(root.as_ref()).as_deref(), Some("main.rs"));
    press(&mut root, DOWN);
    press(&mut root, DOWN);
    assert_eq!(focused_label(root.as_ref()).as_deref(), Some("util"));
    press(&mut root, UP);
    assert_eq!(focused_label(root.as_ref()).as_deref(), Some("lib.rs"));
    // Left on a leaf goes to the parent; on an open branch collapses.
    press(&mut root, LEFT);
    assert_eq!(focused_label(root.as_ref()).as_deref(), Some("src"));
    press(&mut root, LEFT);
    assert_eq!(tree(root.as_ref())?.visible_len(), 4);
    assert!(!tree(root.as_ref())?.is_expanded(0));
    // `*` expands every sibling branch of the focused node.
    assert_eq!(
        root.handle_event(&text("*"), LayoutRect::default()),
        EventResponse::Consumed
    );
    let t = tree(root.as_ref())?;
    assert_eq!(
        labels(t),
        [
            "src",
            "main.rs",
            "lib.rs",
            "util",
            "docs",
            "guia.md",
            "Cargo.toml",
            "README.md"
        ]
    );
    assert!(t.is_expanded(0) && t.is_expanded(1));
    assert!(
        !t.is_expanded(t.visible_node(3).unwrap_or(0)),
        "siblings only"
    );
    // Home / End.
    press(&mut root, END);
    assert_eq!(focused_label(root.as_ref()).as_deref(), Some("README.md"));
    press(&mut root, HOME);
    assert_eq!(focused_label(root.as_ref()).as_deref(), Some("src"));
    // Type-ahead: "g" finds guia.md; "gu" keeps it (prefix from the current
    // item); "gx" matches nothing and keeps the focus.
    root.handle_event(&text("g"), LayoutRect::default());
    assert_eq!(focused_label(root.as_ref()).as_deref(), Some("guia.md"));
    root.handle_event(&text("u"), LayoutRect::default());
    assert_eq!(focused_label(root.as_ref()).as_deref(), Some("guia.md"));
    root.handle_event(&text("x"), LayoutRect::default());
    assert_eq!(focused_label(root.as_ref()).as_deref(), Some("guia.md"));
    press(&mut root, DOWN);
    assert_eq!(focused_label(root.as_ref()).as_deref(), Some("Cargo.toml"));
    // Space selects (single), Enter activates.
    press(&mut root, SPACE);
    let cargo = tree(root.as_ref())?.focused_node().ok_or("foco")?;
    assert_eq!(tree(root.as_ref())?.selected(), vec![cargo]);
    press(&mut root, ENTER);
    assert_eq!(*activated.borrow(), vec![cargo]);
    press(&mut root, DOWN);
    press(&mut root, SPACE);
    let readme = tree(root.as_ref())?.focused_node().ok_or("foco")?;
    assert_eq!(
        tree(root.as_ref())?.selected(),
        vec![readme],
        "single selection"
    );
    Ok(())
}

#[test]
fn multi_selection_toggles_and_enter_without_handler_toggles_branch() -> Result<(), String> {
    let mut root: Box<dyn Widget> =
        Box::new(Md3TreeView::new(project()).with_selection(TreeSelection::Multi));
    Frame::draw(&mut root, W, H);
    press(&mut root, SPACE);
    press(&mut root, DOWN);
    press(&mut root, SPACE);
    assert_eq!(tree(root.as_ref())?.selected().len(), 2);
    press(&mut root, SPACE);
    assert_eq!(tree(root.as_ref())?.selected().len(), 1);
    press(&mut root, ENTER);
    assert!(tree(root.as_ref())?.is_expanded(1), "Enter opens docs");
    Ok(())
}

#[test]
fn tri_state_checkboxes_propagate_down_and_up() -> Result<(), String> {
    let checks = Rc::new(RefCell::new(Vec::new()));
    let log = checks.clone();
    let provider = project();
    let (src, util, a, b, main) = (
        provider.find("src").ok_or("src")?,
        provider.find("util").ok_or("util")?,
        provider.find("a.rs").ok_or("a")?,
        provider.find("b.rs").ok_or("b")?,
        provider.find("main.rs").ok_or("main")?,
    );
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeView::new(provider)
            .with_checkboxes(true)
            .with_expanded(vec![src, util])
            .with_on_check(move |n, s| log.borrow_mut().push((n, s))),
    );
    Frame::draw(&mut root, W, H);
    let t = tree_mut(&mut root)?;
    // Check a.rs: util becomes mixed, src mixed.
    let row = t.row_of(a).ok_or("a visible")?;
    t.focus_row(row);
    press(&mut root, SPACE);
    let t = tree(root.as_ref())?;
    assert_eq!(t.check_state(a), CheckState::Checked);
    assert_eq!(t.check_state(util), CheckState::Indeterminate);
    assert_eq!(t.check_state(src), CheckState::Indeterminate);
    // Check b.rs: util checked, src still mixed.
    let row = t.row_of(b).ok_or("b")?;
    tree_mut(&mut root)?.focus_row(row);
    press(&mut root, SPACE);
    let t = tree(root.as_ref())?;
    assert_eq!(t.check_state(util), CheckState::Checked);
    assert_eq!(t.check_state(src), CheckState::Indeterminate);
    // Check src: every descendant checked.
    tree_mut(&mut root)?.focus_row(0);
    press(&mut root, SPACE);
    let t = tree(root.as_ref())?;
    for n in [src, util, a, b, main] {
        assert_eq!(t.check_state(n), CheckState::Checked, "node {n}");
    }
    // Uncheck main.rs: src mixed again; util stays checked.
    let row = t.row_of(main).ok_or("main")?;
    tree_mut(&mut root)?.focus_row(row);
    press(&mut root, SPACE);
    let t = tree(root.as_ref())?;
    assert_eq!(t.check_state(src), CheckState::Indeterminate);
    assert_eq!(t.check_state(util), CheckState::Checked);
    // Uncheck src: everything clear.
    tree_mut(&mut root)?.focus_row(0);
    press(&mut root, SPACE);
    press(&mut root, SPACE);
    let t = tree(root.as_ref())?;
    assert_eq!(t.check_state(src), CheckState::Unchecked);
    assert_eq!(t.check_state(a), CheckState::Unchecked);
    assert_eq!(checks.borrow().len(), 6);
    // The accessibility tree exposes the mixed state.
    let row = t.row_of(a).ok_or("a")?;
    tree_mut(&mut root)?.focus_row(row);
    press(&mut root, SPACE);
    let frame = Frame::draw(&mut root, W, H);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    let node = q.by_label("src").ok_or("node src")?;
    assert_eq!(node.toggled, Some(AccessibleToggled::Mixed));
    let node = q.by_label("a.rs").ok_or("node a.rs")?;
    assert_eq!(node.toggled, Some(AccessibleToggled::True));
    Ok(())
}

/// Lazy provider: roots 0..3, each with children answered after `delay` by
/// a conductor timer.
struct Lazy {
    main: MainHandle,
    delay: Duration,
    timers: Vec<TaskHandle>,
    requests: Rc<RefCell<Vec<NodeId>>>,
}

impl TreeProvider for Lazy {
    fn root_count(&self) -> usize {
        3
    }
    fn root(&self, index: usize) -> NodeId {
        index as NodeId
    }
    fn children(&self, node: NodeId) -> ChildState {
        if node < 3 {
            ChildState::Unloaded
        } else {
            ChildState::Loaded(Vec::new())
        }
    }
    fn has_children(&self, node: NodeId) -> bool {
        node < 3
    }
    fn request_children(&mut self, node: NodeId, reply: ChildReply) {
        self.requests.borrow_mut().push(node);
        let ids: Vec<NodeId> = (0..4).map(|i| 100 + node * 10 + i).collect();
        if let Ok(timer) = self.main.run_after(self.delay, move |_| reply.send(ids)) {
            self.timers.push(timer);
        }
    }
    fn label(&self, node: NodeId) -> String {
        if node < 3 {
            format!("Remoto {node}")
        } else {
            format!("Item {node}")
        }
    }
}

#[test]
fn lazy_children_load_on_the_virtual_clock_then_rest() -> Result<(), String> {
    let rt = TestRuntime::new();
    let mut host = HeadlessHost::new();
    let requests = Rc::new(RefCell::new(Vec::new()));
    let provider = Lazy {
        main: host.handle(),
        delay: Duration::from_millis(800),
        timers: Vec::new(),
        requests: requests.clone(),
    };
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeView::new(provider)
            .with_checkboxes(true)
            .with_height(H),
    );
    Frame::draw(&mut root, W, H);
    assert!(!root.tick(FRAME), "rests before expanding");
    // Check the root first: loaded children inherit the state.
    press(&mut root, SPACE);
    press(&mut root, RIGHT);
    assert_eq!(*requests.borrow(), vec![0]);
    let t = tree(root.as_ref())?;
    assert!(t.is_loading(0));
    assert!(t.is_expanded(0));
    assert_eq!(t.visible_len(), 3, "no children yet");
    let frame = Frame::draw(&mut root, W, H);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    assert!(q.by_label("Remoto 0").ok_or("Remoto 0")?.busy);
    // Loading animates the indicator: tick keeps running.
    assert!(root.tick(FRAME));
    rt.advance(Duration::from_millis(799));
    let _ = host.drain();
    assert!(root.tick(FRAME));
    assert!(tree(root.as_ref())?.is_loading(0));
    rt.advance(Duration::from_millis(1));
    let _ = host.drain();
    assert!(root.tick(FRAME), "o quadro da chegada");
    let t = tree(root.as_ref())?;
    assert!(!t.is_loading(0));
    assert_eq!(t.visible_len(), 7);
    assert_eq!(t.visible_label(1).as_deref(), Some("Item 100"));
    assert_eq!(t.visible_level(1), Some(2));
    assert_eq!(t.check_state(100), CheckState::Checked, "herda a marca");
    // Collapsing and reopening does not ask again.
    press(&mut root, LEFT);
    press(&mut root, RIGHT);
    assert_eq!(*requests.borrow(), vec![0]);
    assert_eq!(tree(root.as_ref())?.visible_len(), 7);
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("caixa")?;
    assert_idle(root.as_mut(), rect)?;
    Ok(())
}

#[test]
fn a_dropped_reply_collapses_the_node() -> Result<(), String> {
    struct Refuses;
    impl TreeProvider for Refuses {
        fn root_count(&self) -> usize {
            1
        }
        fn root(&self, _: usize) -> NodeId {
            1
        }
        fn children(&self, _: NodeId) -> ChildState {
            ChildState::Unloaded
        }
        fn has_children(&self, _: NodeId) -> bool {
            true
        }
        fn label(&self, _: NodeId) -> String {
            "Sem acesso".into()
        }
    }
    let mut root: Box<dyn Widget> = Box::new(Md3TreeView::new(Refuses));
    Frame::draw(&mut root, W, H);
    press(&mut root, RIGHT);
    let t = tree(root.as_ref())?;
    assert!(!t.is_expanded(1));
    assert!(!t.is_loading(1));
    assert!(settle(root.as_mut()).is_some());
    Ok(())
}

#[test]
fn accessibility_exposes_tree_items_with_levels_and_positions() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeView::new(project())
            .with_label("Projeto")
            .with_selection(TreeSelection::Multi)
            .with_expanded(vec![0]),
    );
    Frame::draw(&mut root, W, H);
    root.handle_event(&DomEvent::new(DomEventKind::Focus), LayoutRect::default());
    press(&mut root, DOWN);
    let frame = Frame::draw(&mut root, W, H);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    q.assert_tree_valid()?;
    let trees = q.by_role(AccessibilityRole::Tree);
    assert_eq!(trees.len(), 1);
    let owner = trees[0];
    assert_eq!(owner.label.as_deref(), Some("Projeto"));
    assert!(owner.multiselectable);
    let items = q.by_role(AccessibilityRole::TreeItem);
    assert_eq!(items.len(), 7);
    assert!(
        q.by_role(AccessibilityRole::ListItem).is_empty(),
        "the virtual list rows do not leak"
    );
    let src = q.by_label("src").ok_or("src")?;
    assert_eq!(
        (src.level, src.expanded, src.pos_in_set, src.set_size),
        (Some(1), Some(true), Some(1), Some(4))
    );
    assert_eq!(src.selected, Some(false));
    let util = q.by_label("util").ok_or("util")?;
    assert_eq!(
        (util.level, util.expanded, util.pos_in_set, util.set_size),
        (Some(2), Some(false), Some(3), Some(3))
    );
    let leaf = q.by_label("main.rs").ok_or("main.rs")?;
    assert_eq!(leaf.expanded, None, "leaf without expanded");
    let active = q
        .active_descendant_of(owner.id)
        .ok_or("descendente ativo")?;
    assert_eq!(active.label.as_deref(), Some("main.rs"));
    // An accessibility action activates the item.
    let id = q.by_label("docs").ok_or("docs")?.id;
    root.handle_event(
        &DomEvent::new(DomEventKind::AccessibilityItem {
            target: id,
            activate: true,
        }),
        LayoutRect::default(),
    );
    let t = tree(root.as_ref())?;
    assert_eq!(focused_label(root.as_ref()).as_deref(), Some("docs"));
    assert!(t.is_expanded(t.focused_node().ok_or("foco")?));
    Ok(())
}

#[test]
fn chevron_spring_animates_and_the_tree_rests() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(Md3TreeView::new(project()).with_guide_lines(true));
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("caixa")?;
    assert!(!root.tick(FRAME));
    press(&mut root, RIGHT);
    assert!(tree(root.as_ref())?.is_animating());
    let frames = settle(root.as_mut()).ok_or("does not settle")?;
    assert!(frames > 3, "o chevron anima ({frames} quadros)");
    assert!(!tree(root.as_ref())?.is_animating());
    assert_idle(root.as_mut(), rect)?;
    // Reduced motion snaps.
    root.set_reduced_motion(true);
    press(&mut root, LEFT);
    assert!(!tree(root.as_ref())?.is_animating());
    assert!(!root.tick(FRAME) || !root.tick(FRAME));
    Ok(())
}

#[test]
fn clicks_hit_chevron_checkbox_and_body() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeView::new(project())
            .with_checkboxes(true)
            .with_selection(TreeSelection::Single),
    );
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("caixa")?;
    let row_h = tree(root.as_ref())?.row_height();
    let y = rect.y + row_h * 0.5;
    // Chevron at 12..36.
    root.handle_event(&DomEvent::click(rect.x + 20.0, y), rect);
    assert!(tree(root.as_ref())?.is_expanded(0));
    // Checkbox at 40..64.
    root.handle_event(&DomEvent::click(rect.x + 50.0, y), rect);
    assert_eq!(tree(root.as_ref())?.check_state(0), CheckState::Checked);
    // Body of the second row selects it.
    root.handle_event(&DomEvent::click(rect.x + 200.0, y + row_h), rect);
    let t = tree(root.as_ref())?;
    assert_eq!(t.selected(), vec![t.visible_node(1).ok_or("row 1")?]);
    Ok(())
}

#[test]
fn expanded_signal_is_two_way() -> Result<(), String> {
    use iron_engine_ui::core::graph::Signal;
    let expanded = Signal::new(Vec::<NodeId>::new());
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeView::new(project())
            .with_expanded(expanded)
            .with_on_expand(move |n, open| log.borrow_mut().push((n, open))),
    );
    Frame::draw(&mut root, W, H);
    press(&mut root, RIGHT);
    assert_eq!(expanded.get(), vec![0]);
    assert_eq!(*seen.borrow(), vec![(0, true)]);
    expanded.set(vec![0, 1]);
    root.tick(FRAME);
    assert_eq!(tree(root.as_ref())?.visible_len(), 8);
    Ok(())
}

#[test]
fn matrix_density_and_text_scale() -> Result<(), String> {
    for case in matrix() {
        let what = format!("{case:?}");
        let mut theme = ThemeManager::default();
        theme.set_ui_metrics(case.metrics);
        let mut root: Box<dyn Widget> = Box::new(
            Md3TreeView::new(project())
                .with_checkboxes(true)
                .with_expanded(vec![0]),
        );
        let frame = Frame::draw_with(&mut root, W, H, &theme);
        let t = tree(root.as_ref())?;
        let min = 48.0 + case.density.vertical_adjustment();
        assert!(t.row_height() >= min - 0.01, "{what}: {}", t.row_height());
        let label = case
            .metrics
            .type_style(iron_engine_ui::core::metrics::TypeRole::BodyLarge)
            .line_height;
        assert!(t.row_height() >= label, "{what}: the label fits");
        let q = A11yQuery::of_frame(root.as_ref(), &frame);
        q.assert_tree_valid().map_err(|e| format!("{what}: {e}"))?;
        assert_eq!(q.by_role(AccessibilityRole::TreeItem).len(), 7, "{what}");
        let rect = frame.boxes.get(&root.id()).copied().ok_or("caixa")?;
        assert_idle(root.as_mut(), rect).map_err(|e| format!("{what}: {e}"))?;
    }
    Ok(())
}

#[test]
fn lazy_load_with_reduced_motion_sleeps_until_the_reply_wakes() -> Result<(), String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let rt = TestRuntime::new();
    let mut host = HeadlessHost::new();
    let provider = Lazy {
        main: host.handle(),
        delay: Duration::from_millis(500),
        timers: Vec::new(),
        requests: Rc::new(RefCell::new(Vec::new())),
    };
    let mut root: Box<dyn Widget> = Box::new(Md3TreeView::new(provider).with_height(H));
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    root.set_wakeup_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    Frame::draw(&mut root, W, H);
    // After the draw (which applies the theme's motion preference).
    root.set_reduced_motion(true);
    press(&mut root, RIGHT);
    assert!(tree(root.as_ref())?.is_loading(0));
    // Static spinner: no frames while waiting (the first frame may settle).
    let _ = root.tick(FRAME);
    let mut frames = 0;
    for _ in 0..30 {
        rt.advance(Duration::from_millis(16));
        let _ = host.drain();
        if root.tick(FRAME) {
            frames += 1;
        }
    }
    assert_eq!(frames, 0, "nenhum quadro esperando a resposta");
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "no wake before the answer");
    assert!(tree(root.as_ref())?.is_loading(0));
    rt.advance(Duration::from_millis(100));
    let _ = host.drain();
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "um despertar na chegada");
    assert!(root.tick(FRAME), "o quadro da chegada");
    let t = tree(root.as_ref())?;
    assert!(!t.is_loading(0));
    assert_eq!(t.visible_len(), 7);
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("caixa")?;
    assert_idle(root.as_mut(), rect)?;
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    Ok(())
}

// ----------------------------------------------------------------

/// Calls to `children` after which a provider is taken as looping. A loop
/// fails by panic (caught by `within_deadline`) instead of hanging the suite.
const LOOP_GUARD: usize = 50_000;

/// Provider whose nodes change after the tree is built: the test keeps a
/// clone of the `Rc` and edits the state between refreshes.
#[derive(Default)]
struct Editable {
    roots: Vec<NodeId>,
    kids: HashMap<NodeId, Vec<NodeId>>,
    calls: Cell<usize>,
}

#[derive(Clone)]
struct Shared(Rc<RefCell<Editable>>);

impl TreeProvider for Shared {
    fn root_count(&self) -> usize {
        self.0.borrow().roots.len()
    }
    fn root(&self, index: usize) -> NodeId {
        self.0
            .borrow()
            .roots
            .get(index)
            .copied()
            .unwrap_or(NodeId::MAX)
    }
    fn children(&self, node: NodeId) -> ChildState {
        let state = self.0.borrow();
        let calls = state.calls.get() + 1;
        state.calls.set(calls);
        assert!(
            calls < LOOP_GUARD,
            "provider loop: children called {calls} times"
        );
        ChildState::Loaded(state.kids.get(&node).cloned().unwrap_or_default())
    }
    fn has_children(&self, node: NodeId) -> bool {
        self.0
            .borrow()
            .kids
            .get(&node)
            .is_some_and(|k| !k.is_empty())
    }
    fn label(&self, node: NodeId) -> String {
        format!("node {node}")
    }
}

fn editable(roots: Vec<NodeId>, kids: Vec<(NodeId, Vec<NodeId>)>) -> Rc<RefCell<Editable>> {
    Rc::new(RefCell::new(Editable {
        roots,
        kids: kids.into_iter().collect(),
        calls: Cell::new(0),
    }))
}

/// Runs `body` on its own thread with a deadline: a hang or a panic becomes
/// a failure of this test only. Build everything inside `body` (the tree is
/// not `Send`).
#[cfg(not(target_arch = "wasm32"))]
fn within_deadline(
    body: impl FnOnce() -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body));
        let _ = tx.send(outcome);
    });
    match rx.recv_timeout(Duration::from_secs(20)) {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err("the test panicked (the message is above)".into()),
        Err(_) => Err("did not finish within 20 s".into()),
    }
}

/// wasm has no threads: the loop guard in the provider still ends a loop.
#[cfg(target_arch = "wasm32")]
fn within_deadline(body: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    body()
}

#[test]
fn a_node_that_is_its_own_child_is_listed_but_not_expanded_again() -> Result<(), String> {
    within_deadline(|| {
        let state = editable(vec![1], vec![(1, vec![1, 2])]);
        let root: Box<dyn Widget> =
            Box::new(Md3TreeView::new(Shared(state)).with_expanded(vec![1]));
        let t = tree(root.as_ref())?;
        // 1 (level 1), 1 again (level 2, on the path: not expanded), 2 (level 2).
        assert_eq!(t.visible_len(), 3);
        assert_eq!(t.visible_level(1), Some(2));
        assert_eq!(t.visible_level(2), Some(2));
        Ok(())
    })
}

#[test]
fn a_longer_cycle_is_cut_where_the_path_repeats() -> Result<(), String> {
    within_deadline(|| {
        let state = editable(vec![1], vec![(1, vec![2]), (2, vec![1])]);
        let root: Box<dyn Widget> =
            Box::new(Md3TreeView::new(Shared(state)).with_expanded(vec![1, 2]));
        let t = tree(root.as_ref())?;
        // 1 (level 1), 2 (level 2), 1 (level 3, repeated: not expanded).
        assert_eq!(t.visible_len(), 3);
        assert_eq!(t.visible_level(2), Some(3));
        Ok(())
    })
}

#[test]
fn a_chain_of_distinct_nodes_stops_at_the_documented_depth() -> Result<(), String> {
    within_deadline(|| {
        // 300 distinct nodes, all expanded: the depth cap (256 levels, see
        // `MAX_TREE_DEPTH` in tree_view/types.rs) ends the rows.
        let kids = (1..300).map(|i| (i, vec![i + 1])).collect();
        let state = editable(vec![1], kids);
        let expanded: Vec<NodeId> = (1..300).collect();
        let root: Box<dyn Widget> =
            Box::new(Md3TreeView::new(Shared(state)).with_expanded(expanded));
        let t = tree(root.as_ref())?;
        assert_eq!(t.visible_len(), 256);
        assert_eq!(t.visible_level(255), Some(256));
        Ok(())
    })
}

#[test]
fn checking_a_node_of_a_cycle_terminates() -> Result<(), String> {
    within_deadline(|| {
        let state = editable(vec![1], vec![(1, vec![1, 2])]);
        let mut root: Box<dyn Widget> = Box::new(
            Md3TreeView::new(Shared(state))
                .with_checkboxes(true)
                .with_expanded(vec![1]),
        );
        Frame::draw(&mut root, W, H);
        tree_mut(&mut root)?.focus_row(0);
        press(&mut root, SPACE);
        assert_eq!(tree(root.as_ref())?.check_state(1), CheckState::Checked);
        Ok(())
    })
}

#[test]
fn a_removed_selected_node_is_pruned_and_reported_once() -> Result<(), String> {
    within_deadline(|| {
        let state = editable(vec![10, 20], vec![(10, vec![11, 12])]);
        let log: Rc<RefCell<Vec<(NodeId, bool)>>> = Rc::new(RefCell::new(Vec::new()));
        let sink = log.clone();
        let mut root: Box<dyn Widget> = Box::new(
            Md3TreeView::new(Shared(state.clone()))
                .with_selection(TreeSelection::Single)
                .with_expanded(vec![10])
                .with_on_select(move |n, on| sink.borrow_mut().push((n, on))),
        );
        Frame::draw(&mut root, W, H);
        let row = tree(root.as_ref())?.row_of(11).ok_or("11 not visible")?;
        tree_mut(&mut root)?.focus_row(row);
        press(&mut root, SPACE);
        assert_eq!(tree(root.as_ref())?.selected(), vec![11]);

        // The provider drops node 11 and the owner refreshes the tree.
        state.borrow_mut().kids.insert(10, vec![12]);
        tree_mut(&mut root)?.refresh();
        assert!(
            tree(root.as_ref())?.selected().is_empty(),
            "selection left over"
        );
        assert_eq!(*log.borrow(), vec![(11, true), (11, false)]);

        // A refresh with nothing new does not report again.
        tree_mut(&mut root)?.refresh();
        assert_eq!(log.borrow().len(), 2);

        // Removing an expanded root prunes its expansion.
        state.borrow_mut().roots = vec![20];
        tree_mut(&mut root)?.refresh();
        assert!(
            tree(root.as_ref())?.expanded().is_empty(),
            "expansion left over"
        );
        Ok(())
    })
}

#[test]
fn a_removed_checked_node_loses_its_mark() -> Result<(), String> {
    within_deadline(|| {
        let state = editable(vec![10], vec![(10, vec![11, 12])]);
        let mut root: Box<dyn Widget> = Box::new(
            Md3TreeView::new(Shared(state.clone()))
                .with_checkboxes(true)
                .with_expanded(vec![10]),
        );
        Frame::draw(&mut root, W, H);
        let row = tree(root.as_ref())?.row_of(11).ok_or("11 not visible")?;
        tree_mut(&mut root)?.focus_row(row);
        press(&mut root, SPACE);
        assert_eq!(tree(root.as_ref())?.check_state(11), CheckState::Checked);

        state.borrow_mut().kids.insert(10, vec![12]);
        tree_mut(&mut root)?.refresh();
        state.borrow_mut().kids.insert(10, vec![11, 12]);
        tree_mut(&mut root)?.refresh();
        assert_eq!(
            tree(root.as_ref())?.check_state(11),
            CheckState::Unchecked,
            "mark survived the node"
        );
        Ok(())
    })
}

/// A node is seen while it is listed and after it leaves the list.
/// A selected node whose folder was closed is still pruned when the
/// provider drops it.
#[test]
fn a_selected_node_under_a_closed_folder_is_pruned_when_it_goes() -> Result<(), String> {
    within_deadline(|| {
        let state = editable(vec![10], vec![(10, vec![11, 12])]);
        let mut root: Box<dyn Widget> = Box::new(
            Md3TreeView::new(Shared(state.clone()))
                .with_selection(TreeSelection::Single)
                .with_expanded(vec![10]),
        );
        Frame::draw(&mut root, W, H);
        let row = tree(root.as_ref())?.row_of(11).ok_or("11 not visible")?;
        tree_mut(&mut root)?.focus_row(row);
        press(&mut root, SPACE);
        assert_eq!(tree(root.as_ref())?.selected(), vec![11]);
        assert!(tree_mut(&mut root)?.expand(0, false));
        Frame::draw(&mut root, W, H);
        assert_eq!(tree(root.as_ref())?.visible_len(), 1);

        state.borrow_mut().kids.insert(10, vec![12]);
        tree_mut(&mut root)?.refresh();
        assert!(
            tree(root.as_ref())?.selected().is_empty(),
            "selection left over"
        );
        Ok(())
    })
}

/// A node never listed (expanded ahead of being loaded) keeps its
/// expansion across a refresh: only a node seen and then gone is pruned.
#[test]
fn a_node_expanded_before_it_is_listed_keeps_its_expansion() -> Result<(), String> {
    within_deadline(|| {
        let state = editable(vec![10], vec![(10, vec![11])]);
        let mut root: Box<dyn Widget> =
            Box::new(Md3TreeView::new(Shared(state.clone())).with_expanded(vec![10, 99]));
        Frame::draw(&mut root, W, H);
        tree_mut(&mut root)?.refresh();
        let mut expanded = tree(root.as_ref())?.expanded();
        expanded.sort_unstable();
        assert_eq!(expanded, vec![10, 99]);
        Ok(())
    })
}
#[test]
fn a_chain_of_synchronous_replies_longer_than_the_round_cap_completes() -> Result<(), String> {
    within_deadline(|| {
        /// Each node 1..=70 has one child, answered at once by the request.
        struct Chain;
        impl TreeProvider for Chain {
            fn root_count(&self) -> usize {
                1
            }
            fn root(&self, _: usize) -> NodeId {
                1
            }
            fn children(&self, node: NodeId) -> ChildState {
                if node <= 70 {
                    ChildState::Unloaded
                } else {
                    ChildState::Loaded(Vec::new())
                }
            }
            fn has_children(&self, node: NodeId) -> bool {
                node <= 70
            }
            fn request_children(&mut self, node: NodeId, reply: ChildReply) {
                reply.send(vec![node + 1]);
            }
            fn label(&self, node: NodeId) -> String {
                format!("cadeia {node}")
            }
        }
        let mut root: Box<dyn Widget> =
            Box::new(Md3TreeView::new(Chain).with_expanded((1..=70).collect::<Vec<NodeId>>()));
        Frame::draw(&mut root, W, H);
        // The host ticks while the tree is busy; each answer wakes it.
        let mut ticks = 0;
        while tree(root.as_ref())?.loading_row_count() > 0 && ticks < 100 {
            root.tick(FRAME);
            ticks += 1;
        }
        let t = tree(root.as_ref())?;
        assert_eq!(t.loading_row_count(), 0, "rows stuck in loading");
        assert_eq!(t.visible_len(), 71);
        Ok(())
    })
}

/// Guard: Ctrl+A does nothing when the tree allows one selection only.
#[test]
fn ctrl_a_is_ignored_with_single_selection() -> Result<(), String> {
    let mut root: Box<dyn Widget> =
        Box::new(Md3TreeView::new(project()).with_selection(TreeSelection::Single));
    Frame::draw(&mut root, W, H);
    root.handle_event(&KeyDsl::press("Ctrl+A")?, LayoutRect::default());
    assert!(tree(root.as_ref())?.selected().is_empty());
    Ok(())
}

/// Ctrl+A selects every visible node of a multi selection tree.
#[test]
fn ctrl_a_selects_every_visible_node_in_multi_selection() -> Result<(), String> {
    let mut root: Box<dyn Widget> =
        Box::new(Md3TreeView::new(project()).with_selection(TreeSelection::Multi));
    Frame::draw(&mut root, W, H);
    let visible = tree(root.as_ref())?.visible_len();
    root.handle_event(&KeyDsl::press("Ctrl+A")?, LayoutRect::default());
    assert_eq!(tree(root.as_ref())?.selected().len(), visible);
    Ok(())
}

/// A random tree; nodes divisible by 5 answer their children only
/// when asked (synchronously), the rest list them at once.
#[derive(Clone)]
struct RandomTree {
    roots: Vec<NodeId>,
    kids: Rc<HashMap<NodeId, Vec<NodeId>>>,
}

impl RandomTree {
    fn new(seed: u64, nodes: NodeId) -> Self {
        let mut s = seed;
        let mut next = || {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            s >> 33
        };
        let mut kids: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
        let mut roots = Vec::new();
        for id in 1..=nodes {
            // Parent: an earlier node (or a root), so the tree has no cycle.
            let parent = next() % id;
            if parent == 0 || next() % 8 == 0 {
                roots.push(id);
            } else {
                kids.entry(parent).or_default().push(id);
            }
        }
        Self {
            roots,
            kids: Rc::new(kids),
        }
    }
}

impl TreeProvider for RandomTree {
    fn root_count(&self) -> usize {
        self.roots.len()
    }
    fn root(&self, index: usize) -> NodeId {
        self.roots.get(index).copied().unwrap_or(NodeId::MAX)
    }
    fn children(&self, node: NodeId) -> ChildState {
        if node.is_multiple_of(5) {
            ChildState::Unloaded
        } else {
            ChildState::Loaded(self.kids.get(&node).cloned().unwrap_or_default())
        }
    }
    fn has_children(&self, node: NodeId) -> bool {
        self.kids.get(&node).is_some_and(|k| !k.is_empty())
    }
    fn request_children(&mut self, node: NodeId, reply: ChildReply) {
        reply.send(self.kids.get(&node).cloned().unwrap_or_default());
    }
    fn label(&self, node: NodeId) -> String {
        format!("node {node}")
    }
}

/// Every row of `t`: node and level.
fn rows_of(t: &Md3TreeView) -> Vec<(Option<NodeId>, Option<usize>)> {
    (0..t.visible_len())
        .map(|i| (t.visible_node(i), t.visible_level(i)))
        .collect()
}

/// Opening and closing lists again only the rows under the node.
/// After each of 300 random opens and closes (lazy children included), the
/// rows, the row of the focused node and the positions announced match a
/// tree built from scratch with the same open nodes.
#[test]
fn opening_and_closing_matches_a_tree_built_from_scratch() -> Result<(), String> {
    let provider = RandomTree::new(11, 3000);
    let mut root: Box<dyn Widget> = Box::new(Md3TreeView::new(provider.clone()).with_height(H));
    Frame::draw(&mut root, W, H);
    let mut s = 5u64;
    for round in 0..300 {
        s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let t = tree_mut(&mut root)?;
        let len = t.visible_len();
        let index = (s >> 33) as usize % len.max(1);
        let node = t.visible_node(index).ok_or("no node")?;
        let open = !t.is_expanded(node);
        t.focus_row(((s >> 20) as usize) % len.max(1));
        let focused = t.focused_node();
        t.expand(index, open);
        if round % 7 == 0 {
            Frame::draw(&mut root, W, H);
        }
        let t = tree(root.as_ref())?;
        let fresh = Md3TreeView::new(provider.clone()).with_expanded(t.expanded());
        assert_eq!(rows_of(t), rows_of(&fresh), "round {round}: rows");
        assert_eq!(t.loading_row_count(), 0, "rodada {round}");
        if let Some(f) = focused.filter(|f| t.row_of(*f).is_some()) {
            assert_eq!(t.focused_node(), Some(f), "rodada {round}: foco");
        }
        if round % 25 == 0 {
            // Each announced item's place among its siblings, from the provider.
            let mut place: HashMap<String, (usize, usize)> = HashMap::new();
            let lists = std::iter::once(&provider.roots).chain(provider.kids.values());
            for list in lists {
                for (i, id) in list.iter().enumerate() {
                    place.insert(format!("node {id}"), (i + 1, list.len()));
                }
            }
            let frame = Frame::draw(&mut root, W, H);
            let q = A11yQuery::of_frame(root.as_ref(), &frame);
            let items = q.by_role(AccessibilityRole::TreeItem);
            assert!(!items.is_empty(), "rodada {round}");
            for item in items {
                let label = item.label.clone().unwrap_or_default();
                let want = place.get(&label).copied();
                assert_eq!(
                    item.pos_in_set.zip(item.set_size),
                    want,
                    "rodada {round}: {label}"
                );
            }
        }
    }
    Ok(())
}
