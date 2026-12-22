//! Tools that show how the app is built inside, for whoever debugs it:
//!
//! - `inspect_reactive`: the reactive graph (signals, computeds, effects) and
//!   the owners that free it;
//! - `inspect_conductors`: conductors and their mailboxes, the background
//!   executors and how running jobs answer a cancel;
//! - `observe_causality`: which write made which computed or effect run, and
//!   the work that changed nothing;
//! - `inspect_cleanup`: what the guardian holds, and whether closing a screen
//!   gave back everything opening it took.
//!
//! All four read state the engine already keeps (the recording of
//! `observe_causality` exists only between its start and stop), so they
//! answer at once, without asking the app for a frame.

use crate::json::Json;
use iron_engine_core::core::accessibility::AccessibilityTree;
use iron_engine_core::core::graph::{
    self, CausalEvent, CausalityReport, GraphInspection, NodeInfo, NodeKind,
};
use iron_engine_core::core::operation::{operations, OperationRecord};
use iron_engine_core::inspector::Snapshot;
use std::collections::{BTreeMap, HashMap};
use std::panic::Location;

/// The widgets on screen by the app line that created them (`file:line`, as
/// [`place`] writes it). An effect made by a widget's constructor carries
/// the same line: that is how one is tied to the other.
#[derive(Default)]
struct Widgets(HashMap<String, Vec<Json>>);

impl Widgets {
    fn of(tree: Option<&AccessibilityTree>) -> Self {
        let Some(tree) = tree else {
            return Self::default();
        };
        let mut by_place: HashMap<String, Vec<Json>> = HashMap::new();
        for node in Snapshot::capture(tree).nodes {
            let Some(at) = node.origin.filter(|_| node.origin_in_app) else {
                continue;
            };
            let mut pairs = vec![
                ("id", Json::String(node.id.to_string())),
                ("role", Json::String(node.role)),
            ];
            if let Some(label) = node.label {
                pairs.push(("label", Json::String(label)));
            }
            by_place.entry(at).or_default().push(Json::object(pairs));
        }
        Self(by_place)
    }

    /// The widgets an effect at `at` belongs to (none for other kinds).
    fn of_node(&self, node: &NodeInfo) -> Option<Json> {
        if node.kind != NodeKind::Effect {
            return None;
        }
        self.0
            .get(&place(node.created))
            .map(|list| Json::Array(list.clone()))
    }

    /// `json` (an object) with `"widgets"` added when the node has some.
    fn add(&self, mut json: Json, node: &NodeInfo) -> Json {
        if let (Json::Object(map), Some(widgets)) = (&mut json, self.of_node(node)) {
            map.insert("widgets".to_owned(), widgets);
        }
        json
    }
}

/// Whether `tool` is one of this module's.
pub(crate) fn is_structure_tool(tool: &str) -> bool {
    matches!(
        tool,
        "inspect_reactive" | "inspect_conductors" | "observe_causality" | "inspect_cleanup"
    )
}

/// Whether the call reads the tree on screen (to name the widgets behind
/// effects). It is still answered at once: the host gives its current tree.
pub(crate) fn reads_tree(tool: &str, args: &Json) -> bool {
    tool == "inspect_reactive"
        && matches!(
            args.get("view").and_then(Json::as_str),
            Some("trace" | "nodes")
        )
}

/// Runs one of this module's tools. `tree` is the last frame's, when there
/// is one: it ties a widget's effects to the widget.
pub(crate) fn call(
    tool: &str,
    args: &Json,
    tree: Option<&AccessibilityTree>,
) -> Result<String, String> {
    match tool {
        "inspect_reactive" => inspect_reactive(args, tree),
        "inspect_conductors" => inspect_conductors(args),
        "observe_causality" => observe_causality(args),
        "inspect_cleanup" => inspect_cleanup(args),
        _ => Err(format!("unknown tool {tool}")),
    }
}

fn num(value: impl TryInto<u32>) -> Json {
    Json::Number(value.try_into().map_or(f64::from(u32::MAX), f64::from))
}

fn big(value: u64) -> Json {
    Json::Number(value as f64)
}

fn millis(duration: std::time::Duration) -> Json {
    Json::Number((duration.as_secs_f64() * 1e5).round() / 100.0)
}

/// A node or owner id as text: a JSON number cannot hold every `u64`.
fn id_text(id: u64) -> Json {
    Json::String(id.to_string())
}

fn limit(args: &Json, default: usize) -> usize {
    args.get("limit")
        .and_then(Json::as_u64)
        .map_or(default, |n| (n as usize).clamp(1, 1000))
}

/// An id argument, given as text or as a number.
fn id_arg(args: &Json, key: &str) -> Result<Option<u64>, String> {
    match args.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::String(text)) => text
            .trim()
            .parse()
            .map(Some)
            .map_err(|_| format!("{key} is an id as given by this tool")),
        Some(other) => other
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("{key} is an id as given by this tool")),
    }
}

/// `file:line` with the last folders of the path: enough to find the place,
/// the same on every machine.
fn place(at: &Location<'_>) -> String {
    iron_engine_core::inspector::place(at)
}

fn label(kind: NodeKind, name: Option<&str>, at: &Location<'_>) -> String {
    match name {
        Some(name) => format!("{} \"{name}\" at {}", kind.as_str(), place(at)),
        None => format!("{} at {}", kind.as_str(), place(at)),
    }
}

fn node_label(node: &NodeInfo) -> String {
    label(node.kind, node.name.as_deref(), node.created)
}

fn kind_arg(args: &Json) -> Result<Option<NodeKind>, String> {
    match args.get("kind").and_then(Json::as_str) {
        None => Ok(None),
        Some("signal") => Ok(Some(NodeKind::Signal)),
        Some("computed") => Ok(Some(NodeKind::Computed)),
        Some("effect") => Ok(Some(NodeKind::Effect)),
        Some(other) => Err(format!("kind is signal, computed or effect, not {other:?}")),
    }
}

fn node_json(node: &NodeInfo) -> Json {
    let ids = |list: &[u64]| Json::Array(list.iter().copied().map(id_text).collect());
    let mut pairs = vec![
        ("id", id_text(node.id)),
        ("kind", Json::str(node.kind.as_str())),
        ("state", Json::str(node.state)),
        ("at", Json::String(place(node.created))),
        ("sources", ids(&node.sources)),
        ("observers", ids(&node.observers)),
        ("listeners", num(node.listeners)),
        ("owner", node.owner.map_or(Json::Null, id_text)),
        ("bytes", num(node.bytes)),
    ];
    if let Some(name) = &node.name {
        pairs.push(("name", Json::str(name.as_str())));
    }
    Json::object(pairs)
}

fn inspect_reactive(args: &Json, tree: Option<&AccessibilityTree>) -> Result<String, String> {
    let graph = graph::inspect();
    let widgets = Widgets::of(tree);
    let view = args.get("view").and_then(Json::as_str).unwrap_or("summary");
    let out = match view {
        "summary" => reactive_summary(&graph, args),
        "nodes" => reactive_nodes(&graph, args, &widgets)?,
        "trace" => reactive_trace(&graph, args, &widgets, tree)?,
        "owners" => reactive_owners(&graph, args)?,
        other => {
            return Err(format!(
                "view is summary, nodes, trace or owners, not {other:?}"
            ))
        }
    };
    Ok(out.to_text())
}

fn graph_totals(graph: &GraphInspection) -> Json {
    let count = |kind| graph.nodes.iter().filter(|n| n.kind == kind).count();
    let stats = graph::stats();
    Json::object([
        ("signals", num(count(NodeKind::Signal))),
        ("computeds", num(count(NodeKind::Computed))),
        ("effects", num(count(NodeKind::Effect))),
        ("owners", num(graph.owners.len())),
        (
            "nodes_without_owner",
            num(graph.nodes.iter().filter(|n| n.owner.is_none()).count()),
        ),
        (
            "bytes",
            num(graph.nodes.iter().map(|n| n.bytes).sum::<usize>()),
        ),
        (
            "bytes_without_owner",
            num(graph
                .nodes
                .iter()
                .filter(|n| n.owner.is_none())
                .map(|n| n.bytes)
                .sum::<usize>()),
        ),
        (
            "listeners",
            num(graph.nodes.iter().map(|n| n.listeners).sum::<usize>()),
        ),
        ("pending_effects", num(graph.pending_effects)),
        (
            "since_start",
            Json::object([
                ("writes", big(stats.writes)),
                ("computed_runs", big(stats.computed_runs)),
                ("effect_runs", big(stats.effect_runs)),
                ("cycles_cut", big(stats.cycles)),
                ("dead_accesses", big(stats.dead_accesses)),
                ("dispose_failures", big(stats.dispose_failures)),
                ("orphan_cleanups", big(stats.orphan_cleanups)),
            ]),
        ),
    ])
}

/// Live nodes grouped by kind and by where they were created.
fn nodes_by_place(graph: &GraphInspection) -> BTreeMap<(String, &'static str), (usize, usize)> {
    let mut places: BTreeMap<(String, &'static str), (usize, usize)> = BTreeMap::new();
    for node in &graph.nodes {
        let entry = places
            .entry((place(node.created), node.kind.as_str()))
            .or_default();
        entry.0 += 1;
        entry.1 += usize::from(node.owner.is_none());
    }
    places
}

fn reactive_summary(graph: &GraphInspection, args: &Json) -> Json {
    let mut places: Vec<_> = nodes_by_place(graph).into_iter().collect();
    places.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then_with(|| a.0.cmp(&b.0)));
    let shown = limit(args, 30);
    let total = places.len();
    let by_place = places
        .into_iter()
        .take(shown)
        .map(|((at, kind), (count, unowned))| {
            Json::object([
                ("at", Json::String(at)),
                ("kind", Json::str(kind)),
                ("count", num(count)),
                ("without_owner", num(unowned)),
            ])
        })
        .collect();
    Json::object([
        ("totals", graph_totals(graph)),
        ("places", num(total)),
        ("by_place", Json::Array(by_place)),
    ])
}

fn reactive_nodes(graph: &GraphInspection, args: &Json, widgets: &Widgets) -> Result<Json, String> {
    let kind = kind_arg(args)?;
    let at = args.get("at").and_then(Json::as_str);
    let name = args.get("name").and_then(Json::as_str);
    let owner = id_arg(args, "owner")?;
    let unowned = args.get("without_owner").and_then(Json::as_bool) == Some(true);
    let matching: Vec<&NodeInfo> = graph
        .nodes
        .iter()
        .filter(|n| kind.is_none_or(|k| n.kind == k))
        .filter(|n| at.is_none_or(|at| place(n.created).contains(at)))
        .filter(|n| name.is_none_or(|name| n.name.as_deref().is_some_and(|n| n.contains(name))))
        .filter(|n| owner.is_none_or(|o| n.owner == Some(o)))
        .filter(|n| !unowned || n.owner.is_none())
        .collect();
    let shown = limit(args, 50);
    Ok(Json::object([
        ("matching", num(matching.len())),
        (
            "nodes",
            Json::Array(
                matching
                    .iter()
                    .take(shown)
                    .map(|n| widgets.add(node_json(n), n))
                    .collect(),
            ),
        ),
    ]))
}

/// The effects the widget `id` made (through its constructor, so at the
/// line that created the widget).
fn effects_of_widget<'g>(
    graph: &'g GraphInspection,
    tree: Option<&AccessibilityTree>,
    id: u64,
) -> Result<(String, Vec<&'g NodeInfo>), String> {
    let tree = tree.ok_or("no frame yet: a widget is found in the frame's tree")?;
    let snapshot = Snapshot::capture(tree);
    let widget = snapshot
        .find(id)
        .ok_or_else(|| format!("no widget on screen has id {id} (see inspect_tree)"))?;
    let at = widget
        .origin
        .clone()
        .filter(|_| widget.origin_in_app)
        .ok_or_else(|| match &widget.built_in {
            Some(holder) => format!(
                "widget {id} is a part built inside a component (in {holder}): trace the component"
            ),
            None => {
                format!("widget {id} has no known origin (the app needs the inspector feature)")
            }
        })?;
    let effects = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Effect && place(n.created) == at)
        .collect();
    Ok((at, effects))
}

/// The node `id`/`name`/`widget` picks, where its value comes from and who
/// reads it.
fn reactive_trace(
    graph: &GraphInspection,
    args: &Json,
    widgets: &Widgets,
    tree: Option<&AccessibilityTree>,
) -> Result<Json, String> {
    let by_id: HashMap<u64, &NodeInfo> = graph.nodes.iter().map(|n| (n.id, n)).collect();
    if let Some(id) = id_arg(args, "widget")? {
        let (at, effects) = effects_of_widget(graph, tree, id)?;
        return match effects.as_slice() {
            [] => Err(format!(
                "widget {id} (at {at}) reads no reactive value: its properties are fixed"
            )),
            [one] => {
                let mut picked = args.clone();
                if let Json::Object(map) = &mut picked {
                    map.remove("widget");
                    map.insert("id".to_owned(), id_text(one.id));
                }
                reactive_trace(graph, &picked, widgets, tree)
            }
            several => Ok(Json::object([
                ("widget_at", Json::String(at)),
                (
                    "note",
                    Json::str(
                        "several effects were made at this line (one per reactive property, or several widgets built by the same line): trace each by id",
                    ),
                ),
                (
                    "effects",
                    Json::Array(several.iter().map(|n| widgets.add(node_json(n), n)).collect()),
                ),
            ])),
        };
    }
    let node = match (id_arg(args, "id")?, args.get("name").and_then(Json::as_str)) {
        (Some(id), _) => *by_id
            .get(&id)
            .ok_or_else(|| format!("no live node has id {id} (it may have been disposed)"))?,
        (None, Some(name)) => {
            let mut named = graph
                .nodes
                .iter()
                .filter(|n| n.name.as_deref() == Some(name));
            let first = named
                .next()
                .ok_or_else(|| format!("no live signal is named {name:?}"))?;
            if named.next().is_some() {
                return Err(format!("several signals are named {name:?}: give the id"));
            }
            first
        }
        (None, None) => {
            return Err("give id, name or widget (see view \"nodes\" or inspect_tree)".to_owned())
        }
    };
    let depth = args
        .get("depth")
        .and_then(Json::as_u64)
        .map_or(4, |d| d.clamp(1, 16)) as usize;
    let budget = limit(args, 200);
    let walk = |upstream: bool| {
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::from([node.id]);
        let mut level = vec![node.id];
        let mut cut = false;
        for step in 1..=depth {
            let mut next = Vec::new();
            for id in &level {
                let Some(from) = by_id.get(id) else { continue };
                let links = if upstream {
                    &from.sources
                } else {
                    &from.observers
                };
                for linked in links {
                    if !seen.insert(*linked) {
                        continue;
                    }
                    if out.len() >= budget {
                        cut = true;
                        continue;
                    }
                    let Some(info) = by_id.get(linked) else {
                        continue;
                    };
                    out.push(widgets.add(
                        Json::object([
                            ("id", id_text(info.id)),
                            ("what", Json::String(node_label(info))),
                            ("steps", num(step)),
                            ("through", id_text(*id)),
                            ("state", Json::str(info.state)),
                        ]),
                        info,
                    ));
                    next.push(*linked);
                }
            }
            if next.is_empty() {
                break;
            }
            if step == depth {
                cut = cut
                    || next.iter().any(|id| {
                        by_id.get(id).is_some_and(|n| {
                            !(if upstream { &n.sources } else { &n.observers }).is_empty()
                        })
                    });
            }
            level = next;
        }
        (out, cut)
    };
    let (origins, origins_cut) = walk(true);
    let (consumers, consumers_cut) = walk(false);
    let sizes = OwnerSizes::of(graph);
    let owner = node.owner.and_then(|id| {
        let mut path = Vec::new();
        let mut current = Some(id);
        while let Some(id) = current {
            let info = graph.owners.iter().find(|o| o.id == id)?;
            path.push(owner_json(info, &sizes));
            current = info.parent;
            if path.len() >= 32 {
                break;
            }
        }
        Some(Json::Array(path))
    });
    Ok(Json::object([
        ("node", widgets.add(node_json(node), node)),
        ("what", Json::String(node_label(node))),
        ("origins", Json::Array(origins)),
        ("consumers", Json::Array(consumers)),
        ("cut", Json::Bool(origins_cut || consumers_cut)),
        ("owner_path", owner.unwrap_or(Json::Null)),
    ]))
}

/// What the owners of a graph hold: their names, and the nodes and bytes of
/// each one alone and with every owner below it (a screen's owner holds
/// its widgets' owners).
struct OwnerSizes {
    firsts: HashMap<u64, String>,
    own: HashMap<u64, usize>,
    /// Nodes and bytes of the owner and every owner below it.
    subtree: HashMap<u64, (usize, usize)>,
}

impl OwnerSizes {
    fn of(graph: &GraphInspection) -> Self {
        let bytes: HashMap<u64, usize> = graph.nodes.iter().map(|n| (n.id, n.bytes)).collect();
        let own: HashMap<u64, usize> = graph
            .owners
            .iter()
            .map(|o| (o.id, o.nodes.iter().filter_map(|n| bytes.get(n)).sum()))
            .collect();
        // Deepest first: a child is added to its parent before the parent is
        // added to its own.
        let mut order: Vec<&graph::OwnerInfo> = graph.owners.iter().collect();
        order.sort_by_key(|o| std::cmp::Reverse(o.depth));
        let mut subtree: HashMap<u64, (usize, usize)> = HashMap::new();
        for owner in order {
            let mine = (owner.nodes.len(), own.get(&owner.id).copied().unwrap_or(0));
            let entry = subtree.entry(owner.id).or_default();
            entry.0 += mine.0;
            entry.1 += mine.1;
            let total = *entry;
            if let Some(parent) = owner.parent {
                let up = subtree.entry(parent).or_default();
                up.0 += total.0;
                up.1 += total.1;
            }
        }
        Self {
            firsts: owner_firsts(graph),
            own,
            subtree,
        }
    }
}

/// What names an owner: the first node it holds (an owner has no place of
/// its own; widgets of one kind create theirs through the same code).
fn owner_firsts(graph: &GraphInspection) -> HashMap<u64, String> {
    let by_id: HashMap<u64, &NodeInfo> = graph.nodes.iter().map(|n| (n.id, n)).collect();
    graph
        .owners
        .iter()
        .filter_map(|owner| {
            let first = by_id.get(owner.nodes.first()?)?;
            Some((owner.id, node_label(first)))
        })
        .collect()
}

fn owner_json(owner: &graph::OwnerInfo, sizes: &OwnerSizes) -> Json {
    let firsts = &sizes.firsts;
    let (subtree_nodes, subtree_bytes) = sizes.subtree.get(&owner.id).copied().unwrap_or_default();
    Json::object([
        ("id", id_text(owner.id)),
        ("parent", owner.parent.map_or(Json::Null, id_text)),
        (
            "at",
            owner
                .created
                .map_or(Json::Null, |at| Json::String(place(at))),
        ),
        (
            "first_node",
            firsts
                .get(&owner.id)
                .map_or(Json::Null, |first| Json::str(first.as_str())),
        ),
        ("effect", owner.effect.map_or(Json::Null, id_text)),
        ("depth", num(owner.depth)),
        ("nodes", num(owner.nodes.len())),
        ("bytes", num(sizes.own.get(&owner.id).copied().unwrap_or(0))),
        ("subtree_nodes", num(subtree_nodes)),
        ("subtree_bytes", num(subtree_bytes)),
        ("children", num(owner.children)),
        ("cleanups", num(owner.cleanups)),
        ("contexts", num(owner.contexts)),
    ])
}

fn reactive_owners(graph: &GraphInspection, args: &Json) -> Result<Json, String> {
    let sizes = OwnerSizes::of(graph);
    let firsts = &sizes.firsts;
    // An owner is named by where it was created; the owner of an effect's
    // runs, by the effect.
    let first_of = |owner: &graph::OwnerInfo| match owner.created {
        Some(at) => place(at),
        None => firsts.get(&owner.id).map_or_else(
            || "(runs of an effect)".to_owned(),
            |f| format!("runs of {f}"),
        ),
    };
    if let Some(id) = id_arg(args, "id")? {
        let owner = graph
            .owners
            .iter()
            .find(|o| o.id == id)
            .ok_or_else(|| format!("no live owner has id {id}"))?;
        let nodes = graph
            .nodes
            .iter()
            .filter(|n| n.owner == Some(id))
            .take(limit(args, 100))
            .map(node_json)
            .collect();
        let children = graph
            .owners
            .iter()
            .filter(|o| o.parent == Some(id))
            .map(|o| owner_json(o, &sizes))
            .collect();
        return Ok(Json::object([
            ("owner", owner_json(owner, &sizes)),
            ("nodes", Json::Array(nodes)),
            ("children", Json::Array(children)),
        ]));
    }
    let at = args.get("at").and_then(Json::as_str);
    let mut owners: Vec<&graph::OwnerInfo> = graph
        .owners
        .iter()
        .filter(|o| at.is_none_or(|at| first_of(o).contains(at)))
        .collect();
    owners.sort_by(|a, b| {
        b.nodes
            .len()
            .cmp(&a.nodes.len())
            .then(a.depth.cmp(&b.depth))
            .then(a.id.cmp(&b.id))
    });
    // Owners by the first node they hold: thousands of widgets share a few
    // places.
    let mut places: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    for owner in &graph.owners {
        let entry = places.entry(first_of(owner)).or_default();
        entry.0 += 1;
        entry.1 += owner.nodes.len();
        entry.2 += sizes.own.get(&owner.id).copied().unwrap_or(0);
    }
    let mut places: Vec<_> = places.into_iter().collect();
    places.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then_with(|| a.0.cmp(&b.0)));
    let shown = limit(args, 30);
    Ok(Json::object([
        ("owners", num(graph.owners.len())),
        (
            "roots",
            num(graph.owners.iter().filter(|o| o.parent.is_none()).count()),
        ),
        (
            "by_place",
            Json::Array(
                places
                    .into_iter()
                    .take(shown)
                    .map(|(at, (owners, nodes, bytes))| {
                        Json::object([
                            ("at", Json::String(at)),
                            ("owners", num(owners)),
                            ("nodes", num(nodes)),
                            ("bytes", num(bytes)),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("matching", num(owners.len())),
        (
            "largest",
            Json::Array(
                owners
                    .iter()
                    .take(shown)
                    .map(|o| owner_json(o, &sizes))
                    .collect(),
            ),
        ),
    ]))
}

fn executor_json(stats: &iron_engine_runtime::conductor::ExecutorStats) -> Json {
    Json::object([
        ("threads", num(stats.threads)),
        ("max_threads", num(stats.max_threads)),
        ("queued", num(stats.queued)),
        ("running", num(stats.running)),
        ("max_queue_depth", num(stats.max_queue_depth)),
        ("submitted", big(stats.submitted)),
        ("completed", big(stats.completed)),
        ("panicked", big(stats.panicked)),
        ("skipped_cancelled", big(stats.cancelled)),
        ("rejected", big(stats.rejected)),
        (
            "queue_wait_ms_p50",
            stats.queue_wait_p50().map_or(Json::Null, millis),
        ),
        (
            "queue_wait_ms_p95",
            stats.queue_wait_p95().map_or(Json::Null, millis),
        ),
    ])
}

fn overflow_name(overflow: iron_engine_runtime::conductor::Overflow) -> &'static str {
    use iron_engine_runtime::conductor::Overflow;
    match overflow {
        Overflow::Wait => "wait",
        Overflow::Fail => "fail",
        Overflow::DropOldest => "drop_oldest",
        Overflow::DropNewest => "drop_newest",
    }
}

/// A job that went on for this long after its cancel is reported as a finding.
const LATE_CANCEL_FINDING: std::time::Duration = std::time::Duration::from_millis(100);

/// A conductor in one message for this long is stuck.
pub(crate) const STUCK_MESSAGE: std::time::Duration = std::time::Duration::from_secs(10);

fn inspect_conductors(args: &Json) -> Result<String, String> {
    use iron_engine_runtime::conductor;
    let view = args.get("view").and_then(Json::as_str).unwrap_or("summary");
    if !matches!(view, "summary" | "conductors" | "tasks" | "cancellation") {
        return Err(format!(
            "view is summary, conductors, tasks or cancellation, not {view:?}"
        ));
    }
    let wants = |section: &str| view == "summary" || view == section;
    let mut findings: Vec<String> = Vec::new();
    let mut out: Vec<(&str, Json)> = Vec::new();

    let conductors = conductor::conductors();
    for c in &conductors {
        let m = &c.mailbox;
        if m.dropped > 0 {
            findings.push(format!(
                "conductor {:?} dropped {} message(s) on overflow (capacity {})",
                c.name, m.dropped, m.capacity
            ));
        }
        if m.full > 0 {
            findings.push(format!(
                "conductor {:?} was found full {} time(s) (capacity {}): senders were refused or waited",
                c.name, m.full, m.capacity
            ));
        } else if m.peak >= m.capacity {
            findings.push(format!(
                "conductor {:?} filled its mailbox (peak {} of {})",
                c.name, m.peak, m.capacity
            ));
        }
        if c.cancelled && m.queued > 0 {
            findings.push(format!(
                "conductor {:?} is stopped with {} message(s) still queued",
                c.name, m.queued
            ));
        }
        if let Some(busy) = c.busy_for.filter(|b| *b >= STUCK_MESSAGE) {
            findings.push(format!(
                "conductor {:?} has been in one message for {:.0} s with {} waiting: it does not return",
                c.name,
                busy.as_secs_f64(),
                m.queued
            ));
        }
    }
    let ended = conductor::ended_conductors();
    for end in &ended {
        if end.reason == conductor::EndReason::Panicked {
            findings.push(format!(
                "conductor {:?} ({}) died by a panic and lost {} message(s)",
                end.name, end.state, end.lost
            ));
        }
    }
    if wants("conductors") {
        let list = conductors
            .iter()
            .map(|c| {
                let m = &c.mailbox;
                Json::object([
                    ("name", Json::str(c.name.as_str())),
                    ("state", Json::str(c.state)),
                    ("threaded", Json::Bool(c.threaded)),
                    ("queued", num(m.queued)),
                    ("capacity", num(m.capacity)),
                    ("peak", num(m.peak)),
                    ("sent", big(m.sent)),
                    ("found_full", big(m.full)),
                    ("dropped", big(m.dropped)),
                    ("overflow", Json::str(overflow_name(m.overflow))),
                    ("waiting_senders", num(m.waiting_senders)),
                    ("closed", Json::Bool(m.closed)),
                    ("cancelled", Json::Bool(c.cancelled)),
                    ("busy_ms", c.busy_for.map_or(Json::Null, millis)),
                ])
            })
            .collect();
        out.push(("conductors", Json::Array(list)));
        let ended = ended
            .iter()
            .map(|end| {
                Json::object([
                    ("name", Json::str(end.name.as_str())),
                    ("state", Json::str(end.state)),
                    (
                        "reason",
                        Json::str(match end.reason {
                            conductor::EndReason::Panicked => "panicked",
                            _ => "stopped",
                        }),
                    ),
                    ("lost", num(end.lost)),
                ])
            })
            .collect();
        out.push(("ended", Json::Array(ended)));
    }

    let executors = conductor::executor_stats();
    let pools = [
        ("compute", &executors.compute),
        ("io", &executors.io),
        ("realtime_io", &executors.realtime_io),
    ];
    for (name, stats) in pools {
        if stats.rejected > 0 {
            findings.push(format!(
                "the {name} executor refused {} job(s): its queue was full",
                stats.rejected
            ));
        }
        if stats.panicked > 0 {
            findings.push(format!(
                "{} job(s) panicked on the {name} executor",
                stats.panicked
            ));
        }
    }
    if executors.dedicated.panicked > 0 {
        findings.push(format!(
            "{} dedicated thread(s) panicked",
            executors.dedicated.panicked
        ));
    }
    if wants("tasks") {
        let cooperative = conductor::cooperative_stats();
        let (io_steal, compute_steal) = conductor::work_stealing_stats();
        let steal = |s: &conductor::WorkStealingStats| {
            Json::object([
                ("local_pushes", big(s.local_pushes)),
                ("steals", big(s.steals)),
                ("local_queued", num(s.local_queued)),
                ("local_panicked", big(s.local_panicked)),
            ])
        };
        out.push((
            "tasks",
            Json::object([
                ("compute", executor_json(&executors.compute)),
                ("io", executor_json(&executors.io)),
                ("realtime_io", executor_json(&executors.realtime_io)),
                (
                    "dedicated",
                    Json::object([
                        ("running", num(executors.dedicated.running)),
                        ("max_running", num(executors.dedicated.max_running)),
                        ("started", big(executors.dedicated.started)),
                        ("finished", big(executors.dedicated.finished)),
                        ("panicked", big(executors.dedicated.panicked)),
                        ("refused", big(executors.dedicated.refused)),
                        (
                            "names",
                            Json::Array(
                                conductor::dedicated_names()
                                    .into_iter()
                                    .map(Json::String)
                                    .collect(),
                            ),
                        ),
                    ]),
                ),
                (
                    "cooperative",
                    Json::object([
                        ("queued", num(cooperative.queued)),
                        ("slices", big(cooperative.slices)),
                        ("run", big(cooperative.run)),
                    ]),
                ),
                (
                    "work_stealing",
                    Json::object([("io", steal(&io_steal)), ("compute", steal(&compute_steal))]),
                ),
            ]),
        ));
    }

    let late = conductor::cancellation_stats();
    // Jobs that ignore their cancel show while they run, not only once
    // they end.
    let running = conductor::running_jobs();
    for job in &running {
        if job.cancelled_for.is_some_and(|c| c >= LATE_CANCEL_FINDING) {
            findings.push(format!(
                "a job is still running {:.0} ms after its cancel: {} — check the token between steps",
                job.cancelled_for.unwrap_or_default().as_secs_f64() * 1000.0,
                job.origin
            ));
        }
    }
    for kind in &late.slowest {
        if kind.longest >= LATE_CANCEL_FINDING {
            findings.push(format!(
                "a job went on for {:.0} ms after its cancel ({} run(s) ended late): {} — check the token between steps",
                kind.longest.as_secs_f64() * 1000.0,
                kind.jobs,
                kind.origin
            ));
        }
    }
    if wants("cancellation") {
        let skipped =
            executors.compute.cancelled + executors.io.cancelled + executors.realtime_io.cancelled;
        out.push((
            "cancellation",
            Json::object([
                ("skipped_before_start", big(skipped)),
                ("ended_after_cancel", big(late.late_jobs)),
                ("ran_past_cancel_ms", millis(late.late_total)),
                (
                    "running_now",
                    Json::Array(
                        running
                            .iter()
                            .map(|job| {
                                let mut pairs = vec![
                                    ("origin", Json::str(job.origin)),
                                    ("executor", Json::str(job.kind.as_str())),
                                    ("running_ms", millis(job.running_for)),
                                ];
                                if let Some(c) = job.cancelled_for {
                                    pairs.push(("cancelled_ms_ago", millis(c)));
                                }
                                Json::object(pairs)
                            })
                            .collect(),
                    ),
                ),
                (
                    "slowest",
                    Json::Array(
                        late.slowest
                            .iter()
                            .map(|k| {
                                Json::object([
                                    ("origin", Json::str(k.origin)),
                                    ("jobs", big(k.jobs)),
                                    ("longest_ms", millis(k.longest)),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]),
        ));
    }
    out.push((
        "findings",
        Json::Array(findings.into_iter().map(Json::String).collect()),
    ));
    Ok(Json::object(out).to_text())
}

fn causality_json(report: &CausalityReport, events: usize) -> (Json, bool) {
    let labels: HashMap<u64, String> = report
        .nodes
        .iter()
        .map(|n| (n.id, label(n.kind, n.name.as_deref(), n.created)))
        .collect();
    let what = |id: &u64| {
        Json::String(
            labels
                .get(id)
                .cloned()
                .unwrap_or_else(|| format!("node {id} (not followed)")),
        )
    };
    let list = |ids: &[u64]| Json::Array(ids.iter().map(what).collect());
    let wasted = report.unchanged_recomputes + report.overwritten_writes + report.same_flush_reruns;
    let unchanged: Vec<Json> = report
        .nodes
        .iter()
        .filter(|n| n.unchanged > 0)
        .map(|n| {
            Json::object([
                ("id", id_text(n.id)),
                ("what", what(&n.id)),
                ("runs", num(n.runs)),
                ("gave_equal_value", num(n.unchanged)),
            ])
        })
        .collect();
    let overwritten: Vec<Json> = report
        .nodes
        .iter()
        .filter(|n| n.overwritten > 0)
        .map(|n| {
            Json::object([
                ("id", id_text(n.id)),
                ("what", what(&n.id)),
                ("writes", num(n.writes)),
                ("replaced_unread", num(n.overwritten)),
            ])
        })
        .collect();
    let reruns: Vec<Json> = report
        .nodes
        .iter()
        .filter(|n| n.reruns > 0)
        .map(|n| {
            Json::object([
                ("id", id_text(n.id)),
                ("what", what(&n.id)),
                ("runs", num(n.runs)),
                ("extra_runs_in_a_flush", num(n.reruns)),
            ])
        })
        .collect();
    let chains: Vec<Json> = report
        .links
        .iter()
        .take(events)
        .map(|link| {
            Json::object([
                ("write_of", what(&link.root)),
                ("ran", what(&link.target)),
                ("times", num(link.runs)),
            ])
        })
        .collect();
    let steps: Vec<Json> = report
        .events
        .iter()
        .map(|event| match event {
            CausalEvent::Write {
                seq,
                node,
                listeners,
                operation,
            } => {
                let mut pairs = vec![
                    ("seq", big(*seq)),
                    ("write", what(node)),
                    ("listeners", num(*listeners)),
                ];
                if let Some(operation) = operation {
                    pairs.push(("operation", big(*operation)));
                }
                Json::object(pairs)
            }
            CausalEvent::Frame { seq, index } => {
                Json::object([("seq", big(*seq)), ("frame_ended", big(*index))])
            }
            CausalEvent::Run {
                seq,
                node,
                causes,
                roots,
                changed,
                first,
            } => {
                let mut pairs = vec![
                    ("seq", big(*seq)),
                    ("run", what(node)),
                    ("because_of", list(causes)),
                    ("written", list(roots)),
                ];
                if let Some(changed) = changed {
                    pairs.push(("value_changed", Json::Bool(*changed)));
                }
                if *first {
                    pairs.push(("first_run", Json::Bool(true)));
                }
                Json::object(pairs)
            }
        })
        .collect();
    let json = Json::object([
        (
            "totals",
            Json::object([
                ("writes", big(report.writes)),
                ("computed_runs", big(report.computed_runs)),
                ("effect_runs", big(report.effect_runs)),
                (
                    "computeds_that_gave_an_equal_value",
                    big(report.unchanged_recomputes),
                ),
                ("writes_replaced_unread", big(report.overwritten_writes)),
                (
                    "extra_effect_runs_in_a_flush",
                    big(report.same_flush_reruns),
                ),
                ("nodes_seen", num(report.nodes.len())),
                ("events_not_shown", big(report.events_dropped)),
            ]),
        ),
        (
            "wasted",
            Json::object([
                ("computeds_that_gave_an_equal_value", Json::Array(unchanged)),
                ("writes_replaced_unread", Json::Array(overwritten)),
                ("effects_run_again_in_a_flush", Json::Array(reruns)),
            ]),
        ),
        ("chains", Json::Array(chains)),
        ("events", Json::Array(steps)),
    ]);
    (json, wasted > 0)
}

/// One operation of the recording, with where its time went and the chain
/// that started it (`ops`: the whole record, to follow the parents).
fn operation_json(op: &OperationRecord, ops: &[OperationRecord], wrote: Vec<Json>) -> Json {
    let span = |from: Option<std::time::Duration>, to: Option<std::time::Duration>| match (from, to)
    {
        (Some(from), Some(to)) => millis(to.saturating_sub(from)),
        _ => Json::Null,
    };
    let mut pairs = vec![
        ("operation", big(op.id)),
        ("kind", Json::str(op.kind)),
        ("outcome", Json::str(op.outcome.unwrap_or("still running"))),
    ];
    // An input starts in the host; what tells it apart is the event and
    // the widget it reached (with the app line that built that widget).
    if op.kind == "input" {
        pairs.extend(input_json(op));
    } else {
        pairs.push(("started_at", Json::String(place(op.origin))));
    }
    let chain = chain_json(op, ops);
    if !chain.is_empty() {
        pairs.push(("started_by", Json::Array(chain)));
    }
    if matches!(op.kind, "load" | "job") {
        pairs.push((
            "ms",
            Json::object([
                (
                    "waiting_for_a_worker",
                    span(Some(op.started), op.job_started),
                ),
                ("running", span(op.job_started, op.job_ended)),
                ("waiting_for_the_ui_thread", span(op.job_ended, op.applied)),
                ("total", span(Some(op.started), op.applied)),
            ]),
        ));
    }
    if !wrote.is_empty() {
        pairs.push(("wrote", Json::Array(wrote)));
    }
    Json::object(pairs)
}

/// The event and the widget of an input operation.
fn input_json(op: &OperationRecord) -> Vec<(&'static str, Json)> {
    let mut pairs = vec![("event", Json::str(op.detail.unwrap_or("input")))];
    if let Some(widget) = op.widget {
        pairs.push(("widget", Json::String(widget.to_string())));
        if let Some(at) = iron_engine_core::core::widget::WidgetId(widget).origin() {
            pairs.push(("widget_at", Json::String(place(at))));
        }
    }
    pairs
}

/// The operations that started `op`, nearest first, up to the user's input.
fn chain_json(op: &OperationRecord, ops: &[OperationRecord]) -> Vec<Json> {
    let mut chain = Vec::new();
    let mut parent = op.parent;
    while parent != 0 && chain.len() < 8 {
        let Some(up) = ops.iter().find(|o| o.id == parent) else {
            chain.push(Json::object([
                ("operation", big(parent)),
                ("kind", Json::str("no longer in the record")),
            ]));
            break;
        };
        let mut pairs = vec![("operation", big(up.id)), ("kind", Json::str(up.kind))];
        if up.kind == "input" {
            pairs.extend(input_json(up));
        } else {
            pairs.push(("started_at", Json::String(place(up.origin))));
        }
        chain.push(Json::object(pairs));
        parent = up.parent;
    }
    chain
}

/// The recording cut at the end of each frame: which operations and direct
/// writes each frame shows, and what ran because of them.
fn frames_json(report: &CausalityReport, ops: &[OperationRecord], frames: usize) -> Json {
    #[derive(Default)]
    struct Frame {
        index: Option<u64>,
        by_op: Vec<(u64, Vec<u64>)>,
        direct: Vec<u64>,
        ran: Vec<(u64, Option<bool>)>,
    }
    let labels: HashMap<u64, String> = report
        .nodes
        .iter()
        .map(|n| (n.id, label(n.kind, n.name.as_deref(), n.created)))
        .collect();
    let what = |id: &u64| {
        Json::String(
            labels
                .get(id)
                .cloned()
                .unwrap_or_else(|| format!("node {id} (not followed)")),
        )
    };
    let mut cut: Vec<Frame> = Vec::new();
    let mut open = Frame::default();
    for event in &report.events {
        match event {
            CausalEvent::Write {
                node, operation, ..
            } => match operation {
                None => {
                    if !open.direct.contains(node) {
                        open.direct.push(*node);
                    }
                }
                Some(op) => {
                    if !open.by_op.iter().any(|(id, _)| id == op) {
                        open.by_op.push((*op, Vec::new()));
                    }
                    let wrote = open.by_op.iter_mut().find(|(id, _)| id == op);
                    if let Some((_, nodes)) = wrote {
                        if !nodes.contains(node) {
                            nodes.push(*node);
                        }
                    }
                }
            },
            CausalEvent::Run { node, changed, .. } => open.ran.push((*node, *changed)),
            CausalEvent::Frame { index, .. } => {
                open.index = Some(*index);
                cut.push(std::mem::take(&mut open));
            }
        }
    }
    if !(open.by_op.is_empty() && open.direct.is_empty() && open.ran.is_empty()) {
        cut.push(open);
    }
    let skipped = cut.len().saturating_sub(frames);
    let shown: Vec<Json> = cut
        .iter()
        .skip(skipped)
        .map(|frame| {
            let operations: Vec<Json> = frame
                .by_op
                .iter()
                .map(|(id, nodes)| {
                    let wrote = nodes.iter().map(what).collect();
                    match ops.iter().find(|op| op.id == *id) {
                        Some(op) => operation_json(op, ops, wrote),
                        None => Json::object([
                            ("operation", big(*id)),
                            ("kind", Json::str("no longer in the record")),
                            ("wrote", Json::Array(wrote)),
                        ]),
                    }
                })
                .collect();
            let ran: Vec<Json> = frame
                .ran
                .iter()
                .map(|(node, changed)| match changed {
                    Some(changed) => {
                        Json::object([("ran", what(node)), ("value_changed", Json::Bool(*changed))])
                    }
                    None => Json::object([("ran", what(node))]),
                })
                .collect();
            Json::object([
                (
                    "frame",
                    frame.index.map_or(Json::str("not presented yet"), big),
                ),
                ("operations", Json::Array(operations)),
                (
                    "direct_writes",
                    Json::Array(frame.direct.iter().map(what).collect()),
                ),
                ("ran", Json::Array(ran)),
            ])
        })
        .collect();
    // Operations that wrote nothing a frame showed: still running, refused,
    // cancelled, or answered with what was already there.
    let wrote: Vec<u64> = cut
        .iter()
        .flat_map(|frame| frame.by_op.iter().map(|(id, _)| *id))
        .collect();
    let silent: Vec<Json> = ops
        .iter()
        .filter(|op| !wrote.contains(&op.id))
        .map(|op| operation_json(op, ops, Vec::new()))
        .collect();
    Json::object([
        ("frames", Json::Array(shown)),
        ("earlier_frames_not_shown", num(skipped)),
        (
            "operations_that_changed_nothing_on_screen",
            Json::Array(silent),
        ),
        ("events_no_longer_kept", big(report.events_dropped)),
    ])
}

fn observe_causality(args: &Json) -> Result<String, String> {
    let action = args
        .get("action")
        .and_then(Json::as_str)
        .unwrap_or_default();
    let events = limit(args, 40);
    match action {
        "start" => {
            graph::set_causality(true);
            Ok("recording which write runs what: do the steps, then call observe_causality with action \"stop\" (or \"read\" to look without ending)".to_owned())
        }
        "read" | "stop" => {
            let view = args.get("view").and_then(Json::as_str).unwrap_or("summary");
            if !matches!(view, "summary" | "frames" | "input") {
                return Err("view must be \"summary\", \"frames\" or \"input\"".to_owned());
            }
            // The input view reads the observer, not this recording: it
            // needs no start and ends nothing.
            if view == "input" {
                return Ok(action_stages_json(events).to_text());
            }
            let all = if view == "frames" { usize::MAX } else { events };
            let report = graph::causality_report(all)
                .ok_or("call observe_causality with action \"start\" first")?;
            let ops = operations(report.operations_after);
            if action == "stop" {
                graph::set_causality(false);
            }
            let running: Vec<String> = ops
                .iter()
                .filter(|op| op.outcome.is_none())
                .map(|op| format!("{} started at {}", op.kind, place(op.origin)))
                .collect();
            if !running.is_empty()
                && args.get("expect_finished").and_then(Json::as_bool) == Some(true)
            {
                return Err(format!(
                    "the steps left work that has not ended: {}",
                    running.join("; ")
                ));
            }
            if view == "frames" {
                return Ok(frames_json(&report, &ops, events).to_text());
            }
            let (json, wasted) = causality_json(&report, events);
            let text = json.to_text();
            if wasted && args.get("expect_no_waste").and_then(Json::as_bool) == Some(true) {
                return Err(format!(
                    "the steps did work that changed nothing (see \"wasted\"):\n{text}"
                ));
            }
            Ok(text)
        }
        "status" => Ok(Json::object([("recording", Json::Bool(graph::causality()))]).to_text()),
        _ => Err("action must be \"start\", \"read\", \"stop\" or \"status\"".to_owned()),
    }
}

/// `inspect_tree` with `view: "timing"`: what each component costs.
pub(crate) fn component_timing(args: &Json) -> Result<String, String> {
    use iron_engine_core::core::widget::timing;
    let action = match args.get("action").and_then(Json::as_str) {
        Some(action) => action,
        None if timing::recording() => "read",
        None => "start",
    };
    if let Some(floor) = args.get("floor_us") {
        let us = floor
            .as_u64()
            .ok_or("floor_us is a whole number of microseconds")?;
        timing::set_floor(std::time::Duration::from_micros(us));
    }
    match action {
        "start" => {
            timing::set_recording(true);
            Ok("recording the time of each component: do the steps, then call inspect_tree with view \"timing\" again (action \"stop\" ends the recording)".to_owned())
        }
        "read" | "stop" => {
            let report = timing::report(limit(args, 15));
            if action == "stop" {
                timing::set_recording(false);
            }
            Ok(component_timing_json(&report).to_text())
        }
        _ => Err("action must be \"start\", \"read\" or \"stop\"".to_owned()),
    }
}

/// `inspect_tree` with `view: "paint_check"`: whether the reused screen is
/// the one a painting from nothing gives.
pub(crate) fn paint_check(args: &Json) -> Result<String, String> {
    use iron_engine_core::core::widget::paint_check;
    let action = match args.get("action").and_then(Json::as_str) {
        Some(action) => action,
        None if paint_check::checking() => "read",
        None => "start",
    };
    if action == "start" {
        paint_check::set_checking(true);
        return Ok("every frame is now painted twice and compared: do the steps, then call inspect_tree with view \"paint_check\" again (action \"stop\" ends the check)".to_owned());
    }
    if !matches!(action, "read" | "stop") {
        return Err("action must be \"start\", \"read\" or \"stop\"".to_owned());
    }
    let report = paint_check::report();
    if action == "stop" {
        paint_check::set_checking(false);
    }
    let found = report.found.iter().map(|stale| {
        Json::object([
            ("frame", big(stale.frame)),
            ("part", Json::str(stale.part.as_str())),
            ("component", Json::str(stale.type_name)),
            (
                "at",
                stale.origin.map_or(Json::Null, |at| Json::str(place(at))),
            ),
            ("id", stale.id.map_or(Json::Null, |id| big(id.0))),
            ("widgets", big(stale.widgets as u64)),
            ("has", Json::str(stale.kept.as_str())),
            ("should_have", Json::str(stale.fresh.as_str())),
        ])
    });
    let text = Json::object([
        ("checking", Json::Bool(paint_check::checking())),
        ("frames_compared", big(report.frames)),
        ("frames_drawn_whole", big(report.whole)),
        ("frames_stale", big(report.stale)),
        ("found", Json::Array(found.collect())),
        (
            "how_to_read",
            Json::str("found has the first frame each widget was wrong in; the widget is the first in tree order whose place differs, or the innermost one around the shape or text. A widget that changes what it draws without marking itself, or a mark that never reached the ones above it, leaves an old drawing. frames_drawn_whole have ordered effects (blur, glass, groups) and reuse nothing piece by piece. A layout that is itself old is not seen: both paintings read the same one."),
        ),
    ])
    .to_text();
    if report.stale > 0 && args.get("expect_clean").and_then(Json::as_bool) == Some(true) {
        return Err(format!(
            "the screen kept something old in {} frame(s):\n{text}",
            report.stale
        ));
    }
    Ok(text)
}

fn component_timing_json(report: &iron_engine_core::core::widget::timing::Report) -> Json {
    let ms = |d: std::time::Duration| Json::Number((d.as_secs_f64() * 100_000.0).round() / 100.0);
    let at = |origin: Option<&'static Location<'static>>| {
        origin.map_or(Json::Null, |at| Json::str(place(at)))
    };
    let last: Vec<Json> = report
        .last_frame
        .iter()
        .map(|time| {
            Json::object([
                ("component", Json::str(time.type_name)),
                ("at", at(time.origin)),
                ("id", big(time.id.0)),
                ("phase", Json::str(time.phase.as_str())),
                ("own_ms", ms(time.own)),
                ("with_children_ms", ms(time.whole)),
            ])
        })
        .collect();
    let totals: Vec<Json> = report
        .totals
        .iter()
        .map(|total| {
            let mean = total.own.as_secs_f64() * 1_000_000.0 / total.count.max(1) as f64;
            Json::object([
                ("component", Json::str(total.type_name)),
                ("at", at(total.origin)),
                ("phase", Json::str(total.phase.as_str())),
                ("count", big(total.count)),
                ("own_ms", ms(total.own)),
                ("mean_us", Json::Number((mean * 10.0).round() / 10.0)),
                ("slowest_ms", ms(total.slowest)),
                ("slowest_id", big(total.slowest_id.0)),
            ])
        })
        .collect();
    Json::object([
        ("recording", Json::Bool(report.recording)),
        ("frames", big(report.frames)),
        (
            "floor_us",
            big(u64::try_from(report.floor.as_micros()).unwrap_or(u64::MAX)),
        ),
        ("last_frame", Json::Array(last)),
        ("left_out", big(report.left_out)),
        ("since_start", Json::Array(totals)),
        ("not_attributed_measure_ms", ms(report.not_attributed)),
        (
            "how_to_read",
            Json::str("own_ms is the component's own time, without the components inside it. Phases: layout (the component building its layout nodes), measure (the solver asking its text or height measures) and paint. last_frame has the components whose own time in the last frame that drew passed floor_us, the slowest first; since_start adds up every component by type, creation line and phase. at is the line of the app that created it; inspect_pick or inspect_tree shows the component of an id. not_attributed_measure_ms is the measure time of layout nodes created before the recording started."),
        ),
    ])
}

/// The last user actions on their way to the screen, by stage.
fn action_stages_json(most: usize) -> Json {
    use iron_engine_runtime::observe::{global, InputStage};
    let observer = global();
    let all = observer.input_latencies();
    let ms = |v: f64| Json::Number((v * 100.0).round() / 100.0);
    let actions: Vec<Json> = all
        .iter()
        .rev()
        .take(most)
        .map(|input| {
            let stages = InputStage::ALL
                .into_iter()
                .zip(input.stages_ms)
                .map(|(stage, at)| (stage.as_str(), at.map_or(Json::Null, ms)));
            Json::object([
                ("kind", Json::str(input.kind)),
                ("received_ms", ms(input.received_ms)),
                ("latency_ms", ms(input.latency_ms)),
                ("stages_ms", Json::object(stages)),
                (
                    "slowest",
                    input
                        .slowest()
                        .map_or(Json::Null, |(stage, _)| Json::str(stage.as_str())),
                ),
                ("ends_at", Json::str(input.present_source.as_str())),
                ("actions_in_frame", big(u64::from(input.actions_in_frame))),
                ("generated_mid_frame", Json::Bool(input.mid_frame)),
            ])
        })
        .collect();
    Json::object([
        ("recording", Json::Bool(observer.is_enabled())),
        ("actions", Json::Array(actions)),
        (
            "stages",
            Json::str("queue: in the system before the app received it (the system stamps events in steps of 1 to 16 ms; null where it does not say or the action was sent by a tool). handle: in the app's handlers. wait: handled, until the frame started, which is when the display took the frame before (up to one refresh). layout, paint: of that frame. submit: the rest of the frame on the CPU. present: from the GPU to the screen. latency_ms is from the app receiving it to ends_at: refresh_estimate (the first refresh of the screen after the frame was handed over; the compositor may add one) or submit (the frame handed to the GPU, where the system has no refresh clock)."),
        ),
        (
            "hint",
            Json::str(if observer.is_enabled() {
                "read_metrics {\"filter\":\"iron.input\"} has every action since the start, by stage and by kind"
            } else {
                "nothing is recorded: turn recording on (observe_control enabled: true, or compare_metrics action start) and do the steps"
            }),
        ),
    ])
}

/// What the app held at an `inspect_cleanup` mark.
#[derive(Clone, Default, PartialEq)]
struct Held {
    /// Countable things by name: graph nodes by kind and place, owners by
    /// place, guardian leases by label, conductors by name, and single
    /// totals.
    counts: BTreeMap<String, u64>,
}

iron_thread_store::thread_store! {
    static MARK: std::cell::RefCell<Option<Held>> = const { std::cell::RefCell::new(None) };
}

fn held_now() -> Held {
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut add = |key: String, n: u64| *counts.entry(key).or_default() += n;
    let graph = graph::inspect();
    for ((at, kind), (count, _)) in nodes_by_place(&graph) {
        add(format!("{kind} at {at}"), count as u64);
    }
    for owner in &graph.owners {
        if let Some(at) = owner.created {
            add(format!("owner at {}", place(at)), 1);
        }
    }
    let guardian = iron_engine_runtime::guardian::report();
    for (label, held) in &guardian.held_by_label {
        add(format!("guardian lease {label:?}"), *held as u64);
    }
    add(
        "guardian deferred cleanups".to_owned(),
        guardian.deferred as u64,
    );
    for conductor in iron_engine_runtime::conductor::conductors() {
        add(
            format!("conductor {:?} ({})", conductor.name, conductor.state),
            1,
        );
    }
    let executors = iron_engine_runtime::conductor::executor_stats();
    add(
        "dedicated threads running".to_owned(),
        executors.dedicated.running as u64,
    );
    add(
        "background jobs queued or running".to_owned(),
        (executors.compute.queued
            + executors.compute.running
            + executors.io.queued
            + executors.io.running
            + executors.realtime_io.queued
            + executors.realtime_io.running) as u64,
    );
    add(
        "animations playing".to_owned(),
        md3_design::motion::list_animations(false)
            .iter()
            .filter(|a| a.state.name() == "playing")
            .count() as u64,
    );
    Held { counts }
}

fn inspect_cleanup(args: &Json) -> Result<String, String> {
    let action = args
        .get("action")
        .and_then(Json::as_str)
        .unwrap_or("report");
    match action {
        "report" => {
            let graph = graph::inspect();
            let Json::Object(mut report) = super::dev::guardian_report_json() else {
                return Err("the guardian gave no report".to_owned());
            };
            report.insert("reactive".to_owned(), graph_totals(&graph));
            report.insert(
                "conductors".to_owned(),
                num(iron_engine_runtime::conductor::conductors().len()),
            );
            report.insert(
                "marked".to_owned(),
                Json::Bool(MARK.with(|m| m.borrow().is_some())),
            );
            Ok(Json::Object(report).to_text())
        }
        "mark" => {
            let held = held_now();
            let things = held.counts.values().sum::<u64>();
            MARK.with(|m| *m.borrow_mut() = Some(held));
            Ok(format!(
                "marked {things} thing(s) held now: open the screen, close it, let the app settle (wait_for_idle), then call inspect_cleanup with action \"verify\". Open and close it once before the mark, so what the first opening keeps for good (caches, shared state) is not counted"
            ))
        }
        "verify" => {
            let before = MARK
                .with(|m| m.borrow().clone())
                .ok_or("call inspect_cleanup with action \"mark\" first")?;
            let now = held_now();
            let mut grew = Vec::new();
            let mut left_over = 0_u64;
            for (what, after) in &now.counts {
                let was = before.counts.get(what).copied().unwrap_or(0);
                if *after > was {
                    left_over += after - was;
                    grew.push((what.clone(), was, *after));
                }
            }
            grew.sort_by(|a, b| (b.2 - b.1).cmp(&(a.2 - a.1)).then_with(|| a.0.cmp(&b.0)));
            let shrank = before
                .counts
                .iter()
                .filter(|(what, was)| now.counts.get(*what).copied().unwrap_or(0) < **was)
                .count();
            let shown = limit(args, 40);
            let clean = grew.is_empty();
            let text = Json::object([
                ("clean", Json::Bool(clean)),
                ("left_over", big(left_over)),
                ("kinds_that_grew", num(grew.len())),
                ("kinds_that_shrank", num(shrank)),
                (
                    "grew",
                    Json::Array(
                        grew.into_iter()
                            .take(shown)
                            .map(|(what, was, after)| {
                                Json::object([
                                    ("what", Json::String(what)),
                                    ("at_mark", big(was)),
                                    ("now", big(after)),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ])
            .to_text();
            if args.get("keep_mark").and_then(Json::as_bool) != Some(true) {
                MARK.with(|m| *m.borrow_mut() = None);
            }
            if !clean && args.get("expect_clean").and_then(Json::as_bool) == Some(true) {
                return Err(format!(
                    "{left_over} thing(s) held since the mark were not given back:\n{text}"
                ));
            }
            Ok(text)
        }
        _ => Err("action must be \"report\", \"mark\" or \"verify\"".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::core::graph::{Computed, Effect, Owner, Signal};

    /// The tools without a frame (no widget to tie effects to).
    fn call(tool: &str, args: &Json) -> Result<String, String> {
        super::call(tool, args, None)
    }

    fn args(pairs: &[(&str, Json)]) -> Json {
        Json::object(pairs.iter().map(|(k, v)| (*k, v.clone())))
    }

    fn parsed(text: &str) -> Json {
        Json::parse(text).unwrap_or(Json::Null)
    }

    #[test]
    fn the_summary_counts_nodes_by_kind_and_place() {
        let owner = Owner::new();
        let _nodes = owner.run(|| {
            let a = Signal::new(1);
            let b = Computed::new(move || a.get() + 1);
            assert_eq!(b.get(), 2);
            (a, b)
        });
        let out = parsed(&call("inspect_reactive", &Json::Null).unwrap_or_default());
        let totals = out.get("totals").cloned().unwrap_or(Json::Null);
        assert!(totals.get("signals").and_then(Json::as_u64) >= Some(1));
        assert!(totals.get("computeds").and_then(Json::as_u64) >= Some(1));
        let places = out.get("by_place").and_then(Json::as_array).unwrap_or(&[]);
        assert!(places.iter().any(|p| p
            .get("at")
            .and_then(Json::as_str)
            .is_some_and(|at| at.contains("structure.rs:"))));
    }

    /// The whole chain in one frame: the user's press on a widget starts a
    /// job, the job posts its answer to the UI thread, the answer writes a
    /// signal, the frame shows it. The frame names the job, the press that
    /// started it and the widget the press reached.
    #[test]
    fn the_frames_view_follows_an_input_through_a_job_to_the_frame() {
        use iron_engine_core::core::conductor::{spawn_with_main, HeadlessHost, Traits};
        use iron_engine_core::core::graph::StateSnapshot;
        use iron_engine_core::core::widget::WidgetId;
        use iron_engine_runtime::conductor::operation as ops;
        let mut host = HeadlessHost::new();
        let owner = Owner::new();
        let (result, _watch) = owner.run(|| {
            let result = Signal::named("r92.result", 0_u32);
            let watch = Effect::new(move || {
                let _ = result.get();
            });
            (result, watch)
        });
        let button = WidgetId::next();
        let button_line = line!() - 1;
        let _ = call(
            "observe_causality",
            &args(&[("action", Json::str("start"))]),
        );
        // What the host does for a press: one operation around its handling.
        let press = ops::begin_with("input", Some("press"), std::panic::Location::caller());
        ops::with_current(press, || {
            ops::note_widget(button.0);
            let posted = spawn_with_main(
                Traits::compute(),
                &host.handle(),
                || 5_u32,
                |_, value| {
                    let mut answer = StateSnapshot::default();
                    answer.insert("r92.result".to_owned(), value.to_string());
                    let _ = iron_engine_core::core::hot_state::restore_state(&answer);
                },
            );
            assert!(posted.is_ok());
        });
        ops::end(press, "handled");
        // The job posts its answer before the worker marks it completed:
        // wait for both, or the view can catch it still running.
        let job_done = || {
            ops::operations(0)
                .iter()
                .any(|op| op.kind == "job" && op.parent == press && op.outcome.is_some())
        };
        for _ in 0..20_000 {
            let _ = host.drain();
            if result.get_untracked() == 5 && job_done() {
                break;
            }
            std::thread::yield_now();
        }
        graph::note_frame();
        let out = parsed(
            &call(
                "observe_causality",
                &args(&[("action", Json::str("stop")), ("view", Json::str("frames"))]),
            )
            .unwrap_or_default(),
        );
        assert_eq!(result.get_untracked(), 5);
        let frames = out.get("frames").and_then(Json::as_array).unwrap_or(&[]);
        let job = frames
            .iter()
            .flat_map(|f| f.get("operations").and_then(Json::as_array).unwrap_or(&[]))
            .find(|op| op.get("kind").and_then(Json::as_str) == Some("job"))
            .cloned()
            .unwrap_or(Json::Null);
        assert_eq!(
            job.get("outcome").and_then(Json::as_str),
            Some("completed"),
            "{out:?}"
        );
        assert!(
            job.get("wrote")
                .is_some_and(|w| w.to_text().contains("r92.result")),
            "{out:?}"
        );
        let by = job
            .get("started_by")
            .and_then(Json::as_array)
            .and_then(|c| c.first())
            .cloned()
            .unwrap_or(Json::Null);
        assert_eq!(
            by.get("kind").and_then(Json::as_str),
            Some("input"),
            "{out:?}"
        );
        assert_eq!(by.get("event").and_then(Json::as_str), Some("press"));
        assert_eq!(
            by.get("widget").and_then(Json::as_str),
            Some(button.0.to_string().as_str())
        );
        let at = by
            .get("widget_at")
            .and_then(Json::as_str)
            .unwrap_or_default();
        assert!(at.ends_with(&format!("structure.rs:{button_line}")), "{at}");
        let ms = job.get("ms").cloned().unwrap_or(Json::Null);
        assert!(
            ms.get("running").and_then(Json::as_f64).is_some(),
            "{out:?}"
        );
        assert!(ms.get("total").and_then(Json::as_f64).is_some(), "{out:?}");
        drop(owner);
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "waits for a worker thread; wasm32 has none"
    )]
    fn the_frames_view_ties_a_load_to_its_frame_and_its_time() {
        use iron_engine_core::core::conductor::{HeadlessHost, Traits};
        use iron_engine_core::core::resource::Resource;
        let mut host = HeadlessHost::new();
        let owner = Owner::new();
        let (resource, _watch) = owner.run(|| {
            let resource: std::rc::Rc<Resource<u32, String>> =
                std::rc::Rc::new(Resource::new(&host.handle()));
            let seen = resource.clone();
            let watch = Effect::new(move || {
                let _ = seen.state();
            });
            (resource, watch)
        });
        let _ = call(
            "observe_causality",
            &args(&[("action", Json::str("start"))]),
        );
        let line = line!() + 1;
        let _ = resource.load(Traits::io(), |_| Ok(3));
        graph::note_frame();
        for _ in 0..20_000 {
            let _ = host.drain();
            // The answer is posted from inside the job: it can be applied
            // before the worker notes that the job returned.
            let returned = iron_engine_core::core::operation::operations(0)
                .iter()
                .all(|op| op.job_ended.is_some());
            if returned && !resource.is_loading() {
                break;
            }
            std::thread::yield_now();
        }
        graph::note_frame();
        let out = parsed(
            &call(
                "observe_causality",
                &args(&[("action", Json::str("stop")), ("view", Json::str("frames"))]),
            )
            .unwrap_or_default(),
        );
        let frames = out.get("frames").and_then(Json::as_array).unwrap_or(&[]);
        assert_eq!(frames.len(), 2, "{out:?}");
        // First frame: the indicator, written by the caller.
        assert_eq!(frames[0].get("frame").and_then(Json::as_u64), Some(1));
        let direct = frames[0].get("direct_writes").and_then(Json::as_array);
        assert!(direct.is_some_and(|d| !d.is_empty()));
        assert!(frames[0]
            .get("operations")
            .and_then(Json::as_array)
            .is_some_and(<[Json]>::is_empty));
        // Second frame: the answer, with the load that brought it.
        let ops = frames[1]
            .get("operations")
            .and_then(Json::as_array)
            .unwrap_or(&[]);
        assert_eq!(ops.len(), 1, "one operation in the second frame: {out:?}");
        let load = ops.first().unwrap_or(&Json::Null);
        assert_eq!(load.get("kind").and_then(Json::as_str), Some("load"));
        assert_eq!(load.get("outcome").and_then(Json::as_str), Some("loaded"));
        let at = load
            .get("started_at")
            .and_then(Json::as_str)
            .unwrap_or_default();
        assert!(at.ends_with(&format!("structure.rs:{line}")), "{at}");
        let ms = load.get("ms").unwrap_or(&Json::Null);
        for part in [
            "waiting_for_a_worker",
            "running",
            "waiting_for_the_ui_thread",
            "total",
        ] {
            assert!(
                ms.get(part).and_then(Json::as_f64).is_some(),
                "{part}: {out:?}"
            );
        }
        assert!(load
            .get("wrote")
            .and_then(Json::as_array)
            .is_some_and(|w| !w.is_empty()));
        assert!(frames[1]
            .get("ran")
            .and_then(Json::as_array)
            .is_some_and(|r| !r.is_empty()));
        // A load that has not answered fails the check for unfinished work.
        let _ = call(
            "observe_causality",
            &args(&[("action", Json::str("start"))]),
        );
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let _ = resource.load(Traits::io(), move |_| {
            let _ = gate.recv_timeout(std::time::Duration::from_secs(10));
            Ok(4)
        });
        let unfinished = call(
            "observe_causality",
            &args(&[
                ("action", Json::str("read")),
                ("expect_finished", Json::Bool(true)),
            ]),
        );
        assert!(
            unfinished
                .as_ref()
                .is_err_and(|why| why.contains("load started at") && why.contains("structure.rs")),
            "{unfinished:?}"
        );
        let _ = release.send(());
        assert!(call(
            "observe_causality",
            &args(&[("action", Json::str("read")), ("view", Json::str("x"))])
        )
        .is_err());
        let _ = call("observe_causality", &args(&[("action", Json::str("stop"))]));
    }

    #[test]
    fn a_trace_names_where_a_value_comes_from_and_who_reads_it() {
        let owner = Owner::new();
        let (price, _keep) = owner.run(|| {
            let price = Signal::named("structure.test.price", 10);
            let total = Computed::new(move || price.get() * 2);
            let effect = Effect::new(move || {
                let _ = total.get();
            });
            (price, (total, effect))
        });
        let out = parsed(
            &call(
                "inspect_reactive",
                &args(&[
                    ("view", Json::str("trace")),
                    ("name", Json::str("structure.test.price")),
                ]),
            )
            .unwrap_or_default(),
        );
        let consumers = out.get("consumers").and_then(Json::as_array).unwrap_or(&[]);
        assert_eq!(consumers.len(), 2, "the computed and the effect behind it");
        assert_eq!(consumers[1].get("steps").and_then(Json::as_u64), Some(2));
        assert_eq!(
            out.get("owner_path")
                .and_then(Json::as_array)
                .map(<[Json]>::len),
            Some(1)
        );
        // By id, as text, from the other end of the chain.
        let effect_id = consumers[1]
            .get("id")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned();
        let back = parsed(
            &call(
                "inspect_reactive",
                &args(&[
                    ("view", Json::str("trace")),
                    ("id", Json::String(effect_id)),
                ]),
            )
            .unwrap_or_default(),
        );
        let origins = back.get("origins").and_then(Json::as_array).unwrap_or(&[]);
        assert!(origins
            .iter()
            .any(|o| o.get("id").and_then(Json::as_str) == Some(price.id().to_string().as_str())));
        assert!(call(
            "inspect_reactive",
            &args(&[("view", Json::str("trace")), ("name", Json::str("no.such"))])
        )
        .is_err());
    }

    #[test]
    fn owners_are_listed_by_place_and_one_can_be_opened() {
        let owner = Owner::new();
        let signal = owner.run(|| Signal::new(5));
        let graph = graph::inspect();
        let id = graph
            .nodes
            .iter()
            .find(|n| n.id == signal.id())
            .and_then(|n| n.owner)
            .unwrap_or_default();
        let list = parsed(
            &call("inspect_reactive", &args(&[("view", Json::str("owners"))])).unwrap_or_default(),
        );
        assert!(list.get("roots").and_then(Json::as_u64) >= Some(1));
        let one = parsed(
            &call(
                "inspect_reactive",
                &args(&[("view", Json::str("owners")), ("id", id_text(id))]),
            )
            .unwrap_or_default(),
        );
        assert_eq!(
            one.get("nodes").and_then(Json::as_array).map(<[Json]>::len),
            Some(1)
        );
    }

    #[test]
    fn an_owner_counts_the_bytes_of_its_nodes_and_of_the_owners_below_it() {
        let screen = Owner::new();
        let widget = screen.child();
        let small = screen.run(|| Signal::new(1_u8));
        let big = widget.run(|| Signal::new([0_u64; 64]));
        let graph = graph::inspect();
        let bytes_of = |id: u64| {
            graph
                .nodes
                .iter()
                .find(|n| n.id == id)
                .map_or(0, |n| n.bytes)
        };
        let (small_bytes, big_bytes) = (bytes_of(small.id()), bytes_of(big.id()));
        assert!(
            big_bytes >= small_bytes + 63 * 8,
            "{small_bytes} {big_bytes}"
        );
        let owner_of = |id: u64| {
            graph
                .nodes
                .iter()
                .find(|n| n.id == id)
                .and_then(|n| n.owner)
                .unwrap_or_default()
        };
        let one = parsed(
            &call(
                "inspect_reactive",
                &args(&[
                    ("view", Json::str("owners")),
                    ("id", id_text(owner_of(small.id()))),
                ]),
            )
            .unwrap_or_default(),
        );
        let owner = one.get("owner");
        let field = |name: &str| owner.and_then(|o| o.get(name)).and_then(Json::as_u64);
        assert_eq!(field("bytes"), Some(small_bytes as u64));
        assert_eq!(field("subtree_nodes"), Some(2));
        assert_eq!(
            field("subtree_bytes"),
            Some((small_bytes + big_bytes) as u64)
        );
        drop(widget);
    }

    #[test]
    fn causality_reports_the_chain_and_fails_on_waste_when_asked() {
        let owner = Owner::new();
        owner.run(|| {
            let input = Signal::new(1);
            let clamped = Computed::new(move || input.get().min(10));
            let _effect = Effect::new(move || {
                let _ = clamped.get();
            });
            assert!(call("observe_causality", &args(&[("action", Json::str("stop"))])).is_err());
            let _ = call(
                "observe_causality",
                &args(&[("action", Json::str("start"))]),
            );
            input.set(2);
            let read = parsed(
                &call("observe_causality", &args(&[("action", Json::str("read"))]))
                    .unwrap_or_default(),
            );
            let totals = read.get("totals").cloned().unwrap_or(Json::Null);
            assert_eq!(totals.get("writes").and_then(Json::as_u64), Some(1));
            assert_eq!(totals.get("effect_runs").and_then(Json::as_u64), Some(1));
            let chains = read.get("chains").and_then(Json::as_array).unwrap_or(&[]);
            assert_eq!(chains.len(), 2, "the write ran the computed and the effect");
            // 50 and 60 both clamp to 10: the second run gives an equal value.
            input.set(50);
            input.set(60);
            let failed = call(
                "observe_causality",
                &args(&[
                    ("action", Json::str("stop")),
                    ("expect_no_waste", Json::Bool(true)),
                ]),
            );
            assert!(failed.is_err_and(|e| e.contains("changed nothing")));
            assert_eq!(
                call(
                    "observe_causality",
                    &args(&[("action", Json::str("status"))])
                )
                .ok(),
                Some("{\"recording\":false}".to_owned())
            );
        });
    }

    #[test]
    fn cleanup_verify_names_what_a_screen_left_behind() {
        let _ = call("inspect_cleanup", &args(&[("action", Json::str("mark"))]));
        // A screen that goes away: nothing is left.
        let screen = Owner::new();
        let _state = screen.run(|| Signal::new(0));
        drop(screen);
        let clean = parsed(
            &call(
                "inspect_cleanup",
                &args(&[
                    ("action", Json::str("verify")),
                    ("keep_mark", Json::Bool(true)),
                ]),
            )
            .unwrap_or_default(),
        );
        // Conductors and executors belong to the process: another test may
        // hold one. The graph is this thread's, and it is back where it was.
        let grew = clean.get("grew").and_then(Json::as_array).unwrap_or(&[]);
        assert!(
            !grew.iter().any(|g| g
                .get("what")
                .and_then(Json::as_str)
                .is_some_and(|what| what.contains("structure.rs:"))),
            "{grew:?}"
        );
        // A screen that leaks a signal with no owner.
        let leaked = Signal::new_unscoped(1);
        let dirty = call(
            "inspect_cleanup",
            &args(&[
                ("action", Json::str("verify")),
                ("expect_clean", Json::Bool(true)),
            ]),
        );
        assert!(dirty.is_err_and(|e| e.contains("signal at") && e.contains("structure.rs:")));
        leaked.dispose();
        assert!(call("inspect_cleanup", &args(&[("action", Json::str("verify"))])).is_err());
    }

    #[test]
    fn conductors_show_a_mailbox_that_overflowed() {
        use iron_engine_runtime::conductor::{Conductor, Overflow};
        let (conductor, handle) = Conductor::spawn_inline(0_u64, 2, Overflow::Fail);
        for _ in 0..3 {
            let _ = handle.tell(|n| *n += 1);
        }
        let out = parsed(&call("inspect_conductors", &Json::Null).unwrap_or_default());
        let list = out
            .get("conductors")
            .and_then(Json::as_array)
            .unwrap_or(&[]);
        let mine = list
            .iter()
            .find(|c| {
                c.get("state").and_then(Json::as_str) == Some("u64")
                    && c.get("found_full").and_then(Json::as_u64) == Some(1)
            })
            .cloned()
            .unwrap_or(Json::Null);
        assert_eq!(mine.get("queued").and_then(Json::as_u64), Some(2));
        assert_eq!(mine.get("peak").and_then(Json::as_u64), Some(2));
        let findings = out.get("findings").and_then(Json::as_array).unwrap_or(&[]);
        assert!(findings.iter().any(|f| f
            .as_str()
            .is_some_and(|f| f.contains("was found full 1 time"))));
        assert!(out.get("tasks").is_some() && out.get("cancellation").is_some());
        let only = parsed(
            &call(
                "inspect_conductors",
                &args(&[("view", Json::str("cancellation"))]),
            )
            .unwrap_or_default(),
        );
        assert!(only.get("tasks").is_none() && only.get("cancellation").is_some());
        drop(conductor);
    }

    #[test]
    fn wrong_arguments_are_refused_with_the_choices() {
        for (tool, key) in [
            ("inspect_reactive", "view"),
            ("inspect_conductors", "view"),
            ("observe_causality", "action"),
            ("inspect_cleanup", "action"),
        ] {
            let out = call(tool, &args(&[(key, Json::str("nonsense"))]));
            assert!(out.is_err(), "{tool} accepted a wrong {key}");
        }
    }
}
