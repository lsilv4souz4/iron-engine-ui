//! `Md3Timeline` must forward `tick` to the
//! content children of each event. Before, `tick` returned `false` without touching
//! the children, so animations and reactive updates inside the timeline
//! froze. The forwarding also must not report idle work.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use iron_engine_core::layout::LayoutEngine;
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3Timeline, TimelineEvent};

type R = Result<(), String>;

fn check(cond: bool, msg: impl Into<String>) -> R {
    if cond {
        Ok(())
    } else {
        Err(msg.into())
    }
}

/// Test child that counts the `tick`s received and answers with `active`.
#[derive(Debug)]
struct Ticker {
    id: WidgetId,
    ticks: Rc<Cell<u32>>,
    active: bool,
}

impl Widget for Ticker {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_ui::layout::NodeId {
        e.create_flex_node(&FlexDivStyle::col(), c)
            .unwrap_or_else(|_| e.fallback_leaf_node())
    }

    fn prepare_layout(&mut self, _: &HashMap<WidgetId, LayoutRect>) -> bool {
        false
    }

    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn tick(&mut self, _dt: f32) -> bool {
        self.ticks.set(self.ticks.get() + 1);
        self.active
    }
}

fn timeline_with(child: Ticker) -> Md3Timeline {
    Md3Timeline::new(vec![
        TimelineEvent::new("Event 0"),
        TimelineEvent::new("Event 1").with_content(child),
    ])
}

#[test]
fn timeline_forwards_tick_to_event_content() -> R {
    let ticks = Rc::new(Cell::new(0));
    let mut t = timeline_with(Ticker {
        id: WidgetId::next(),
        ticks: Rc::clone(&ticks),
        active: true,
    });
    let active = t.tick(0.016);
    check(
        ticks.get() == 1,
        format!("child must receive 1 tick, received {}", ticks.get()),
    )?;
    check(active, "tick must report work when the child does")?;
    Ok(())
}

#[test]
fn timeline_tick_is_idle_when_content_is_idle() -> R {
    let ticks = Rc::new(Cell::new(0));
    let mut t = timeline_with(Ticker {
        id: WidgetId::next(),
        ticks: Rc::clone(&ticks),
        active: false,
    });
    let active = t.tick(0.016);
    check(ticks.get() == 1, "an idle child must still be forwarded to")?;
    check(
        !active,
        "no work in the child, tick must not ask for a frame",
    )?;
    Ok(())
}
