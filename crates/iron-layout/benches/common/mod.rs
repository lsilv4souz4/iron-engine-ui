//! What the engine comparisons share: the trees, the scenarios, the timing
//! loop and the table. `vs_taffy.rs` runs it against Taffy; the standalone
//! package in `vs_yoga/` adds Yoga.
//!
//! Each scenario builds the same tree in every engine, checks that all give
//! the root the same size (so they do the same work), and prints the median
//! of several runs. The engines take turns inside each run, so a busy
//! moment of the machine falls on all of them.

use std::time::{Duration, Instant};

use iron_layout as il;
use taffy::prelude as tf;
use taffy::TaffyTree;

const RUNS: usize = 101;

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times.get(times.len() / 2).copied().unwrap_or_default()
}

/// Words of a measured text: `chars` per word, 10 pt per glyph (Ahem), one
/// space between words, 10 pt lines.
pub fn text_size(
    words: usize,
    chars: usize,
    known_w: Option<f32>,
    available_w: Option<f32>,
    min: bool,
) -> (f32, f32) {
    let word = chars as f32 * 10.0;
    let max_content = words as f32 * word + words.saturating_sub(1) as f32 * 10.0;
    let width = known_w.unwrap_or(if min {
        word
    } else {
        available_w.map_or(max_content, |a| max_content.min(a.max(word)))
    });
    let per_line = (((width + 10.0) / (word + 10.0)).floor() as usize).max(1);
    let lines = words.div_ceil(per_line).max(1);
    (width, lines as f32 * 10.0)
}

// ---- trees ------------------------------------------------------------------

/// What one node is, built the same way in both engines.
#[derive(Clone)]
pub enum Node {
    /// A flex row or column with children.
    Flex {
        column: bool,
        wrap: bool,
        gap: f32,
        padding: f32,
        children: Vec<Node>,
    },
    /// A grid with `columns` repeated tracks of `1fr` or `auto`.
    Grid {
        columns: usize,
        fr: bool,
        gap: f32,
        children: Vec<Node>,
    },
    /// A fixed box that grows by `grow`.
    Leaf { width: f32, height: f32, grow: f32 },
    /// A measured text.
    Text { words: usize, chars: usize },
}

fn count(node: &Node) -> usize {
    match node {
        Node::Flex { children, .. } | Node::Grid { children, .. } => {
            1 + children.iter().map(count).sum::<usize>()
        }
        _ => 1,
    }
}

fn build_iron(tree: &mut il::LayoutTree, node: &Node, out: &mut Vec<il::NodeId>) -> il::NodeId {
    let mut style = il::Style::default();
    let id = match node {
        Node::Flex {
            column,
            wrap,
            gap,
            padding,
            children,
        } => {
            if *column {
                style.flex_direction = il::FlexDirection::Column;
            }
            if *wrap {
                style.flex_wrap = il::FlexWrap::Wrap;
            }
            style.gap = il::Gap {
                row: il::Length::Points(*gap),
                column: il::Length::Points(*gap),
            };
            style
                .padding
                .set(il::Edge::All, il::Length::Points(*padding));
            let kids: Vec<il::NodeId> = children.iter().map(|c| build_iron(tree, c, out)).collect();
            let id = tree.new_node(style);
            let _ = tree.set_children(id, &kids);
            id
        }
        Node::Grid {
            columns,
            fr,
            gap,
            children,
        } => {
            style.display = il::Display::Grid;
            style.gap = il::Gap {
                row: il::Length::Points(*gap),
                column: il::Length::Points(*gap),
            };
            let kids: Vec<il::NodeId> = children.iter().map(|c| build_iron(tree, c, out)).collect();
            let id = tree.new_node(style);
            let track = if *fr {
                il::TrackSize::fr(1.0)
            } else {
                il::TrackSize::auto()
            };
            let _ = tree.set_grid_template(
                id,
                Some(il::GridTemplate {
                    columns: vec![il::TrackListItem::Repeat(
                        il::Repetition::Count(*columns as u16),
                        vec![il::TrackListItem::Track(track)],
                    )],
                    ..il::GridTemplate::default()
                }),
            );
            let _ = tree.set_children(id, &kids);
            id
        }
        Node::Leaf {
            width,
            height,
            grow,
        } => {
            style.size = il::Size::new(il::Length::Points(*width), il::Length::Points(*height));
            style.flex_grow = *grow;
            tree.new_node(style)
        }
        Node::Text { words, chars } => {
            let id = tree.new_node(style);
            let (words, chars) = (*words, *chars);
            let _ = tree.set_measure(
                id,
                Some(Box::new(move |known, available| {
                    let (w, h) = text_size(
                        words,
                        chars,
                        known.width,
                        match available.width {
                            il::AvailableSpace::Definite(a) => Some(a),
                            _ => None,
                        },
                        available.width == il::AvailableSpace::MinContent,
                    );
                    il::Size::new(w, known.height.unwrap_or(h))
                })),
            );
            // A text is as wide whatever height it is given.
            let _ = tree.set_measure_ignores_height(id, true);
            id
        }
    };
    out.push(id);
    id
}

/// Taffy's per-node context: the text, when the node is one.
type TextContext = Option<(usize, usize)>;

fn build_taffy(
    tree: &mut TaffyTree<TextContext>,
    node: &Node,
    out: &mut Vec<tf::NodeId>,
) -> tf::NodeId {
    let mut style = tf::Style {
        display: tf::Display::Flex,
        ..tf::Style::default()
    };
    let id = match node {
        Node::Flex {
            column,
            wrap,
            gap,
            padding,
            children,
        } => {
            if *column {
                style.flex_direction = tf::FlexDirection::Column;
            }
            if *wrap {
                style.flex_wrap = tf::FlexWrap::Wrap;
            }
            style.gap = tf::Size {
                width: tf::length(*gap),
                height: tf::length(*gap),
            };
            style.padding = tf::Rect {
                left: tf::length(*padding),
                right: tf::length(*padding),
                top: tf::length(*padding),
                bottom: tf::length(*padding),
            };
            let kids: Vec<tf::NodeId> =
                children.iter().map(|c| build_taffy(tree, c, out)).collect();
            tree.new_with_children(style, &kids)
                .unwrap_or_else(|_| tf::NodeId::from(0u64))
        }
        Node::Grid {
            columns,
            fr,
            gap,
            children,
        } => {
            style.display = tf::Display::Grid;
            style.gap = tf::Size {
                width: tf::length(*gap),
                height: tf::length(*gap),
            };
            let track: tf::TrackSizingFunction = if *fr { tf::fr(1.0) } else { tf::auto() };
            style.grid_template_columns = vec![tf::repeat(*columns as u16, vec![track])];
            let kids: Vec<tf::NodeId> =
                children.iter().map(|c| build_taffy(tree, c, out)).collect();
            tree.new_with_children(style, &kids)
                .unwrap_or_else(|_| tf::NodeId::from(0u64))
        }
        Node::Leaf {
            width,
            height,
            grow,
        } => {
            style.size = tf::Size {
                width: tf::length(*width),
                height: tf::length(*height),
            };
            style.flex_grow = *grow;
            tree.new_leaf(style)
                .unwrap_or_else(|_| tf::NodeId::from(0u64))
        }
        Node::Text { words, chars } => tree
            .new_leaf_with_context(style, Some((*words, *chars)))
            .unwrap_or_else(|_| tf::NodeId::from(0u64)),
    };
    out.push(id);
    id
}

fn taffy_measure(
    input: taffy::LayoutInput,
    _node: tf::NodeId,
    context: Option<&mut TextContext>,
    _style: &tf::Style,
) -> taffy::LayoutOutput {
    let Some(Some((words, chars))) = context.map(|c| *c) else {
        return taffy::LayoutOutput::from_outer_size(tf::Size {
            width: input.known_dimensions.width.unwrap_or(0.0),
            height: input.known_dimensions.height.unwrap_or(0.0),
        });
    };
    let (w, h) = text_size(
        words,
        chars,
        input.known_dimensions.width,
        input.available_space.width.into_option(),
        input.available_space.width == tf::AvailableSpace::MinContent,
    );
    taffy::LayoutOutput::from_outer_size(tf::Size {
        width: w,
        height: input.known_dimensions.height.unwrap_or(h),
    })
}

// ---- scenarios ----------------------------------------------------------------

/// What a scenario times after the tree is built.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Work {
    /// The first layout of a new tree.
    Cold,
    /// One leaf changes size, then the tree is laid out again.
    OneChange,
    /// Nothing changed since the last layout.
    Unchanged,
    /// The root gets another width (a window resized), then the tree is
    /// laid out again.
    Resize,
}

/// One scenario: a tree, the width of its root and what is timed.
pub struct Case {
    pub name: &'static str,
    pub root: Node,
    pub width: f32,
    pub work: Work,
}

/// One timed run of one engine.
pub struct Outcome {
    pub time: Duration,
    /// The box of every node (x, y, width, height; children before their
    /// parent, the same order in every engine). Only filled on the first
    /// run of a case; empty afterwards.
    pub boxes: Vec<[f32; 4]>,
}

/// An engine under comparison.
pub struct Engine {
    /// The column title.
    pub name: &'static str,
    /// The name in the ratio column: "Iron / {short}".
    pub short: &'static str,
    /// Builds the tree of the case, does the untimed part and times the
    /// rest; `None` when the engine cannot lay the tree out (Yoga has no
    /// grid). `first` is true on the first run of a case.
    pub run: fn(case: &Case, first: bool) -> Option<Outcome>,
    /// Builds the tree of the case without laying it out, and hands it
    /// back alive: what creating and linking the nodes costs.
    pub build: fn(case: &Case) -> Option<Box<dyn std::any::Any>>,
    /// Builds the tree of the case, lays it out and hands it back alive,
    /// for the memory report (only `vs_yoga` has one).
    #[allow(dead_code)]
    pub hold: fn(case: &Case) -> Option<Box<dyn std::any::Any>>,
}

/// The width the changed leaf gets in the "one changes" scenarios. The
/// same in every run: a width that followed the run number made each run
/// do different work, and the median moved with the number of runs.
pub const CHANGED_WIDTH: f32 = 29.0;

/// The share of its width the root keeps in the "resized" scenarios.
pub const RESIZED: f32 = 0.75;

fn iron_room(width: f32) -> il::Size<il::AvailableSpace> {
    il::Size::new(
        il::AvailableSpace::Definite(width),
        il::AvailableSpace::MaxContent,
    )
}

fn iron_set_width(tree: &mut il::LayoutTree, id: il::NodeId, width: f32) {
    if let Ok(mut style) = tree.style(id) {
        style.size.width = il::Length::Points(width);
        let _ = tree.set_style(id, style);
    }
}

/// The tree of a case in iron-layout: the tree, its root and every node.
fn iron_tree(case: &Case) -> (il::LayoutTree, il::NodeId, Vec<il::NodeId>) {
    let mut tree = il::LayoutTree::new();
    let mut ids = Vec::new();
    let root = build_iron(&mut tree, &case.root, &mut ids);
    // Every root gets the width: the engines differ on how an auto root fits.
    iron_set_width(&mut tree, root, case.width);
    (tree, root, ids)
}

fn run_iron(case: &Case, first: bool) -> Option<Outcome> {
    let (mut width, work) = (case.width, case.work);
    let (mut tree, root, ids) = iron_tree(case);
    if work != Work::Cold {
        let _ = tree.compute_layout(root, iron_room(width));
    }
    // The leaf that changes: in the middle of the tree.
    let changed = ids.get(ids.len() / 2).copied();
    let start = Instant::now();
    match work {
        Work::OneChange => {
            if let Some(leaf) = changed {
                iron_set_width(&mut tree, leaf, CHANGED_WIDTH);
            }
        }
        Work::Resize => {
            width *= RESIZED;
            iron_set_width(&mut tree, root, width);
        }
        Work::Cold | Work::Unchanged => {}
    }
    let _ = tree.compute_layout(root, iron_room(width));
    let time = start.elapsed();
    if first && std::env::var_os("IRON_STATS").is_some() {
        println!("  {}: {:?}", case.name, tree.stats());
    }
    let boxes = if first {
        ids.iter()
            .filter_map(|id| tree.layout(*id).ok())
            .map(|l| [l.x, l.y, l.width, l.height])
            .collect()
    } else {
        Vec::new()
    };
    Some(Outcome { time, boxes })
}

fn build_only_iron(case: &Case) -> Option<Box<dyn std::any::Any>> {
    Some(Box::new(iron_tree(case)))
}

fn hold_iron(case: &Case) -> Option<Box<dyn std::any::Any>> {
    let (mut tree, root, ids) = iron_tree(case);
    tree.compute_layout(root, iron_room(case.width)).ok()?;
    Some(Box::new((tree, ids)))
}

fn taffy_room(width: f32) -> tf::Size<tf::AvailableSpace> {
    tf::Size {
        width: tf::AvailableSpace::Definite(width),
        height: tf::AvailableSpace::MaxContent,
    }
}

fn taffy_set_width(tree: &mut TaffyTree<TextContext>, id: tf::NodeId, width: f32) {
    if let Ok(mut style) = tree.style(id).cloned() {
        style.size.width = tf::length(width);
        let _ = tree.set_style(id, style);
    }
}

fn taffy_tree(case: &Case) -> (TaffyTree<TextContext>, tf::NodeId, Vec<tf::NodeId>) {
    let mut tree: TaffyTree<TextContext> = TaffyTree::new();
    let mut ids = Vec::new();
    let root = build_taffy(&mut tree, &case.root, &mut ids);
    taffy_set_width(&mut tree, root, case.width);
    (tree, root, ids)
}

fn run_taffy(case: &Case, first: bool) -> Option<Outcome> {
    let (mut width, work) = (case.width, case.work);
    let (mut tree, root, ids) = taffy_tree(case);
    if work != Work::Cold {
        let _ = tree.compute_layout_with_measure(root, taffy_room(width), taffy_measure);
    }
    let changed = ids.get(ids.len() / 2).copied();
    let start = Instant::now();
    match work {
        Work::OneChange => {
            if let Some(leaf) = changed {
                taffy_set_width(&mut tree, leaf, CHANGED_WIDTH);
            }
        }
        Work::Resize => {
            width *= RESIZED;
            taffy_set_width(&mut tree, root, width);
        }
        Work::Cold | Work::Unchanged => {}
    }
    let _ = tree.compute_layout_with_measure(root, taffy_room(width), taffy_measure);
    let time = start.elapsed();
    let boxes = if first {
        ids.iter()
            .filter_map(|id| tree.layout(*id).ok())
            .map(|l| [l.location.x, l.location.y, l.size.width, l.size.height])
            .collect()
    } else {
        Vec::new()
    };
    Some(Outcome { time, boxes })
}

fn build_only_taffy(case: &Case) -> Option<Box<dyn std::any::Any>> {
    Some(Box::new(taffy_tree(case)))
}

fn hold_taffy(case: &Case) -> Option<Box<dyn std::any::Any>> {
    let (mut tree, root, ids) = taffy_tree(case);
    tree.compute_layout_with_measure(root, taffy_room(case.width), taffy_measure)
        .ok()?;
    Some(Box::new((tree, ids)))
}

/// iron-layout: always the first engine, the one the ratios are about.
pub fn iron() -> Engine {
    Engine {
        name: "iron-layout",
        short: "Iron",
        run: run_iron,
        build: build_only_iron,
        hold: hold_iron,
    }
}

pub fn taffy() -> Engine {
    Engine {
        name: "Taffy 0.15",
        short: "Taffy",
        run: run_taffy,
        build: build_only_taffy,
        hold: hold_taffy,
    }
}

fn leaf(i: usize) -> Node {
    Node::Leaf {
        width: 20.0 + (i % 7) as f32 * 5.0,
        height: 10.0 + (i % 5) as f32 * 4.0,
        grow: (i % 3) as f32,
    }
}

fn text(i: usize) -> Node {
    Node::Text {
        words: 3 + i % 9,
        chars: 2 + i % 6,
    }
}

/// A page-like tree: `sections` columns of `rows` wrapping rows of
/// `per_row` items.
fn page(sections: usize, rows: usize, per_row: usize, item: fn(usize) -> Node) -> Node {
    let mut n = 0;
    Node::Flex {
        column: true,
        wrap: false,
        gap: 8.0,
        padding: 16.0,
        children: (0..sections)
            .map(|_| Node::Flex {
                column: true,
                wrap: false,
                gap: 4.0,
                padding: 8.0,
                children: (0..rows)
                    .map(|_| Node::Flex {
                        column: false,
                        wrap: true,
                        gap: 4.0,
                        padding: 2.0,
                        children: (0..per_row)
                            .map(|_| {
                                n += 1;
                                item(n)
                            })
                            .collect(),
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// A widget-like tree: containers of three children nested `depth` levels,
/// rows and columns alternating, boxes and texts at the leaves. Many small
/// containers, where the page-like tree has few large ones.
fn nested(depth: usize, n: &mut usize) -> Node {
    if depth == 0 {
        *n += 1;
        return if (*n).is_multiple_of(2) {
            leaf(*n)
        } else {
            text(*n)
        };
    }
    Node::Flex {
        column: depth.is_multiple_of(2),
        wrap: false,
        gap: 4.0,
        padding: 4.0,
        children: (0..3).map(|_| nested(depth - 1, n)).collect(),
    }
}

fn grid(cells: usize, columns: usize, fr: bool) -> Node {
    Node::Grid {
        columns,
        fr,
        gap: 4.0,
        children: (0..cells).map(text).collect(),
    }
}

/// A list screen: `rows` rows of an icon, a title over a subtitle, and a
/// trailing box.
fn list(rows: usize) -> Node {
    let fixed = |width, height| Node::Leaf {
        width,
        height,
        grow: 0.0,
    };
    Node::Flex {
        column: true,
        wrap: false,
        gap: 0.0,
        padding: 8.0,
        children: (0..rows)
            .map(|i| Node::Flex {
                column: false,
                wrap: false,
                gap: 12.0,
                padding: 8.0,
                children: vec![
                    fixed(24.0, 24.0),
                    Node::Flex {
                        column: true,
                        wrap: false,
                        gap: 2.0,
                        padding: 0.0,
                        children: vec![text(i), text(i + 3)],
                    },
                    fixed(40.0, 20.0),
                ],
            })
            .collect(),
    }
}

/// One container inside another, `depth` levels, rows and columns
/// alternating, with a text at the bottom: the worst case for an engine
/// that asks each level more than once.
fn chain(depth: usize) -> Node {
    (0..depth).fold(text(5), |inner, level| Node::Flex {
        column: level.is_multiple_of(2),
        wrap: false,
        gap: 0.0,
        padding: 1.0,
        children: vec![inner],
    })
}

/// The scenarios, in the order of the table.
pub fn cases() -> Vec<Case> {
    let case = |name, root, width, work| Case {
        name,
        root,
        width,
        work,
    };
    vec![
        case(
            "flex, 10k boxes, first layout",
            page(10, 20, 50, leaf),
            1200.0,
            Work::Cold,
        ),
        case(
            "flex, 2k texts, first layout",
            page(4, 10, 50, text),
            1200.0,
            Work::Cold,
        ),
        case(
            "flex, 10k boxes, one box changes",
            page(10, 20, 50, leaf),
            1200.0,
            Work::OneChange,
        ),
        case(
            "flex, 10k boxes, nothing changes",
            page(10, 20, 50, leaf),
            1200.0,
            Work::Unchanged,
        ),
        case(
            "flex, 3k nested widgets, first layout",
            nested(7, &mut 0),
            1200.0,
            Work::Cold,
        ),
        case(
            "flex, 3k nested widgets, one leaf changes",
            nested(7, &mut 0),
            1200.0,
            Work::OneChange,
        ),
        case(
            "grid 1fr, 2k texts, first layout",
            grid(2000, 20, true),
            1600.0,
            Work::Cold,
        ),
        case(
            "grid auto, 2k texts, first layout",
            grid(2000, 20, false),
            1600.0,
            Work::Cold,
        ),
        case(
            "grid auto, 2k texts, one text changes",
            grid(2000, 20, false),
            1600.0,
            Work::OneChange,
        ),
        // The window resized, a list screen and a deep chain.
        case(
            "flex, 10k boxes, window resized",
            page(10, 20, 50, leaf),
            1200.0,
            Work::Resize,
        ),
        case(
            "flex, 2k texts, window resized",
            page(4, 10, 50, text),
            1200.0,
            Work::Resize,
        ),
        case(
            "flex, 3k nested widgets, window resized",
            nested(7, &mut 0),
            1200.0,
            Work::Resize,
        ),
        case(
            "grid auto, 2k texts, window resized",
            grid(2000, 20, false),
            1600.0,
            Work::Resize,
        ),
        case(
            "flex, list of 2k rows, first layout",
            list(2000),
            400.0,
            Work::Cold,
        ),
        case(
            "flex, list of 2k rows, window resized",
            list(2000),
            400.0,
            Work::Resize,
        ),
        case(
            "flex, chain 100 deep, first layout",
            chain(100),
            1200.0,
            Work::Cold,
        ),
    ]
}

/// How many boxes of `other` are more than one point away from `iron`'s.
/// One point is what two ways of rounding the same layout can differ by.
fn differing(iron: &[[f32; 4]], other: &[[f32; 4]]) -> usize {
    let far = |a: &[f32; 4], b: &[f32; 4]| a.iter().zip(b).any(|(x, y)| (x - y).abs() > 1.01);
    iron.iter().zip(other).filter(|(a, b)| far(a, b)).count() + iron.len().abs_diff(other.len())
}

/// Runs every case in every engine and prints two tables: the times (one
/// column per engine, then the ratio of the first engine to each of the
/// others) and how many nodes each other engine places differently.
pub fn report(engines: &[Engine]) {
    let mut rows = Vec::new();
    for case in cases() {
        let mut times: Vec<Vec<Duration>> = engines.iter().map(|_| Vec::new()).collect();
        let mut boxes: Vec<Option<Vec<[f32; 4]>>> = engines.iter().map(|_| None).collect();
        for run in 0..RUNS {
            for ((engine, times), boxes) in engines.iter().zip(&mut times).zip(&mut boxes) {
                if let Some(outcome) = (engine.run)(&case, run == 0) {
                    times.push(outcome.time);
                    if run == 0 {
                        *boxes = Some(outcome.boxes);
                    }
                }
            }
        }
        let iron = boxes.first().cloned().flatten().unwrap_or_default();
        if std::env::var_os("IRON_DIFF").is_some() {
            // The first few nodes each engine places differently.
            for (engine, other) in engines.iter().zip(&boxes).skip(1) {
                let Some(other) = other else { continue };
                let far = iron
                    .iter()
                    .zip(other)
                    .enumerate()
                    .filter(|(_, (a, b))| differing(&[**a], &[**b]) > 0);
                for (index, (a, b)) in far.take(4) {
                    println!(
                        "  {}: node {index}: iron {a:?}, {} {b:?}",
                        case.name, engine.short
                    );
                }
            }
        }
        let differ: Vec<Option<usize>> = boxes
            .iter()
            .skip(1)
            .map(|other| other.as_ref().map(|other| differing(&iron, other)))
            .collect();
        let medians: Vec<Option<Duration>> = times
            .into_iter()
            .map(|t| (!t.is_empty()).then(|| median(t)))
            .collect();
        rows.push((case.name, count(&case.root), medians, differ));
    }

    let mut header = String::from("\n| Scenario | Nodes |");
    let mut rule = String::from("| --- | ---: |");
    for engine in engines {
        header.push_str(&format!(" {} |", engine.name));
        rule.push_str(" ---: |");
    }
    for engine in engines.iter().skip(1) {
        header.push_str(&format!(" Iron / {} |", engine.short));
        rule.push_str(" ---: |");
    }
    println!("{header}\n{rule}");
    for (name, nodes, medians, _) in &rows {
        let mut row = format!("| {name} | {nodes} |");
        for median in medians {
            match median {
                Some(time) => row.push_str(&format!(" {:.3} ms |", time.as_secs_f64() * 1e3)),
                None => row.push_str(" — |"),
            }
        }
        let iron = medians.first().copied().flatten();
        for other in medians.iter().skip(1) {
            match (iron, other) {
                // Under a microsecond there is no ratio to speak of.
                (Some(iron), Some(other)) if other.as_secs_f64() < 1e-6 && iron <= *other => {
                    row.push_str(" — |")
                }
                (Some(iron), Some(other)) => row.push_str(&format!(
                    " {:.2} |",
                    iron.as_secs_f64() / other.as_secs_f64().max(1e-12)
                )),
                _ => row.push_str(" — |"),
            }
        }
        println!("{row}");
    }

    // The same layout? Nodes whose box is more than one point away from
    // iron-layout's, after the timed layout of the first run (a difference
    // of one point is rounding).
    let mut header = String::from(
        "\nNodes placed more than one point away from iron-layout's:\n\n| Scenario | Nodes |",
    );
    let mut rule = String::from("| --- | ---: |");
    for engine in engines.iter().skip(1) {
        header.push_str(&format!(" {} |", engine.short));
        rule.push_str(" ---: |");
    }
    println!("{header}\n{rule}");
    for (name, nodes, _, differ) in &rows {
        let mut row = format!("| {name} | {nodes} |");
        for count in differ {
            match count {
                Some(count) => row.push_str(&format!(" {count} |")),
                None => row.push_str(" — |"),
            }
        }
        println!("{row}");
    }
    build_report(engines);
}

/// The trees of the scenarios, once each: the first-layout cases.
fn trees() -> Vec<(&'static str, Case)> {
    let mut seen: Vec<(&'static str, Case)> = Vec::new();
    for case in cases() {
        let tree = case
            .name
            .rsplit_once(", ")
            .map_or(case.name, |(tree, _)| tree);
        if case.work == Work::Cold && !seen.iter().any(|(name, _)| *name == tree) {
            seen.push((tree, case));
        }
    }
    seen
}

/// Prints what creating and linking the nodes of each tree costs, without
/// any layout: the median of the runs, the engines taking turns. Dropping
/// the tree is not timed.
fn build_report(engines: &[Engine]) {
    let mut header = String::from(
        "
Building the tree (no layout):

| Tree | Nodes |",
    );
    let mut rule = String::from("| --- | ---: |");
    for engine in engines {
        header.push_str(&format!(" {} |", engine.name));
        rule.push_str(" ---: |");
    }
    for engine in engines.iter().skip(1) {
        header.push_str(&format!(" Iron / {} |", engine.short));
        rule.push_str(" ---: |");
    }
    println!(
        "{header}
{rule}"
    );
    for (tree, case) in trees() {
        let mut times: Vec<Vec<Duration>> = engines.iter().map(|_| Vec::new()).collect();
        for _ in 0..RUNS {
            for (engine, times) in engines.iter().zip(&mut times) {
                let start = Instant::now();
                let built = (engine.build)(&case);
                let time = start.elapsed();
                if built.is_some() {
                    times.push(time);
                }
                drop(built);
            }
        }
        let medians: Vec<Option<Duration>> = times
            .into_iter()
            .map(|t| (!t.is_empty()).then(|| median(t)))
            .collect();
        let mut row = format!("| {tree} | {} |", count(&case.root));
        for median in &medians {
            match median {
                Some(time) => row.push_str(&format!(" {:.3} ms |", time.as_secs_f64() * 1e3)),
                None => row.push_str(" — |"),
            }
        }
        let iron = medians.first().copied().flatten();
        for other in medians.iter().skip(1) {
            match (iron, other) {
                (Some(iron), Some(other)) => row.push_str(&format!(
                    " {:.2} |",
                    iron.as_secs_f64() / other.as_secs_f64().max(1e-12)
                )),
                _ => row.push_str(" — |"),
            }
        }
        println!("{row}");
    }
}

/// Prints what each engine keeps allocated for a laid-out tree, and the
/// most it had allocated while building and laying it out. `live` gives
/// the bytes allocated now; `peak` the most since `reset_peak`.
#[allow(dead_code)]
pub fn memory_report(
    engines: &[Engine],
    live: fn() -> usize,
    peak: fn() -> usize,
    reset_peak: fn(),
) {
    let mut header = String::from("\nMemory (kept after the first layout / peak while building and laying out):\n\n| Scenario | Nodes |");
    let mut rule = String::from("| --- | ---: |");
    for engine in engines {
        header.push_str(&format!(" {} |", engine.name));
        rule.push_str(" ---: |");
    }
    for engine in engines {
        header.push_str(&format!(" {} bytes/node |", engine.short));
        rule.push_str(" ---: |");
    }
    println!("{header}\n{rule}");
    for (tree, case) in trees() {
        let nodes = count(&case.root);
        let mut row = format!("| {tree} | {nodes} |");
        let mut per_node = String::new();
        for engine in engines {
            let before = live();
            reset_peak();
            let held = (engine.hold)(&case);
            let (kept, most) = (live().saturating_sub(before), peak().saturating_sub(before));
            match held {
                Some(held) => {
                    row.push_str(&format!(
                        " {:.0} / {:.0} KB |",
                        kept as f64 / 1024.0,
                        most as f64 / 1024.0
                    ));
                    per_node.push_str(&format!(" {} |", kept / nodes.max(1)));
                    drop(held);
                }
                None => {
                    row.push_str(" — |");
                    per_node.push_str(" — |");
                }
            }
        }
        println!("{row}{per_node}");
    }
}
