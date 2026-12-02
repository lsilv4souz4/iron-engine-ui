//! Tree (`Md3TreeView`). Three examples: a file system with 100,000
//! flattened nodes (virtualized), a lazy branch with a delay simulated by a
//! conductor timer, and a tree of tri-state checkboxes.

use std::time::Duration;

use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use crate::presentation::Label;
use iron_engine_ui::core::conductor::{current_main_handle, MainHandle, TaskHandle};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::widgets::tree_view::{
    ChildReply, ChildState, Md3TreeView, NodeId, TreeNode, TreeProvider, TreeSelection,
    VecTreeProvider,
};
use md3_icons::Md3IconPaths;

/// 100 folders × 999 files, all open: 100,000 visible rows. The provider
/// generates each label when the row appears: nothing is built beforehand,
/// so the page opens without a long job (on the web, 100,000 ready nodes
/// held the page for 19 ms).
fn file_system() -> Md3TreeView {
    file_system_view(GeneratedFiles)
}

/// Folders and files computed from the id. Roots: `0..100`; file `f` of
/// folder `r`: `FILE_BASE + r * 1000 + f`.
struct GeneratedFiles;

const FOLDERS: u64 = 100;
const FILES: u64 = 999;
const FILE_BASE: u64 = 1_000;

impl TreeProvider for GeneratedFiles {
    fn root_count(&self) -> usize {
        FOLDERS as usize
    }
    fn root(&self, index: usize) -> NodeId {
        index as NodeId
    }
    fn children(&self, node: NodeId) -> ChildState {
        if node < FOLDERS {
            ChildState::Loaded((0..FILES).map(|f| FILE_BASE + node * 1_000 + f).collect())
        } else {
            ChildState::Loaded(Vec::new())
        }
    }
    fn has_children(&self, node: NodeId) -> bool {
        node < FOLDERS
    }
    fn label(&self, node: NodeId) -> String {
        if node < FOLDERS {
            format!("project-{node:03}")
        } else {
            format!("file-{:03}.rs", (node - FILE_BASE) % 1_000)
        }
    }
    fn icon(&self, node: NodeId) -> Option<&'static str> {
        (node < FOLDERS).then_some(Md3IconPaths::FOLDER)
    }
}

fn file_system_view(nodes: impl TreeProvider + 'static) -> Md3TreeView {
    let expanded: Vec<NodeId> = (0..100).collect();
    Md3TreeView::new(nodes)
        .with_label(tr("File system"))
        .with_selection(TreeSelection::Single)
        .with_guide_lines(true)
        .with_expanded(expanded)
        .with_height(360.0)
}

/// Remote folders: the children arrive 800 ms after expanding. Ids: roots
/// 1..=3; children `parent * 10 + i`; the level 2 children are folders too.
struct RemoteFolders {
    main: Option<MainHandle>,
    timers: Vec<TaskHandle>,
}

impl TreeProvider for RemoteFolders {
    fn root_count(&self) -> usize {
        3
    }
    fn root(&self, index: usize) -> NodeId {
        index as NodeId + 1
    }
    fn children(&self, _: NodeId) -> ChildState {
        ChildState::Unloaded
    }
    fn has_children(&self, node: NodeId) -> bool {
        node < 100
    }
    fn request_children(&mut self, node: NodeId, reply: ChildReply) {
        let ids: Vec<NodeId> = (0..4).map(|i| node * 10 + i).collect();
        match &self.main {
            Some(main) => {
                if let Ok(timer) =
                    main.run_after(Duration::from_millis(800), move |_| reply.send(ids))
                {
                    self.timers.retain(|t| !t.is_cancelled());
                    self.timers.push(timer);
                }
            }
            None => reply.send(ids),
        }
    }
    fn label(&self, node: NodeId) -> String {
        if node < 100 {
            if is_pt() {
                format!("Pasta remota {node}")
            } else {
                format!("Remote folder {node}")
            }
        } else {
            format!("document-{node}.pdf")
        }
    }
    fn icon(&self, node: NodeId) -> Option<&'static str> {
        (node < 100).then_some(Md3IconPaths::FOLDER)
    }
}

fn checklist() -> Md3TreeView {
    let provider = VecTreeProvider::new(vec![
        TreeNode::new(tr("Delivery")).with_children(vec![
            TreeNode::new(tr("Review texts")),
            TreeNode::new(tr("Export video"))
                .with_children(vec![TreeNode::new("1080p"), TreeNode::new("4K")]),
            TreeNode::new(tr("Publish")),
        ]),
        TreeNode::new(tr("Archive project")),
    ]);
    Md3TreeView::new(provider)
        .with_label(tr("Tasks"))
        .with_checkboxes(true)
        .with_expanded(vec![0, 3])
        .with_height(320.0)
}

/// Demo page of `Md3TreeView`.
pub fn tree_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(Label::new(tr("File system (100,000 flattened nodes)")));
    col.add_child(file_system());
    col.add_child(Label::new(tr("Lazy branch (800 ms)")));
    col.add_child(
        Md3TreeView::new(RemoteFolders {
            main: current_main_handle(),
            timers: Vec::new(),
        })
        .with_label(tr("Remote folders"))
        .with_height(240.0),
    );
    col.add_child(Label::new(tr("Tri-state checkbox")));
    col.add_child(checklist());
    Box::new(col)
}
