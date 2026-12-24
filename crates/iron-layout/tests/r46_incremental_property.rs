//! Incremental layout gives what a layout from scratch gives.
//!
//! The cache keeps a layout fast, and a wrong reuse is silent: the screen is
//! laid out, only not as it should be. This test generates trees (flex rows
//! and columns, wrapping or not, grids, boxes and measured texts), changes
//! them step by step (styles, texts, children, the available width, the
//! direction) and, after every step, compares the tree that was laid out
//! all along with a fresh tree built from the same description.
//!
//! The generator is seeded: a failure prints the seed and the step.
// The helpers index arenas this file builds itself; an index out of range
// is a bug of the test and should stop it.
#![allow(clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_layout::{
    AlignItems, AvailableSpace, Direction, Display, Edge, FlexDirection, FlexWrap, Gap,
    GridTemplate, JustifyContent, LayoutError, LayoutTree, Length, NodeId, PositionType, Size,
    Style, TrackListItem, TrackSize,
};

/// xorshift64*: small, seeded, the same sequence everywhere.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    fn pick<T: Copy>(&mut self, options: &[T]) -> T {
        options[self.below(options.len())]
    }
}

/// Survey only: `IRON_LAYOUT_WITHOUT=baseline,percent,...` leaves features
/// out of the generated styles, to see which ones a difference needs.
fn without(feature: &str) -> bool {
    std::env::var("IRON_LAYOUT_WITHOUT")
        .map(|list| list.split(',').any(|f| f == feature))
        .unwrap_or(false)
}

/// Removes from `style` the features the survey leaves out.
fn filtered(mut style: Style) -> Style {
    if without("percent") {
        let fix = |l: Length| {
            if matches!(l, Length::Percent(_)) {
                Length::Auto
            } else {
                l
            }
        };
        style.size = Size::new(fix(style.size.width), fix(style.size.height));
    }
    if without("baseline") && style.align_items == AlignItems::Baseline {
        style.align_items = AlignItems::FlexStart;
    }
    if without("aspect") {
        style.aspect_ratio = None;
    }
    if without("wrap") {
        style.flex_wrap = FlexWrap::NoWrap;
    }
    if without("absolute") {
        style.position_type = PositionType::Static;
    }
    if without("minmax") {
        style.min_size.width = Length::Auto;
        style.max_size.width = Length::Auto;
    }
    if without("basis") {
        style.flex_basis = Length::Auto;
    }
    if without("none") && style.display == Display::None {
        style.display = Display::Flex;
    }
    if without("reverse") {
        style.flex_direction = match style.flex_direction {
            FlexDirection::RowReverse => FlexDirection::Row,
            FlexDirection::ColumnReverse => FlexDirection::Column,
            other => other,
        };
    }
    style
}

/// One node of the description both trees are built from.
#[derive(Clone)]
struct Desc {
    style: Style,
    /// A measured text of this many characters (10 pt each, 10 pt lines).
    text: Option<usize>,
    /// A grid of this many columns, `1fr` each or `auto` each.
    grid: Option<(usize, bool)>,
    children: Vec<usize>,
}

fn length(rng: &mut Rng) -> Length {
    match rng.below(10) {
        0..=5 => Length::Auto,
        6..=8 => Length::Points(10.0 + rng.below(20) as f32 * 10.0),
        _ => Length::Percent(rng.pick(&[25.0, 50.0, 100.0])),
    }
}

fn leaf_style(rng: &mut Rng) -> Style {
    let mut style = Style {
        size: Size::new(length(rng), length(rng)),
        flex_grow: rng.pick(&[0.0, 0.0, 1.0, 2.0]),
        flex_shrink: rng.pick(&[1.0, 1.0, 0.0]),
        ..Style::default()
    };
    if rng.chance(15) {
        style.flex_basis = Length::Points(rng.below(8) as f32 * 10.0);
    }
    if rng.chance(15) {
        style.min_size.width = Length::Points(rng.below(6) as f32 * 10.0);
    }
    if rng.chance(15) {
        style.max_size.width = Length::Points(40.0 + rng.below(12) as f32 * 10.0);
    }
    if rng.chance(20) {
        style
            .margin
            .set(Edge::All, Length::Points(rng.below(4) as f32 * 2.0));
    }
    if rng.chance(8) {
        style.aspect_ratio = Some(rng.pick(&[0.5, 1.0, 2.0]));
    }
    if rng.chance(5) {
        style.display = Display::None;
    }
    if rng.chance(6) {
        style.position_type = PositionType::Absolute;
        style.inset.set(Edge::Left, Length::Points(5.0));
        style.inset.set(Edge::Top, Length::Points(5.0));
    }
    style
}

fn container_style(rng: &mut Rng, grid: bool) -> Style {
    let mut style = leaf_style(rng);
    style.display = if grid {
        Display::Grid
    } else if rng.chance(6) {
        // No box: its children are its parent's.
        Display::Contents
    } else {
        Display::Flex
    };
    style.position_type = PositionType::Static;
    style.aspect_ratio = None;
    style.flex_direction = rng.pick(&[
        FlexDirection::Row,
        FlexDirection::Row,
        FlexDirection::Column,
        FlexDirection::Column,
        FlexDirection::RowReverse,
        FlexDirection::ColumnReverse,
    ]);
    style.flex_wrap = rng.pick(&[FlexWrap::NoWrap, FlexWrap::NoWrap, FlexWrap::Wrap]);
    style.justify_content = rng.pick(&[
        JustifyContent::FlexStart,
        JustifyContent::Center,
        JustifyContent::FlexEnd,
        JustifyContent::SpaceBetween,
    ]);
    style.align_items = rng.pick(&[
        AlignItems::Stretch,
        AlignItems::Stretch,
        AlignItems::FlexStart,
        AlignItems::Center,
        AlignItems::FlexEnd,
        AlignItems::Baseline,
    ]);
    let gap = rng.below(4) as f32 * 4.0;
    style.gap = Gap {
        row: Length::Points(gap),
        column: Length::Points(gap),
    };
    style
        .padding
        .set(Edge::All, Length::Points(rng.below(4) as f32 * 4.0));
    style
}

fn generate(rng: &mut Rng, nodes: &mut Vec<Desc>, depth: usize) -> usize {
    let index = nodes.len();
    if depth == 0 || rng.chance(25) {
        let text = rng.chance(50).then(|| 1 + rng.below(40));
        let mut style = leaf_style(rng);
        if text.is_some() {
            // A text is sized by its content.
            style.size = Size::new(Length::Auto, Length::Auto);
            style.aspect_ratio = None;
        }
        nodes.push(Desc {
            style,
            text,
            grid: None,
            children: Vec::new(),
        });
        return index;
    }
    let grid = rng.chance(20).then(|| (1 + rng.below(4), rng.chance(50)));
    nodes.push(Desc {
        style: container_style(rng, grid.is_some()),
        text: None,
        grid,
        children: Vec::new(),
    });
    let count = 1 + rng.below(4);
    let children: Vec<usize> = (0..count)
        .map(|_| generate(rng, nodes, depth - 1))
        .collect();
    if let Some(node) = nodes.get_mut(index) {
        node.children = children;
    }
    index
}

thread_local! {
    static LOG: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn measure(chars: usize) -> iron_layout::MeasureFn {
    Box::new(move |known, available| {
        LOG.with(|l| {
            l.borrow_mut().push(format!(
                "chars {chars}: known {known:?} available {available:?}"
            ))
        });
        let full = chars as f32 * 10.0;
        let width = known.width.unwrap_or(match available.width {
            AvailableSpace::Definite(room) => full.min(room.max(10.0)),
            AvailableSpace::MaxContent => full,
            AvailableSpace::MinContent => 10.0,
        });
        let lines = (full / width.max(10.0)).ceil().max(1.0);
        Size::new(width, known.height.unwrap_or(lines * 10.0))
    })
}

fn template(columns: usize, fr: bool) -> GridTemplate {
    let track = if fr {
        TrackSize::fr(1.0)
    } else {
        TrackSize::auto()
    };
    GridTemplate {
        columns: vec![TrackListItem::Track(track); columns],
        ..GridTemplate::default()
    }
}

/// Makes the tree node of one description node (children are set apart).
fn make(tree: &mut LayoutTree, desc: &Desc) -> Result<NodeId, LayoutError> {
    let id = tree.new_node(filtered(desc.style));
    if let Some(chars) = desc.text {
        tree.set_measure(id, Some(measure(chars)))?;
        // A text is as wide whatever its height, which lets the
        // layout take answers from other questions. With the cache off it
        // does not, so these comparisons check that too.
        tree.set_measure_ignores_height(id, true)?;
    }
    if let Some((columns, fr)) = desc.grid {
        tree.set_grid_template(id, Some(template(columns, fr)))?;
    }
    Ok(id)
}

fn build(nodes: &[Desc]) -> Result<(LayoutTree, Vec<NodeId>), LayoutError> {
    let mut tree = LayoutTree::new();
    let mut ids = Vec::with_capacity(nodes.len());
    for desc in nodes {
        ids.push(make(&mut tree, desc)?);
    }
    for (index, desc) in nodes.iter().enumerate() {
        let children: Vec<NodeId> = desc.children.iter().map(|c| ids[*c]).collect();
        tree.set_children(ids[index], &children)?;
    }
    Ok((tree, ids))
}

/// The nodes reachable from the root, in description order.
fn reachable(nodes: &[Desc]) -> Vec<usize> {
    let mut seen = vec![false; nodes.len()];
    let mut stack = vec![0usize];
    while let Some(index) = stack.pop() {
        seen[index] = true;
        stack.extend(nodes[index].children.iter().copied());
    }
    (0..nodes.len()).filter(|i| seen[*i]).collect()
}

/// One step: changes the description and the long-lived tree the same way.
fn mutate(
    rng: &mut Rng,
    nodes: &mut Vec<Desc>,
    tree: &mut LayoutTree,
    ids: &mut Vec<NodeId>,
) -> Result<&'static str, LayoutError> {
    let live = reachable(nodes);
    let target = live[rng.below(live.len())];
    match rng.below(8) {
        0 | 1 => {
            // A new style of the same kind of node.
            let desc = &nodes[target];
            let style = if desc.children.is_empty() && desc.grid.is_none() {
                let mut style = leaf_style(rng);
                if desc.text.is_some() {
                    style.size = Size::new(Length::Auto, Length::Auto);
                    style.aspect_ratio = None;
                }
                style
            } else {
                container_style(rng, desc.grid.is_some())
            };
            nodes[target].style = style;
            tree.set_style(ids[target], filtered(style))?;
            Ok("style")
        }
        2 => {
            // One length of one node.
            let mut style = nodes[target].style;
            if nodes[target].text.is_none() {
                style.size.width = length(rng);
            } else {
                style.max_size.width = Length::Points(20.0 + rng.below(20) as f32 * 10.0);
            }
            nodes[target].style = style;
            tree.set_style(ids[target], filtered(style))?;
            Ok("length")
        }
        3 => {
            // A text gets longer or shorter.
            let texts: Vec<usize> = live
                .iter()
                .copied()
                .filter(|i| nodes[*i].text.is_some())
                .collect();
            let Some(&text) = texts.get(rng.below(texts.len().max(1))) else {
                return Ok("no text");
            };
            let chars = 1 + rng.below(60);
            nodes[text].text = Some(chars);
            tree.set_measure(ids[text], Some(measure(chars)))?;
            tree.set_measure_ignores_height(ids[text], true)?;
            Ok("text")
        }
        4 => {
            // Something new at the end of a container.
            let containers: Vec<usize> = live
                .iter()
                .copied()
                .filter(|i| !nodes[*i].children.is_empty())
                .collect();
            let Some(&parent) = containers.get(rng.below(containers.len().max(1))) else {
                return Ok("no container");
            };
            // Half the time a container with its own, one in three of them
            // without a box.
            let first = nodes.len();
            let depth = rng.below(3);
            let index = generate(rng, nodes, depth);
            if !nodes[index].children.is_empty() && nodes[index].grid.is_none() && rng.chance(33) {
                nodes[index].style.display = Display::Contents;
            }
            for desc in &nodes[first..] {
                ids.push(make(tree, desc)?);
            }
            for node in first..nodes.len() {
                let children: Vec<NodeId> = nodes[node].children.iter().map(|c| ids[*c]).collect();
                tree.set_children(ids[node], &children)?;
            }
            nodes[parent].children.push(index);
            let children: Vec<NodeId> = nodes[parent].children.iter().map(|c| ids[*c]).collect();
            tree.set_children(ids[parent], &children)?;
            Ok("add")
        }
        5 => {
            // Any node is hidden, or shown again.
            let mut style = nodes[target].style;
            style.display = match (style.display, nodes[target].grid) {
                (Display::None, Some(_)) => Display::Grid,
                (Display::None, None) if nodes[target].children.is_empty() => Display::Flex,
                (Display::None, None) => rng.pick(&[Display::Flex, Display::Contents]),
                _ => Display::None,
            };
            nodes[target].style = style;
            tree.set_style(ids[target], filtered(style))?;
            Ok("hide or show")
        }
        6 => {
            // A child leaves its container (never the last one).
            let containers: Vec<usize> = live
                .iter()
                .copied()
                .filter(|i| nodes[*i].children.len() > 1)
                .collect();
            let Some(&parent) = containers.get(rng.below(containers.len().max(1))) else {
                return Ok("nothing to remove");
            };
            let at = rng.below(nodes[parent].children.len());
            nodes[parent].children.remove(at);
            let children: Vec<NodeId> = nodes[parent].children.iter().map(|c| ids[*c]).collect();
            tree.set_children(ids[parent], &children)?;
            Ok("remove")
        }
        _ => {
            // Two children trade places.
            let containers: Vec<usize> = live
                .iter()
                .copied()
                .filter(|i| nodes[*i].children.len() > 1)
                .collect();
            let Some(&parent) = containers.get(rng.below(containers.len().max(1))) else {
                return Ok("nothing to swap");
            };
            let count = nodes[parent].children.len();
            let (a, b) = (rng.below(count), rng.below(count));
            nodes[parent].children.swap(a, b);
            let children: Vec<NodeId> = nodes[parent].children.iter().map(|c| ids[*c]).collect();
            tree.set_children(ids[parent], &children)?;
            Ok("swap")
        }
    }
}

fn boxes(tree: &LayoutTree, ids: &[NodeId], which: &[usize]) -> Result<Vec<[f32; 4]>, LayoutError> {
    which
        .iter()
        .map(|i| tree.layout(ids[*i]).map(|l| [l.x, l.y, l.width, l.height]))
        .collect()
}

/// Lays out `nodes` from scratch and compares with the long-lived `tree`.
fn compare(
    nodes: &[Desc],
    tree: &LayoutTree,
    ids: &[NodeId],
    width: f32,
    rtl: bool,
    context: &str,
) -> Result<(), LayoutError> {
    let kept_log = LOG.with(|l| std::mem::take(&mut *l.borrow_mut()));
    let (mut fresh, fresh_ids) = build(nodes)?;
    if rtl {
        fresh.set_root_direction(Direction::Rtl);
    }
    fresh.compute_layout(fresh_ids[0], available(width))?;
    let live = reachable(nodes);
    let (kept, scratch) = (boxes(tree, ids, &live)?, boxes(&fresh, &fresh_ids, &live)?);
    if std::env::var_os("IRON_LAYOUT_DEBUG").is_some() && kept != scratch {
        let (mut plain, plain_ids) = build(nodes)?;
        plain.set_cache_off(true);
        if rtl {
            plain.set_root_direction(Direction::Rtl);
        }
        plain.compute_layout(plain_ids[0], available(width))?;
        let oracle = boxes(&plain, &plain_ids, &live)?;
        let brief = |st: &Style| {
            format!(
                "{:?} {:?} {:?} align {:?} grow {} shrink {} basis {:?} size {:?}x{:?} min {:?} max {:?} ratio {:?} pad {:?} gap {:?} margin {:?} {:?}",
                st.display, st.flex_direction, st.flex_wrap, st.align_items, st.flex_grow, st.flex_shrink,
                st.flex_basis, st.size.width, st.size.height, st.min_size.width, st.max_size.width,
                st.aspect_ratio, st.padding.get(Edge::All), st.gap.row, st.margin.get(Edge::All), st.position_type
            )
        };
        let Some(first) = live
            .iter()
            .enumerate()
            .find(|(i, _)| kept[*i] != scratch[*i])
            .map(|(_, n)| *n)
        else {
            return Ok(());
        };
        // The failing node, its ancestors and its subtree.
        let mut chain = vec![first];
        while let Some(parent) = nodes
            .iter()
            .position(|n| n.children.contains(chain.last().unwrap_or(&0)))
        {
            chain.push(parent);
        }
        let mut subtree = vec![first];
        let mut at = 0;
        while at < subtree.len() {
            subtree.extend(nodes[subtree[at]].children.iter().copied());
            at += 1;
        }
        for index in chain
            .iter()
            .rev()
            .skip(1)
            .rev()
            .skip(1)
            .chain(subtree.iter())
        {
            let i = live.iter().position(|n| n == index).unwrap_or(0);
            eprintln!(
                "TREE node {index} children {:?} text {:?} grid {:?}: {}
      kept {:?} fresh {:?} no-cache {:?}",
                nodes[*index].children,
                nodes[*index].text,
                nodes[*index].grid,
                brief(&filtered(nodes[*index].style)),
                kept[i],
                scratch[i],
                oracle[i]
            );
        }
        eprintln!("TREE width {width} rtl {rtl}");
    }
    for ((index, a), b) in live.iter().zip(&kept).zip(&scratch) {
        let same = a
            .iter()
            .zip(b)
            .all(|(x, y)| (x - y).abs() < 0.01 || (x.is_nan() && y.is_nan()));
        if !same && std::env::var_os("IRON_LAYOUT_DEBUG").is_some() {
            let fresh_log = LOG.with(|l| std::mem::take(&mut *l.borrow_mut()));
            let tag = format!("chars {}:", nodes[*index].text.unwrap_or(0));
            eprintln!("KEPT TREE measures:");
            for line in kept_log.iter().filter(|l| l.starts_with(&tag)) {
                eprintln!("  {line}");
            }
            eprintln!("FRESH TREE measures:");
            for line in fresh_log.iter().filter(|l| l.starts_with(&tag)) {
                eprintln!("  {line}");
            }
            let parent = nodes.iter().position(|n| n.children.contains(index));
            eprintln!(
                "node {index}: text {:?} grid {:?} {:#?}",
                nodes[*index].text, nodes[*index].grid, nodes[*index].style
            );
            if let Some(p) = parent {
                eprintln!(
                    "parent {p}: children {:?} grid {:?} {:#?}",
                    nodes[p].children, nodes[p].grid, nodes[p].style
                );
                let grand = nodes.iter().position(|n| n.children.contains(&p));
                eprintln!("grandparent {grand:?}");
            }
        }
        assert!(
            same,
            "{context}: node {index} is {a:?} incrementally and {b:?} from scratch"
        );
    }
    Ok(())
}

fn available(width: f32) -> Size<AvailableSpace> {
    Size::new(AvailableSpace::Definite(width), AvailableSpace::MaxContent)
}

fn run(seed: u64, steps: usize) -> Result<(), LayoutError> {
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut nodes = Vec::new();
    generate(&mut rng, &mut nodes, 4);
    // The root is a container sized by the room it gets.
    if nodes[0].children.is_empty() {
        return Ok(());
    }
    nodes[0].style.display = if nodes[0].grid.is_some() {
        Display::Grid
    } else {
        Display::Flex
    };
    let (mut tree, mut ids) = build(&nodes)?;
    let mut width = 200.0 + rng.below(40) as f32 * 10.0;
    let mut rtl = false;
    tree.compute_layout(ids[0], available(width))?;
    compare(
        &nodes,
        &tree,
        &ids,
        width,
        rtl,
        &format!("seed {seed}, first layout"),
    )?;
    for step in 0..steps {
        let what = match rng.below(10) {
            0 => {
                width = 100.0 + rng.below(60) as f32 * 10.0;
                "width"
            }
            1 => {
                rtl = !rtl;
                tree.set_root_direction(if rtl { Direction::Rtl } else { Direction::Ltr });
                "direction"
            }
            _ => mutate(&mut rng, &mut nodes, &mut tree, &mut ids)?,
        };
        tree.compute_layout(ids[0], available(width))?;
        compare(
            &nodes,
            &tree,
            &ids,
            width,
            rtl,
            &format!("seed {seed}, step {step} ({what})"),
        )?;
    }
    Ok(())
}

/// A first layout with the cache gives the same boxes as the same layout
/// with the cache off, for the generated trees of `seeds`. On a
/// difference, the message carries the smallest tree that differs.
fn cache_matches_no_cache(seeds: std::ops::RangeInclusive<u64>) -> Result<(), LayoutError> {
    let mut differ = Vec::new();
    let mut smallest: Option<(usize, String)> = None;
    let count = seeds.clone().count();
    for seed in seeds {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let mut nodes = Vec::new();
        generate(&mut rng, &mut nodes, 4);
        if nodes[0].children.is_empty() {
            continue;
        }
        let width = 200.0 + rng.below(40) as f32 * 10.0;
        let live = reachable(&nodes);
        let (mut cached, cached_ids) = build(&nodes)?;
        cached.compute_layout(cached_ids[0], available(width))?;
        let (mut plain, plain_ids) = build(&nodes)?;
        plain.set_cache_off(true);
        plain.compute_layout(plain_ids[0], available(width))?;
        let (a, b) = (
            boxes(&cached, &cached_ids, &live)?,
            boxes(&plain, &plain_ids, &live)?,
        );
        let same = a.iter().zip(&b).all(|(x, y)| {
            x.iter()
                .zip(y)
                .all(|(p, q)| (p - q).abs() < 0.01 || (p.is_nan() && q.is_nan()))
        });
        if !same {
            differ.push(seed);
            if smallest
                .as_ref()
                .is_none_or(|(n, _): &(usize, String)| live.len() < *n)
            {
                let mut text = format!(
                    "seed {seed} width {width}
"
                );
                for (i, index) in live.iter().enumerate() {
                    let st = filtered(nodes[*index].style);
                    text.push_str(&format!(
                        "  node {index} kids {:?} text {:?} grid {:?}: {:?} {:?} {:?} align {:?} grow {} shrink {} basis {:?} size {:?}x{:?} min {:?} max {:?} pad {:?} gap {:?} margin {:?}
      cached {:?} no-cache {:?}
",
                        nodes[*index].children, nodes[*index].text, nodes[*index].grid, st.display, st.flex_direction, st.flex_wrap,
                        st.align_items, st.flex_grow, st.flex_shrink, st.flex_basis, st.size.width, st.size.height,
                        st.min_size.width, st.max_size.width, st.padding.get(Edge::All), st.gap.row, st.margin.get(Edge::All), a[i], b[i]
                    ));
                }
                smallest = Some((live.len(), text));
            }
        }
    }
    assert!(
        differ.is_empty(),
        "cache against no cache: {} of {count} trees differ: {:?}\nsmallest: {}",
        differ.len(),
        differ.iter().take(15).collect::<Vec<_>>(),
        smallest.map(|(_, text)| text).unwrap_or_default()
    );
    Ok(())
}

/// The cache never changes a result: it only saves work.
#[test]
fn a_layout_with_the_cache_matches_one_without() -> Result<(), LayoutError> {
    cache_matches_no_cache(1..=400)
}

/// Tree 4949 of the long run: a text alone in a grid column that its own
/// max-content width sized. The area was `(offset + size) - offset`, a hair
/// under the size, and without the cache the text wrapped to two lines.
#[test]
fn a_text_does_not_wrap_in_the_column_it_sized() -> Result<(), LayoutError> {
    cache_matches_no_cache(4949..=4949)
}

/// The same, over more trees. Ignored by default (seconds in a debug build).
#[test]
#[ignore = "long run of the generated trees"]
fn a_layout_with_the_cache_matches_one_without_long() -> Result<(), LayoutError> {
    cache_matches_no_cache(1..=5_000)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "wasm32 aborts on panic, catch_unwind cannot catch"
)]
fn incremental_layout_matches_a_layout_from_scratch() -> Result<(), LayoutError> {
    if std::env::var_os("IRON_LAYOUT_SURVEY").is_some() {
        let number = |name: &str, default: u64| {
            std::env::var(name)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(default)
        };
        let (seeds, steps) = (
            number("IRON_LAYOUT_SEEDS", 400),
            number("IRON_LAYOUT_STEPS", 12),
        );
        let failed: Vec<u64> = (1..=seeds)
            .filter(|seed| {
                std::panic::catch_unwind(|| run(*seed, steps as usize)).map_or(true, |r| r.is_err())
            })
            .collect();
        eprintln!(
            "SURVEY failed seeds: {} of {seeds} ({steps} steps): {:?}",
            failed.len(),
            failed.iter().take(12).collect::<Vec<_>>()
        );
        return Ok(());
    }
    for seed in 1..=400 {
        run(seed, 12)?;
    }
    Ok(())
}

/// The same, longer: more trees and more steps per tree. Ignored by
/// default (it takes seconds in a debug build).
#[test]
#[ignore = "long run of the generated trees"]
fn incremental_layout_matches_a_layout_from_scratch_long() -> Result<(), LayoutError> {
    let first = std::env::var("IRON_LAYOUT_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1u64);
    for seed in first..=5_000 {
        run(seed, 40)?;
    }
    Ok(())
}
