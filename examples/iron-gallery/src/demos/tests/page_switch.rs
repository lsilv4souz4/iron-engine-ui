//! A page opened from another page lays its demo out. Opening
//! "color-from-image" after "perceptual_color" left the demo in the tree with
//! no box (an empty example card): the new page claimed the layout engine's
//! slots in another order, a node became the parent of its old parent, and
//! the engine, writing the links one node at a time over the old tree, took
//! that for a cycle and dropped the link. Fixed in the engine (see
//! `LayoutEngine::sync_tree`); this test keeps the gallery pair that showed it.
use iron_engine_ui::core::accessibility::AccessibilityTree;
use iron_engine_ui::prelude::*;
use iron_engine_ui::window::web_bridge::SemanticsSwitch;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 800;

struct Host {
    app: WinitApp,
    now: Instant,
    tree: Rc<RefCell<Option<AccessibilityTree>>>,
}

impl Host {
    fn new(page: &str) -> Result<(Self, crate::ProbeDriver), String> {
        let root = crate::GalleryApp::new().with_initial_page(page)?;
        let driver = root.probe_driver();
        let switch = SemanticsSwitch::new();
        switch.set(true);
        let tree = Rc::new(RefCell::new(None));
        let kept = tree.clone();
        let app = WinitApp::new("Page switch", WIDTH, HEIGHT)
            .with_root(root)
            .with_semantics_observer(
                switch,
                Box::new(move |t: &AccessibilityTree, _| *kept.borrow_mut() = Some(t.clone())),
            );
        let mut host = Self {
            app,
            now: Instant::now(),
            tree,
        };
        host.settle()?;
        Ok((host, driver))
    }

    /// Frames, as the real loop runs them, until nothing animates.
    fn settle(&mut self) -> Result<(), String> {
        for _ in 0..2000 {
            self.now += Duration::from_millis(16);
            self.app.drain_pending_tasks();
            let animating = self.app.step_frame_with_now(self.now).1;
            self.app.build_main_scene(WIDTH, HEIGHT);
            if !animating && !self.app.is_animating() {
                return Ok(());
            }
        }
        Err("never settled".to_owned())
    }

    fn bounds_of(&self, label: &str) -> Option<LayoutRect> {
        let tree = self.tree.borrow();
        let tree = tree.as_ref()?;
        tree.nodes
            .values()
            .find(|node| node.label.as_deref() == Some(label))
            .map(|node| node.bounds)
    }
}

#[test]
fn a_page_opened_from_another_page_lays_its_demo_out() -> Result<(), String> {
    let (mut host, driver) = Host::new("perceptual_color")?;
    assert!(driver.navigate("color-from-image"));
    host.settle()?;
    let bounds = host
        .bounds_of("Sample image")
        .ok_or("no 'Sample image' node")?;
    assert!(
        bounds.width > 0.0 && bounds.height > 0.0,
        "the demo was not laid out: {bounds:?}"
    );
    Ok(())
}
