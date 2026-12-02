//! Data guide: virtual list of 10 thousand items and node tree (feature `components-data`).
//!
//! cargo run -p iron-engine-ui --example guide_data
use iron_engine_ui::prelude::*;

/// Provider of 10 thousand rows; only the visible ones are built.
struct Linhas {
    total: usize,
}

impl VirtualItemProvider for Linhas {
    fn len(&self) -> usize {
        self.total
    }

    fn key(&self, index: usize) -> u64 {
        index as u64
    }

    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        Box::new(Md3Text::new(format!("Row {}", index + 1)))
    }

    fn accessibility_summary(&self, index: usize) -> String {
        format!("Row {}", index + 1)
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let virtual_list = Md3VirtualList::new(Linhas { total: 10_000 }, ItemHeight::Fixed(48.0));

    // Tree with two levels and visual guides.
    let raiz = vec![
        TreeNode::new("Project")
            .with_child(TreeNode::new("src").with_child(TreeNode::new("lib.rs")))
            .with_child(TreeNode::new("Cargo.toml")),
        TreeNode::new("Documents").with_child(TreeNode::new("guia.md")),
    ];
    let tree = Md3TreeView::new(VecTreeProvider::new(raiz)).with_guide_lines(true);

    let page = FlexContainer::col()
        .with_child(Md3Text::new("Virtual list (10 thousand items)"))
        .with_child(virtual_list)
        .with_child(Md3Text::new("Tree"))
        .with_child(tree);

    WinitApp::new("Guide: data", 800, 900)
        .with_root(Md3ScrollView::new(page))
        .run()
}
