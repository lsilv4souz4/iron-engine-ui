//! Widget implementation of a section header.

use super::*;
use iron_engine_core::layout::engine::LayoutBoxes;

impl Widget for ExpansionHeader {
    iron_engine_core::retained_container!(retained, actions);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        // The theme's central state-layer opacities.
        let disabled = !self.interactive();
        if self.state.set_levels(ctx.state_layers, disabled) {
            self.retained.mark(Dirty::PAINT);
        }
        self.state.set_selected(self.expanded);
        let own = crate::widget_kit::style::StyleOverride::NONE;
        let restyled = match self.state_slot() {
            Some(slot) => self.state.sync_styles(slot, &own, ctx, disabled),
            None => self.state.sync_effects(ctx, &own),
        };
        if restyled {
            self.retained.mark(Dirty::PAINT);
        }
        let height = self
            .look
            .header_height(&self.metrics, self.supporting.is_some());
        let mut style = FlexDivStyle::row()
            .with_align_items(AlignItems::Center)
            .with_justify_content(JustifyContent::FlexEnd)
            .with_gap(8.0);
        style.min_height = CssValue::Dp(height);
        style.flex_shrink = 0.0;
        style.padding_left = CssValue::Dp(INSET_DP);
        style.padding_right = CssValue::Dp(self.trailing_space());
        let key = RetainedContainer::children_key(&self.actions);
        if self.retained.clean(&self.actions) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_nodes.clear();
        for action in &mut self.actions {
            let node = action.laid_out(engine, ctx);
            self.child_nodes.push(node);
        }
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &self.child_nodes);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let mut again = false;
        let mut left = f32::MAX;
        let origin = boxes.get(&self.id).map_or(0.0, |r| r.x);
        for action in &mut self.actions {
            again |= action.prepare_layout(boxes);
            if let Some(r) = boxes.get(&action.id()) {
                left = left.min(r.x - origin);
            }
        }
        self.actions_left.set(left);
        again
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        if self.look == ExpansionLook::Fieldset {
            // The legend (and the chevron) interrupt the outline's top edge.
            let legend = LayoutRect::new(rect.x + 12.0, rect.y, self.legend_width(), rect.height);
            out.push(shape(
                legend,
                clip,
                [0.0; 4],
                s.surface,
                Argb::TRANSPARENT,
                0.0,
            ));
            if self.toggleable {
                let chevron = self.chevron_rect(rect);
                out.push(shape(
                    chevron.inset(-4.0, 0.0),
                    clip,
                    [0.0; 4],
                    s.surface,
                    Argb::TRANSPARENT,
                    0.0,
                ));
            }
        }
        let radius = crate::widget_kit::style::resolve(
            theme,
            self.look.slot(),
            &crate::widget_kit::style::StyleOverride::NONE,
            rect.height,
        )
        .radii
        .to_array()[0];
        let mix = self.state_mix(theme, rect.height);
        if !mix.is_empty() {
            // The header paints no background of its own: the fill and the
            // border of the state go under the layer.
            out.extend(mix.part(rect, clip, [radius; 4], None, 1.0));
        }
        out.extend(self.state.styled_instance(
            theme,
            &mix,
            rect.to_array(),
            radius,
            s.on_surface,
            clip,
        ));
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let (content, variant) = if self.disabled {
            (
                disabled_content_with(s.on_surface, &theme.state_layers()),
                disabled_content_with(s.on_surface, &theme.state_layers()),
            )
        } else {
            (s.on_surface, s.on_surface_variant)
        };
        let mix = self.state_mix(theme, rect.height);
        let (content, variant) = (mix.content(content), mix.content(variant));
        let text_clip = clip.intersect(rect);
        if let Some(codepoint) = self
            .leading
            .filter(|_| md3_icons::MaterialSymbolStyle::Outlined.is_available())
            .filter(|_| self.look != ExpansionLook::Disclosure)
        {
            out.push(TextDrawCommand::symbol(
                codepoint,
                md3_icons::MaterialSymbolStyle::Outlined,
                rect.x + INSET_DP,
                rect.y + (rect.height - ICON_DP) * 0.5,
                ICON_DP as u32,
                variant.to_linear_f32_rgba(),
                text_clip.to_array(),
            ));
        }
        let title = self.metrics.type_style(self.look.title_role());
        let x = self.title_x(rect);
        let right = if self.look == ExpansionLook::Fieldset {
            rect.x + rect.width - self.trailing_space()
        } else {
            let actions = self.actions_left.get();
            let end = rect.width - self.trailing_space();
            rect.x + actions.min(end) - 8.0
        };
        let width = (right - x).max(1.0);
        let support = self
            .supporting
            .as_ref()
            .map(|t| (t, self.metrics.type_style(TypeRole::BodyMedium)));
        let block = title.line_height + support.as_ref().map_or(0.0, |(_, s)| s.line_height);
        let top = rect.y + (rect.height - block) * 0.5;
        let shown = ellipsize_weighted(&self.title, title.size, title.weight, width);
        out.push(TextDrawCommand::styled(
            shown,
            x,
            title.centered_baseline(top, title.line_height),
            &title,
            content.to_linear_f32_rgba(),
            text_clip.to_array(),
        ));
        if let Some((text, style)) = support {
            let shown = ellipsize_weighted(text, style.size, style.weight, width);
            out.push(TextDrawCommand::styled(
                shown,
                x,
                style.centered_baseline(top + title.line_height, style.line_height),
                &style,
                variant.to_linear_f32_rgba(),
                text_clip.to_array(),
            ));
        }
        if self.toggleable {
            let chevron = self.chevron_rect(rect);
            out.push(TextDrawCommand::vector_path(
                chevron_path(self.chevron_angle()),
                chevron.x,
                chevron.y,
                ICON_DP as u32,
                variant.to_linear_f32_rgba(),
                text_clip.to_array(),
            ));
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let interactive = self.interactive();
        if interactive && self.in_group {
            if let Some(key) = KeyCode::from_event(event).filter(|k| {
                matches!(
                    k,
                    KeyCode::ArrowUp | KeyCode::ArrowDown | KeyCode::Home | KeyCode::End
                )
            }) {
                self.pending = Some(HeaderAction::Key(key));
                return EventResponse::Consumed;
            }
        }
        let (response, activate) = self.state.control_event(!interactive, event, rect);
        if activate {
            crate::widget_kit::feedback::tap();
            self.pending = Some(HeaderAction::Toggle);
        }
        if response != EventResponse::Ignored {
            self.retained.mark(Dirty::PAINT);
        }
        response
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.actions
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.actions
    }

    fn is_focusable(&self) -> bool {
        self.interactive()
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // The header's state layer is painted with the look's corner radius.
        iron_engine_core::core::widget::FocusRing::slot(theme, rect, self.look.slot())
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        let disabled = !self.interactive();
        self.state.set_reduced_motion(reduced, disabled);
        self.retained.mark(Dirty::PAINT);
        for action in &mut self.actions {
            action.set_reduced_motion(reduced);
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        let disabled = !self.interactive();
        self.state.set_selected(self.expanded);
        let mut active = self.state.tick(dt, disabled);
        if active {
            // The state layer moved: the retained paint must be redone, or
            // the hover fades in only when something else repaints.
            self.retained.mark(Dirty::PAINT);
        }
        for action in &mut self.actions {
            active |= tick_child(action.as_mut(), dt);
        }
        active
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        if self.toggleable {
            Some(
                AccessibleNode::new(self.id, AccessibilityRole::Button, rect)
                    .with_label(self.title.clone())
                    .with_description(self.supporting.clone())
                    .with_expanded(self.expanded)
                    .with_controls(vec![self.controls])
                    .with_focusable(!self.disabled)
                    .with_focused(self.state.focused && !self.disabled)
                    .with_disabled(self.disabled),
            )
        } else if self.look == ExpansionLook::Fieldset {
            // The legend names the fieldset group; no node of its own.
            None
        } else {
            Some(
                AccessibleNode::new(self.id, AccessibilityRole::Heading, rect)
                    .with_label(self.title.clone())
                    .with_level(3),
            )
        }
    }
}

// --------------------------------------------------------------------- body
