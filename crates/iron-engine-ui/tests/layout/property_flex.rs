//! Property tests: a flex column or row with arbitrary fixed-size children,
//! gap, padding, viewport and scale factor yields finite, non-negative rects,
//! lays out identically twice, and stacks column children without overlap.
use iron_engine_ui::core::WidgetId;
use iron_engine_ui::css::flexbox::FlexDivStyle;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::css::CssContext;
use iron_engine_ui::layout::{LayoutEngine, LayoutRect};
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
use proptest::prelude::*;

/// A leaf of fixed size, in dp.
#[derive(Debug)]
struct Block {
    id: WidgetId,
    width: f32,
    height: f32,
}

impl Widget for Block {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_ui::layout::NodeId {
        let style = FlexDivStyle::col()
            .with_width(CssValue::Px(self.width))
            .with_height(CssValue::Px(self.height));
        match engine.create_flex_node(&style, ctx) {
            Ok(node) => node,
            Err(_) => engine.fallback_leaf_node(),
        }
    }
    fn render(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        _out: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
}

#[derive(Debug, Clone, Copy)]
struct Scenario {
    vertical: bool,
    gap: f32,
    padding: [f32; 4],
    viewport: (f32, f32),
    scale: f32,
}

/// Rects of the children, in order, relative to the container at the origin.
fn lay_out(sizes: &[(f32, f32)], s: Scenario) -> Result<Vec<LayoutRect>, String> {
    let base = if s.vertical {
        FlexDivStyle::col()
    } else {
        FlexDivStyle::row()
    };
    let [top, right, bottom, left] = s.padding;
    let style = base.with_gap(s.gap).with_padding(top, right, bottom, left);
    let mut root = FlexContainer::new(style);
    for &(width, height) in sizes {
        root.add_child(Block {
            id: WidgetId::next(),
            width,
            height,
        });
    }
    let (vw, vh) = s.viewport;
    let ctx = CssContext::new(vw, vh).with_scale_factor(s.scale);
    let mut engine = LayoutEngine::new();
    let node = root.layout(&mut engine, &ctx);
    engine
        .compute_layout(node, vw, vh)
        .map_err(|e| e.to_string())?;
    engine
        .node_children(node)
        .into_iter()
        .map(|child| {
            engine
                .get_layout_rect(child, iron_engine_ui::layout::Point::ZERO)
                .ok_or_else(|| "missing layout rect".to_string())
        })
        .collect()
}

fn scenario_strategy() -> impl Strategy<Value = Scenario> {
    (
        any::<bool>(),
        0.0f32..64.0,
        [0.0f32..64.0, 0.0f32..64.0, 0.0f32..64.0, 0.0f32..64.0],
        (1.0f32..2000.0, 1.0f32..2000.0),
        prop::sample::select(vec![1.0f32, 1.25, 1.5, 2.0]),
    )
        .prop_map(|(vertical, gap, padding, viewport, scale)| Scenario {
            vertical,
            gap,
            padding,
            viewport,
            scale,
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn flex_rects_are_finite_idempotent_and_do_not_overlap(
        sizes in prop::collection::vec((0.0f32..500.0, 0.0f32..500.0), 0..20),
        scenario in scenario_strategy(),
    ) {
        let first = lay_out(&sizes, scenario).map_err(TestCaseError::fail)?;
        prop_assert_eq!(first.len(), sizes.len());

        for rect in &first {
            prop_assert!(
                rect.x.is_finite() && rect.y.is_finite()
                    && rect.width.is_finite() && rect.height.is_finite(),
                "non-finite rect {rect:?} for {scenario:?}"
            );
            prop_assert!(
                rect.width >= 0.0 && rect.height >= 0.0,
                "negative size {rect:?} for {scenario:?}"
            );
        }

        // Laying out the same tree again gives the same rects.
        let second = lay_out(&sizes, scenario).map_err(TestCaseError::fail)?;
        prop_assert_eq!(first.len(), second.len());
        for (a, b) in first.iter().zip(second.iter()) {
            prop_assert!(a.to_array() == b.to_array(), "not idempotent: {a:?} vs {b:?}");
        }

        // Column children, in order, never overlap vertically.
        if scenario.vertical {
            const EPS: f32 = 1e-3;
            for pair in first.windows(2) {
                let (upper, lower) = (pair[0], pair[1]);
                prop_assert!(
                    upper.y + upper.height <= lower.y + EPS,
                    "column overlap: {upper:?} over {lower:?} for {scenario:?}"
                );
            }
        }
    }
}
