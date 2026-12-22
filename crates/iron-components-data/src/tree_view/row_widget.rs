//! Mounted tree row (`TreeRowWidget`) and the click target (`RowPart`).

use super::*;

/// One mounted row: paints from the shared state by node id. In a
/// treegrid it is the tree column's cell (no selection pill, no guides).
pub(crate) struct TreeRowWidget {
    pub(super) id: WidgetId,
    pub(super) node: NodeId,
    pub(super) shared: Rc<RefCell<TreeShared>>,
    pub(super) in_grid: bool,
    pub(super) style: Option<FlexDivStyle>,
    pub(super) retained: Retained,
}

impl TreeRowWidget {
    /// Tree cell of a treegrid row, with the column's flex style.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub(crate) fn grid_cell(
        node: NodeId,
        shared: Rc<RefCell<TreeShared>>,
        style: FlexDivStyle,
    ) -> Self {
        Self {
            id: WidgetId::next(),
            node,
            shared,
            in_grid: true,
            style: Some(style),
            retained: Retained::new(),
        }
    }
}

impl TreeRowWidget {
    /// The state style of this row, `height` dp tall, in a tree view (a
    /// treegrid styles its rows itself).
    fn state_mix(
        &self,
        s: &TreeShared,
        theme: &ThemeManager,
        height: f32,
    ) -> iron_controls::widget_kit::state_fade::StateMix {
        if self.in_grid {
            return iron_controls::widget_kit::state_fade::StateMix::NONE;
        }
        s.rows_fade.mix(
            theme,
            md3_design::app_style::StyleSlot::DataRow,
            &s.item_style,
            height,
            self.node,
            || s.row_state(self.node),
        )
    }
}

impl TreeRowWidget {
    /// The instance style of the rows; none for the rows of a tree grid,
    /// which paints its own.
    fn item_style(&self, s: &TreeShared) -> iron_controls::widget_kit::style::StyleOverride {
        if self.in_grid {
            iron_controls::widget_kit::style::StyleOverride::NONE
        } else {
            s.item_style
        }
    }
}

impl std::fmt::Debug for TreeRowWidget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TreeRowWidget")
            .field("id", &self.id)
            .field("node", &self.node)
            .finish()
    }
}

impl Widget for TreeRowWidget {
    iron_engine_core::retained_leaf!(retained);

    /// Paints from the shared tree state (selection, chevron, spinner),
    /// which does not mark the row: paint every frame.
    fn retains_paint(&self) -> bool {
        false
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        let style = self.style.clone().unwrap_or_else(|| {
            FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0))
        });
        // The style is all the layout reads; it never changes after build.
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = self.shared.borrow();
        let Some(row) = s.rows.position(self.node).and_then(|i| s.rows.get(i)) else {
            return;
        };
        let scheme = theme.scheme();
        let clip = clip.intersect(rect);
        let mix = self.state_mix(&s, theme, rect.height);
        let local = self.item_style(&s);
        let inset_height = (rect.height - 4.0).max(0.0);
        let pill = [inset_height * 0.5; 4];
        if crate::virtual_widgets::item_is_styled(&mix, &local) {
            let selected = s.selected.contains(&row.id);
            out.push(crate::virtual_widgets::styled_item(
                theme,
                md3_design::app_style::StyleSlot::DataRow,
                &local,
                &mix,
                rect.inset(4.0, 2.0),
                clip,
                crate::virtual_widgets::ItemRest {
                    selected,
                    radii: pill,
                    fill: if selected {
                        scheme.secondary_container
                    } else {
                        scheme.secondary_container.with_alpha(0)
                    },
                    layer: (scheme.on_surface, 0.0),
                },
            ));
        } else if s.selected.contains(&row.id) && !self.in_grid {
            out.push(GpuPrimitiveInstance {
                bounds: rect.inset(4.0, 2.0).to_array(),
                clip_bounds: clip.to_array(),
                corner_radii: pill,
                bg_color: scheme.secondary_container.to_linear_f32_rgba(),
                ..Default::default()
            });
        }
        if s.guides {
            let color = scheme.outline_variant.to_linear_f32_rgba();
            for level in 1..row.level {
                let x = rect.x
                    + s.metrics.components().tree.row_padding
                    + (level - 1) as f32 * s.indent
                    + s.glyph() * 0.5;
                out.push(GpuPrimitiveInstance {
                    bounds: [x - 0.5, rect.y, 1.0, rect.height],
                    clip_bounds: clip.to_array(),
                    bg_color: color,
                    ..Default::default()
                });
            }
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let s = self.shared.borrow();
        let Some(row) = s.rows.position(self.node).and_then(|i| s.rows.get(i)) else {
            return;
        };
        let scheme = theme.scheme();
        let clip = clip.intersect(rect);
        let disabled = s.provider.is_disabled(row.id);
        let alpha = if disabled { 97 } else { 255 };
        let selected = s.selected.contains(&row.id);
        let ink = if selected {
            scheme.on_secondary_container
        } else {
            scheme.on_surface
        }
        .with_alpha(alpha);
        let mix = self.state_mix(&s, theme, rect.height);
        let local = self.item_style(&s);
        let ink = if crate::virtual_widgets::item_is_styled(&mix, &local) {
            crate::virtual_widgets::item_look(
                theme,
                md3_design::app_style::StyleSlot::DataRow,
                &local,
                &mix,
                rect.height,
                &crate::virtual_widgets::ItemRest {
                    selected,
                    radii: [0.0; 4],
                    fill: scheme.secondary_container,
                    layer: (scheme.on_surface, 0.0),
                },
                ink,
            )
            .content
        } else {
            ink
        }
        .to_linear_f32_rgba();
        let variant = scheme
            .on_surface_variant
            .with_alpha(alpha)
            .to_linear_f32_rgba();
        let glyph = s.glyph();
        let glyph_y = rect.y + (rect.height - glyph) * 0.5;
        let mut x = rect.x + s.content_x(&row);
        if row.loading {
            out.push(TextDrawCommand::vector_path(
                spinner_path(s.spinner),
                x,
                glyph_y,
                glyph as u32,
                scheme.primary.to_linear_f32_rgba(),
                clip.to_array(),
            ));
        } else if row.branch {
            let angle = (s.chevron_value(row.id) - 1.0) * std::f32::consts::FRAC_PI_2;
            out.push(TextDrawCommand::vector_path(
                chevron_path(angle),
                x,
                glyph_y,
                glyph as u32,
                variant,
                clip.to_array(),
            ));
        }
        x += glyph + 4.0;
        if s.checkboxes {
            let state = s.check_state(row.id);
            let (path, color) = match state {
                CheckState::Checked => (Md3IconPaths::CHECK_BOX, scheme.primary),
                CheckState::Indeterminate => {
                    (Md3IconPaths::INDETERMINATE_CHECK_BOX, scheme.primary)
                }
                CheckState::Unchecked => (
                    Md3IconPaths::CHECK_BOX_OUTLINE_BLANK,
                    scheme.on_surface_variant,
                ),
            };
            out.push(TextDrawCommand::vector_path(
                path,
                x,
                glyph_y,
                glyph as u32,
                color.with_alpha(alpha).to_linear_f32_rgba(),
                clip.to_array(),
            ));
            x += glyph + 8.0;
        }
        if let Some(icon) = s.provider.icon(row.id) {
            out.push(TextDrawCommand::vector_path(
                icon,
                x,
                glyph_y,
                glyph as u32,
                variant,
                clip.to_array(),
            ));
            x += glyph + 12.0;
        }
        let style = s.metrics.type_style(TypeRole::BodyLarge);
        let width = rect.x + rect.width - 12.0 - x;
        let label = ellipsize_weighted(&s.provider.label(row.id), style.size, style.weight, width);
        out.push(TextDrawCommand::styled(
            label,
            x,
            style.centered_baseline(rect.y, rect.height),
            &style,
            ink,
            clip.to_array(),
        ));
    }
}

/// What a click on a row hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RowPart {
    Chevron,
    Checkbox,
    Body,
}
