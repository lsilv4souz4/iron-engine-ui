//! Layout engine: any tree and any change to it must lay out without a
//! panic or a hang, give finite boxes, and give the same boxes
//! incrementally as from scratch.
//!
//! The input bytes are read as a recipe: a tree of flex containers, grids,
//! boxes and measured texts, then a few changes to it. After every change
//! the tree that was laid out all along is compared with a fresh one built
//! from the same recipe (the property of
//! `crates/iron-layout/tests/r46_incremental_property.rs`, here with inputs
//! the fuzzer chooses).
#![no_main]

#[path = "../keep.rs"]
mod keep;

use iron_layout::{
    AlignItems, AvailableSpace, Display, Edge, FlexDirection, FlexWrap, Gap, GridTemplate,
    LayoutTree, Length, MeasureFn, NodeId, PositionType, Size, Style, TrackListItem, TrackSize,
};
use libfuzzer_sys::fuzz_target;

/// The recipe: bytes taken one at a time, zero once they run out.
struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn next(&mut self) -> u8 {
        match self.0.split_first() {
            Some((first, rest)) => {
                self.0 = rest;
                *first
            }
            None => 0,
        }
    }
    fn below(&mut self, n: u8) -> u8 {
        self.next() % n.max(1)
    }
}

#[derive(Clone)]
struct Desc {
    style: Style,
    text: Option<u8>,
    grid: Option<(u8, bool)>,
    children: Vec<usize>,
}

fn length(bytes: &mut Bytes) -> Length {
    match bytes.below(8) {
        0..=3 => Length::Auto,
        4..=6 => Length::Points(f32::from(bytes.below(40)) * 10.0),
        _ => Length::Percent(f32::from(bytes.below(5)) * 25.0),
    }
}

fn style(bytes: &mut Bytes, container: bool) -> Style {
    let mut style = Style {
        size: Size::new(length(bytes), length(bytes)),
        flex_grow: f32::from(bytes.below(3)),
        flex_shrink: f32::from(bytes.below(2)),
        ..Style::default()
    };
    let flags = bytes.next();
    if flags & 1 != 0 {
        style.flex_basis = Length::Points(f32::from(bytes.below(10)) * 10.0);
    }
    if flags & 2 != 0 {
        style.min_size.width = Length::Points(f32::from(bytes.below(8)) * 10.0);
    }
    if flags & 4 != 0 {
        style.max_size.width = Length::Points(f32::from(bytes.below(20)) * 10.0);
    }
    if flags & 8 != 0 {
        style
            .margin
            .set(Edge::All, Length::Points(f32::from(bytes.below(5)) * 2.0));
    }
    if flags & 16 != 0 {
        style.aspect_ratio = Some(f32::from(1 + bytes.below(4)) * 0.5);
    }
    if flags & 96 == 96 {
        style.display = Display::None;
    }
    if flags & 128 != 0 && !container {
        style.position_type = PositionType::Absolute;
        style.inset.set(Edge::Left, Length::Points(5.0));
    }
    if container {
        style.flex_direction = match bytes.below(4) {
            0 => FlexDirection::Row,
            1 => FlexDirection::Column,
            2 => FlexDirection::RowReverse,
            _ => FlexDirection::ColumnReverse,
        };
        style.flex_wrap = if bytes.below(3) == 0 {
            FlexWrap::Wrap
        } else {
            FlexWrap::NoWrap
        };
        style.align_items = match bytes.below(5) {
            0 => AlignItems::FlexStart,
            1 => AlignItems::Center,
            2 => AlignItems::FlexEnd,
            3 => AlignItems::Baseline,
            _ => AlignItems::Stretch,
        };
        let gap = f32::from(bytes.below(4)) * 4.0;
        style.gap = Gap {
            row: Length::Points(gap),
            column: Length::Points(gap),
        };
        style
            .padding
            .set(Edge::All, Length::Points(f32::from(bytes.below(4)) * 4.0));
        if bytes.below(12) == 0 {
            style.display = Display::Contents;
        }
    }
    style
}

fn generate(bytes: &mut Bytes, nodes: &mut Vec<Desc>, depth: u8) -> usize {
    let index = nodes.len();
    if depth == 0 || nodes.len() > 40 || bytes.below(4) == 0 {
        let text = (bytes.below(2) == 0).then(|| 1 + bytes.below(60));
        let mut style = style(bytes, false);
        if text.is_some() {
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
    let grid = (bytes.below(5) == 0).then(|| (1 + bytes.below(4), bytes.below(2) == 0));
    let mut style = style(bytes, true);
    if grid.is_some() {
        style.display = Display::Grid;
    }
    nodes.push(Desc {
        style,
        text: None,
        grid,
        children: Vec::new(),
    });
    let count = 1 + bytes.below(4);
    let children: Vec<usize> = (0..count)
        .map(|_| generate(bytes, nodes, depth - 1))
        .collect();
    if let Some(node) = nodes.get_mut(index) {
        node.children = children;
    }
    index
}

fn measure(chars: u8) -> MeasureFn {
    Box::new(move |known, available| {
        let full = f32::from(chars) * 10.0;
        let width = known.width.unwrap_or(match available.width {
            AvailableSpace::Definite(room) => full.min(room.max(10.0)),
            AvailableSpace::MaxContent => full,
            AvailableSpace::MinContent => 10.0,
        });
        let lines = (full / width.max(10.0)).ceil().max(1.0);
        Size::new(width, known.height.unwrap_or(lines * 10.0))
    })
}

fn make(tree: &mut LayoutTree, desc: &Desc) -> Option<NodeId> {
    let id = tree.new_node(desc.style);
    if let Some(chars) = desc.text {
        tree.set_measure(id, Some(measure(chars))).ok()?;
    }
    if let Some((columns, fr)) = desc.grid {
        let track = if fr {
            TrackSize::fr(1.0)
        } else {
            TrackSize::auto()
        };
        let template = GridTemplate {
            columns: vec![TrackListItem::Track(track); usize::from(columns)],
            ..GridTemplate::default()
        };
        tree.set_grid_template(id, Some(template)).ok()?;
    }
    Some(id)
}

fn build(nodes: &[Desc]) -> Option<(LayoutTree, Vec<NodeId>)> {
    let mut tree = LayoutTree::new();
    let mut ids = Vec::with_capacity(nodes.len());
    for desc in nodes {
        ids.push(make(&mut tree, desc)?);
    }
    for (index, desc) in nodes.iter().enumerate() {
        let children: Vec<NodeId> = desc
            .children
            .iter()
            .filter_map(|c| ids.get(*c).copied())
            .collect();
        tree.set_children(*ids.get(index)?, &children).ok()?;
    }
    Some((tree, ids))
}

fn boxes(tree: &LayoutTree, ids: &[NodeId], nodes: &[Desc]) -> Vec<[f32; 4]> {
    // Only what the root reaches: a detached node keeps its last box.
    let mut seen = vec![false; nodes.len()];
    let mut stack = vec![0usize];
    while let Some(index) = stack.pop() {
        if let Some(flag) = seen.get_mut(index) {
            *flag = true;
        }
        if let Some(node) = nodes.get(index) {
            stack.extend(node.children.iter().copied());
        }
    }
    ids.iter()
        .zip(seen)
        .filter(|(_, reached)| *reached)
        .filter_map(|(id, _)| tree.layout(*id).ok())
        .map(|l| [l.x, l.y, l.width, l.height])
        .collect()
}

fn room(width: f32) -> Size<AvailableSpace> {
    Size::new(AvailableSpace::Definite(width), AvailableSpace::MaxContent)
}

fuzz_target!(|data: &[u8]| {
    keep::keep("layout_tree", data);
    let mut bytes = Bytes(data);
    let mut nodes = Vec::new();
    generate(&mut bytes, &mut nodes, 4);
    let Some((mut tree, ids)) = build(&nodes) else {
        return;
    };
    let Some(&root) = ids.first() else { return };
    let mut width = 100.0 + f32::from(bytes.below(60)) * 10.0;
    if tree.compute_layout(root, room(width)).is_err() {
        return;
    }
    for _ in 0..4 {
        // One change: a new width, a new style or a new text.
        let target = usize::from(bytes.next()) % nodes.len().max(1);
        match bytes.below(3) {
            0 => width = 100.0 + f32::from(bytes.below(60)) * 10.0,
            1 => {
                let Some(desc) = nodes.get_mut(target) else {
                    return;
                };
                let container = !desc.children.is_empty();
                let mut new = style(&mut bytes, container);
                if desc.grid.is_some() {
                    new.display = Display::Grid;
                }
                if desc.text.is_some() {
                    new.size = Size::new(Length::Auto, Length::Auto);
                    new.aspect_ratio = None;
                }
                desc.style = new;
                let Some(id) = ids.get(target) else { return };
                if tree.set_style(*id, new).is_err() {
                    return;
                }
            }
            _ => {
                let chars = 1 + bytes.below(60);
                let Some(desc) = nodes.get_mut(target) else {
                    return;
                };
                if desc.text.is_none() {
                    continue;
                }
                desc.text = Some(chars);
                let Some(id) = ids.get(target) else { return };
                if tree.set_measure(*id, Some(measure(chars))).is_err() {
                    return;
                }
            }
        }
        if tree.compute_layout(root, room(width)).is_err() {
            return;
        }
        let Some((mut fresh, fresh_ids)) = build(&nodes) else {
            return;
        };
        let Some(&fresh_root) = fresh_ids.first() else {
            return;
        };
        if fresh.compute_layout(fresh_root, room(width)).is_err() {
            return;
        }
        let (kept, scratch) = (
            boxes(&tree, &ids, &nodes),
            boxes(&fresh, &fresh_ids, &nodes),
        );
        for (a, b) in kept.iter().zip(&scratch) {
            for (x, y) in a.iter().zip(b) {
                assert!(x.is_finite() && y.is_finite(), "a box is not finite");
                assert!(
                    (x - y).abs() < 0.01,
                    "incremental {a:?} differs from scratch {b:?}"
                );
            }
        }
    }
});
