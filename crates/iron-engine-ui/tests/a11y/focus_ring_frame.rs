//! The frame harness of the focus ring geometry tests: one tree, laid out and
//! painted again after each key, with the hit boxes the interaction manager
//! needs and the central ring it paints.

use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    core::{
        interaction::{InteractionManager, WidgetHitBox},
        widget::RenderOutput,
    },
    js::events::{DomEvent, DomEventKind},
    layout::LayoutEngine,
    prelude::*,
};
use std::collections::HashMap;

#[derive(Default)]
pub struct Frame {
    pub engine: LayoutEngine,
    pub p: Vec<GpuPrimitiveInstance>,
    pub text: Vec<TextDrawCommand>,
    pub op: Vec<GpuPrimitiveInstance>,
    pub ot: Vec<TextDrawCommand>,
    pub hits: Vec<WidgetHitBox>,
    pub boxes: HashMap<WidgetId, LayoutRect>,
}

impl Frame {
    pub fn draw(&mut self, root: &mut Box<dyn Widget>) {
        self.p.clear();
        self.text.clear();
        self.op.clear();
        self.ot.clear();
        self.hits.clear();
        self.boxes.clear();
        render_widget_tree(
            root,
            &mut self.engine,
            &CssContext::new(800.0, 600.0),
            &ThemeManager::default(),
            800.0,
            600.0,
            &mut RenderOutput::new(
                &mut self.p,
                &mut self.text,
                &mut self.op,
                &mut self.ot,
                &mut self.hits,
                &mut self.boxes,
            ),
        );
    }

    pub fn key(&self, root: &mut Box<dyn Widget>, m: &mut InteractionManager, key_code: u32) {
        m.dispatch_keyboard_event(
            &DomEvent::new(DomEventKind::KeyDown {
                key_code,
                ctrl: false,
                shift: false,
                alt: false,
            }),
            root,
            &self.hits,
            &self.boxes,
        );
    }

    /// Repaints after `keys` and returns the central ring primitives.
    pub fn ring(
        &mut self,
        root: &mut Box<dyn Widget>,
        m: &mut InteractionManager,
        keys: &[u32],
    ) -> Vec<GpuPrimitiveInstance> {
        for &k in keys {
            self.key(root, m, k);
        }
        self.draw(root);
        let mut ring = Vec::new();
        m.paint_focus_indicator(
            root.as_ref(),
            &self.hits,
            &self.boxes,
            &ThemeManager::default(),
            &mut ring,
        );
        ring
    }
}
