//! Type-ahead in `Md3TreeGrid`, as in `Md3TreeView`.

use crate::support;
use support::*;

use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::data_grid::Column;
use iron_engine_ui::widgets::tree_grid::Md3TreeGrid;
use iron_engine_ui::widgets::tree_view::{ChildState, NodeId, TreeProvider};

const LABELS: [&str; 5] = ["Raiz", "banana", "abacate", "amora", "caju"];

struct Fruits;

impl TreeProvider for Fruits {
    fn root_count(&self) -> usize {
        1
    }
    fn root(&self, _index: usize) -> NodeId {
        0
    }
    fn children(&self, node: NodeId) -> ChildState {
        if node == 0 {
            ChildState::Loaded(vec![1, 2, 3, 4])
        } else {
            ChildState::Loaded(Vec::new())
        }
    }
    fn has_children(&self, node: NodeId) -> bool {
        node == 0
    }
    fn label(&self, node: NodeId) -> String {
        LABELS
            .get(node as usize)
            .copied()
            .unwrap_or_default()
            .to_owned()
    }
}

fn typed(root: &mut Box<dyn Widget>, rect: LayoutRect, text: &str) {
    let id = root.id();
    root.dispatch_event_to_target(
        id,
        &DomEvent::new(DomEventKind::TextInput(text.into())),
        rect,
    );
}

fn focused(root: &dyn Widget) -> Result<Option<NodeId>, String> {
    Ok(root
        .downcast_ref::<Md3TreeGrid>()
        .ok_or("not an Md3TreeGrid")?
        .focused_node())
}

#[test]
fn typing_moves_focus_to_matching_rows() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeGrid::new(vec![Column::new("nome", "Item")], "nome", Fruits).with_expanded(vec![0]),
    );
    let frame = Frame::draw(&mut root, 600.0, 400.0);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let id = root.id();
    root.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Focus), rect);
    typed(&mut root, rect, "c");
    assert_eq!(focused(root.as_ref())?, Some(4), "c → caju");
    typed(&mut root, rect, "a");
    // "ca" still matches caju.
    assert_eq!(focused(root.as_ref())?, Some(4));
    Ok(())
}

#[test]
fn repeated_letter_cycles() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeGrid::new(vec![Column::new("nome", "Item")], "nome", Fruits).with_expanded(vec![0]),
    );
    let frame = Frame::draw(&mut root, 600.0, 400.0);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let id = root.id();
    root.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Focus), rect);
    typed(&mut root, rect, "a");
    let first = focused(root.as_ref())?;
    typed(&mut root, rect, "a");
    let second = focused(root.as_ref())?;
    assert_ne!(first, second, "a, a percorre abacate e amora");
    assert!(matches!(first, Some(2) | Some(3)));
    assert!(matches!(second, Some(2) | Some(3)));
    Ok(())
}
