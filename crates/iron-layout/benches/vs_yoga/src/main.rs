//! iron-layout against Taffy and Yoga on the same trees. Run from this
//! folder with `cargo run --release` (see README.md).
//!
//! The trees, the scenarios and the timing are the ones of
//! `benches/vs_taffy.rs` (`../common`). Yoga has no grid: its column shows
//! a dash on the grid scenarios.
//!
//! With `--features memory` it prints what each engine allocates instead
//! of the times.

// The texts are boxed so that the pointers Yoga holds stay valid while the
// list grows.
#![allow(clippy::vec_box)]
// The memory build does not time anything.
#![cfg_attr(feature = "memory", allow(dead_code))]

#[path = "../../common/mod.rs"]
mod common;

use std::os::raw::c_void;
use std::time::Instant;

use common::{Case, Engine, Node, Outcome, Work, CHANGED_WIDTH, RESIZED};

/// The part of Yoga's C API (`yoga/Yoga.h`, 3.2) that the comparison uses,
/// declared by hand: binding generators need libclang.
mod ffi {
    use std::os::raw::c_void;

    pub type Node = *mut c_void;
    pub type Config = *mut c_void;

    #[repr(C)]
    pub struct Size {
        pub width: f32,
        pub height: f32,
    }

    // YGFlexDirection.
    pub const COLUMN: i32 = 0;
    pub const ROW: i32 = 2;
    // YGWrap.
    pub const WRAP: i32 = 1;
    // YGEdge.
    pub const EDGE_ALL: i32 = 8;
    // YGGutter.
    pub const GUTTER_ALL: i32 = 2;
    // YGMeasureMode.
    pub const EXACTLY: i32 = 1;
    pub const AT_MOST: i32 = 2;
    // YGDirection.
    pub const LTR: i32 = 1;

    pub type MeasureFn = extern "C" fn(
        node: Node,
        width: f32,
        width_mode: i32,
        height: f32,
        height_mode: i32,
    ) -> Size;

    extern "C" {
        pub fn YGConfigNew() -> Config;
        pub fn YGConfigFree(config: Config);
        pub fn YGConfigSetUseWebDefaults(config: Config, enabled: bool);
        pub fn YGNodeNewWithConfig(config: Config) -> Node;
        pub fn YGNodeFreeRecursive(node: Node);
        pub fn YGNodeInsertChild(node: Node, child: Node, index: usize);
        pub fn YGNodeSetContext(node: Node, context: *mut c_void);
        pub fn YGNodeGetContext(node: Node) -> *mut c_void;
        pub fn YGNodeSetMeasureFunc(node: Node, measure: Option<MeasureFn>);
        pub fn YGNodeCalculateLayout(node: Node, width: f32, height: f32, direction: i32);
        pub fn YGNodeStyleSetFlexDirection(node: Node, direction: i32);
        pub fn YGNodeStyleSetFlexWrap(node: Node, wrap: i32);
        pub fn YGNodeStyleSetFlexGrow(node: Node, grow: f32);
        pub fn YGNodeStyleSetGap(node: Node, gutter: i32, gap: f32);
        pub fn YGNodeStyleSetPadding(node: Node, edge: i32, padding: f32);
        pub fn YGNodeStyleSetWidth(node: Node, width: f32);
        pub fn YGNodeStyleSetHeight(node: Node, height: f32);
        pub fn YGNodeLayoutGetLeft(node: Node) -> f32;
        pub fn YGNodeLayoutGetTop(node: Node) -> f32;
        pub fn YGNodeLayoutGetWidth(node: Node) -> f32;
        pub fn YGNodeLayoutGetHeight(node: Node) -> f32;
    }
}

/// The text of a measured node: words and characters per word.
type Text = (usize, usize);

/// Yoga's measure callback: the same text as the other engines. Yoga asks
/// with a mode per axis: an exact size, a limit, or none.
extern "C" fn measure(
    node: ffi::Node,
    width: f32,
    width_mode: i32,
    height: f32,
    height_mode: i32,
) -> ffi::Size {
    // SAFETY: the context was set in `build` to a `Text` that `Tree` owns
    // and keeps until the nodes are freed.
    let text = unsafe { (ffi::YGNodeGetContext(node) as *const Text).as_ref() };
    let Some(&(words, chars)) = text else {
        return ffi::Size {
            width: 0.0,
            height: 0.0,
        };
    };
    let (w, h) = common::text_size(
        words,
        chars,
        (width_mode == ffi::EXACTLY).then_some(width),
        (width_mode == ffi::AT_MOST).then_some(width),
        false,
    );
    ffi::Size {
        width: w,
        height: if height_mode == ffi::EXACTLY {
            height
        } else {
            h
        },
    }
}

/// A Yoga tree and what must outlive it.
struct Tree {
    config: ffi::Config,
    root: ffi::Node,
    /// Every node, children before their parent (the order of the other
    /// engines' lists, so "the node in the middle" is the same node).
    nodes: Vec<ffi::Node>,
    /// The texts the measure callbacks read; boxed so they do not move.
    /// Never read from Rust: only kept alive.
    #[allow(dead_code)]
    texts: Vec<Box<Text>>,
}

impl Drop for Tree {
    fn drop(&mut self) {
        // SAFETY: `root` and `config` came from Yoga, are freed once, and
        // nothing uses them afterwards.
        unsafe {
            ffi::YGNodeFreeRecursive(self.root);
            ffi::YGConfigFree(self.config);
        }
    }
}

/// Builds `node` and its subtree. `None` for a grid: Yoga has none.
///
/// # Safety
/// `config` must be a live Yoga config.
unsafe fn build(
    config: ffi::Config,
    node: &Node,
    nodes: &mut Vec<ffi::Node>,
    texts: &mut Vec<Box<Text>>,
) -> Option<ffi::Node> {
    // SAFETY: every call below takes the live `config`, a node this function
    // has just created, or one a recursive call returned; none is freed here.
    let id = unsafe {
        match node {
            Node::Flex {
                column,
                wrap,
                gap,
                padding,
                children,
            } => {
                let kids: Vec<ffi::Node> = children
                    .iter()
                    .map(|c| build(config, c, nodes, texts))
                    .collect::<Option<_>>()?;
                let id = ffi::YGNodeNewWithConfig(config);
                ffi::YGNodeStyleSetFlexDirection(id, if *column { ffi::COLUMN } else { ffi::ROW });
                if *wrap {
                    ffi::YGNodeStyleSetFlexWrap(id, ffi::WRAP);
                }
                ffi::YGNodeStyleSetGap(id, ffi::GUTTER_ALL, *gap);
                ffi::YGNodeStyleSetPadding(id, ffi::EDGE_ALL, *padding);
                for (index, kid) in kids.into_iter().enumerate() {
                    ffi::YGNodeInsertChild(id, kid, index);
                }
                id
            }
            Node::Grid { .. } => return None,
            Node::Leaf {
                width,
                height,
                grow,
            } => {
                let id = ffi::YGNodeNewWithConfig(config);
                ffi::YGNodeStyleSetWidth(id, *width);
                ffi::YGNodeStyleSetHeight(id, *height);
                ffi::YGNodeStyleSetFlexGrow(id, *grow);
                id
            }
            Node::Text { words, chars } => {
                let id = ffi::YGNodeNewWithConfig(config);
                let text = Box::new((*words, *chars));
                ffi::YGNodeSetContext(id, &*text as *const Text as *mut c_void);
                ffi::YGNodeSetMeasureFunc(id, Some(measure));
                texts.push(text);
                id
            }
        }
    };
    nodes.push(id);
    Some(id)
}

fn tree(root: &Node) -> Option<Tree> {
    // SAFETY: the config is created here and lives in the `Tree` (or is
    // freed below when the tree cannot be built).
    unsafe {
        let config = ffi::YGConfigNew();
        // CSS defaults (row, shrink 1, stretch), as in the other engines.
        ffi::YGConfigSetUseWebDefaults(config, true);
        let (mut nodes, mut texts) = (Vec::new(), Vec::new());
        match build(config, root, &mut nodes, &mut texts) {
            Some(root) => Some(Tree {
                config,
                root,
                nodes,
                texts,
            }),
            None => {
                // Unreachable from `run_yoga`, which leaves trees with a
                // grid out before building anything.
                ffi::YGConfigFree(config);
                None
            }
        }
    }
}

/// The tree of a case with its root width set, not laid out yet. `None`
/// for a tree with a grid.
fn yoga_tree(case: &Case) -> Option<Tree> {
    if has_grid(&case.root) {
        return None;
    }
    let tree = tree(&case.root)?;
    // SAFETY: the root is alive: `tree` owns it.
    unsafe { ffi::YGNodeStyleSetWidth(tree.root, case.width) };
    Some(tree)
}

fn run_yoga(case: &Case, first: bool) -> Option<Outcome> {
    let tree = yoga_tree(case)?;
    let (mut width, work) = (case.width, case.work);
    // SAFETY: every node is alive until `tree` drops at the end.
    unsafe {
        if work != Work::Cold {
            ffi::YGNodeCalculateLayout(tree.root, width, f32::NAN, ffi::LTR);
        }
        let changed = tree.nodes.get(tree.nodes.len() / 2).copied();
        let start = Instant::now();
        match work {
            Work::OneChange => {
                if let Some(leaf) = changed {
                    ffi::YGNodeStyleSetWidth(leaf, CHANGED_WIDTH);
                }
            }
            Work::Resize => {
                width *= RESIZED;
                ffi::YGNodeStyleSetWidth(tree.root, width);
            }
            Work::Cold | Work::Unchanged => {}
        }
        ffi::YGNodeCalculateLayout(tree.root, width, f32::NAN, ffi::LTR);
        let time = start.elapsed();
        let boxes = if first {
            tree.nodes
                .iter()
                .map(|&node| {
                    [
                        ffi::YGNodeLayoutGetLeft(node),
                        ffi::YGNodeLayoutGetTop(node),
                        ffi::YGNodeLayoutGetWidth(node),
                        ffi::YGNodeLayoutGetHeight(node),
                    ]
                })
                .collect()
        } else {
            Vec::new()
        };
        Some(Outcome { time, boxes })
    }
}

fn build_only_yoga(case: &Case) -> Option<Box<dyn std::any::Any>> {
    Some(Box::new(yoga_tree(case)?))
}

fn hold_yoga(case: &Case) -> Option<Box<dyn std::any::Any>> {
    let tree = yoga_tree(case)?;
    // SAFETY: the root is alive: `tree` owns it.
    unsafe { ffi::YGNodeCalculateLayout(tree.root, case.width, f32::NAN, ffi::LTR) };
    Some(Box::new(tree))
}

fn has_grid(node: &Node) -> bool {
    match node {
        Node::Grid { .. } => true,
        Node::Flex { children, .. } => children.iter().any(has_grid),
        _ => false,
    }
}

/// Counts every allocation of the process: Rust's through the global
/// allocator, Yoga's through `alloc_shim.cpp`.
#[cfg(feature = "memory")]
mod counting {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::os::raw::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    static LIVE: AtomicUsize = AtomicUsize::new(0);
    static PEAK: AtomicUsize = AtomicUsize::new(0);

    pub struct Counting;

    // SAFETY: every call goes to the system allocator with the same
    // arguments; the counters do not touch the memory.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            // SAFETY: the caller's contract, passed on unchanged.
            let pointer = unsafe { System.alloc(layout) };
            if !pointer.is_null() {
                let now = LIVE.fetch_add(layout.size(), Relaxed) + layout.size();
                PEAK.fetch_max(now, Relaxed);
            }
            pointer
        }

        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            // SAFETY: the caller's contract, passed on unchanged.
            unsafe { System.dealloc(pointer, layout) };
            LIVE.fetch_sub(layout.size(), Relaxed);
        }
    }

    pub fn live() -> usize {
        LIVE.load(Relaxed)
    }

    pub fn peak() -> usize {
        PEAK.load(Relaxed)
    }

    pub fn reset_peak() {
        PEAK.store(LIVE.load(Relaxed), Relaxed);
    }

    /// Room before each block Yoga gets for its size and alignment, which
    /// C++ does not hand back on `delete`.
    const HEADER: usize = 2 * std::mem::size_of::<usize>();

    /// Yoga's `operator new`.
    #[no_mangle]
    pub extern "C" fn iron_bench_alloc(size: usize, align: usize) -> *mut c_void {
        let offset = align.max(HEADER);
        let Ok(layout) = Layout::from_size_align(size + offset, offset) else {
            return std::ptr::null_mut();
        };
        // SAFETY: the layout is not empty (it holds the header); the header
        // is written inside the block, before the pointer handed out.
        unsafe {
            let base = std::alloc::alloc(layout);
            if base.is_null() {
                return std::ptr::null_mut();
            }
            let pointer = base.add(offset);
            let header = pointer.sub(HEADER) as *mut usize;
            header.write(size);
            header.add(1).write(offset);
            // The header is this benchmark's, not Yoga's: leave it out.
            LIVE.fetch_sub(offset, Relaxed);
            pointer as *mut c_void
        }
    }

    /// Yoga's `operator delete`.
    #[no_mangle]
    pub extern "C" fn iron_bench_free(pointer: *mut c_void) {
        if pointer.is_null() {
            return;
        }
        // SAFETY: `pointer` came from `iron_bench_alloc`, which wrote the
        // size and the offset right before it and allocated with this layout.
        unsafe {
            let pointer = pointer as *mut u8;
            let header = pointer.sub(HEADER) as *const usize;
            let (size, offset) = (header.read(), header.add(1).read());
            LIVE.fetch_add(offset, Relaxed);
            let layout = Layout::from_size_align_unchecked(size + offset, offset);
            std::alloc::dealloc(pointer.sub(offset), layout);
        }
    }
}

#[cfg(feature = "memory")]
#[global_allocator]
static ALLOCATOR: counting::Counting = counting::Counting;

fn main() {
    let yoga = Engine {
        name: "Yoga 3.2",
        short: "Yoga",
        run: run_yoga,
        build: build_only_yoga,
        hold: hold_yoga,
    };
    let engines = [common::iron(), common::taffy(), yoga];
    #[cfg(feature = "memory")]
    common::memory_report(
        &engines,
        counting::live,
        counting::peak,
        counting::reset_peak,
    );
    #[cfg(not(feature = "memory"))]
    common::report(&engines);
}
