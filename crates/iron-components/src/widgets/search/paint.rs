//! Painting of `Md3SearchBar`.

use super::*;
use iron_controls::widget_kit::expressive_support::baseline_offset;

impl Md3SearchBar {
    pub(super) fn draw(
        &self,
        header: LayoutRect,
        view: LayoutRect,
        expanded: bool,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let none = Argb::TRANSPARENT;
        let radius = match (expanded, self.variant) {
            (true, SearchViewVariant::FullScreen) => 0.0,
            (true, SearchViewVariant::Docked) => self.sizes().docked_corner_radius,
            (false, _) => header.height * 0.5,
        };
        let container = if self.disabled {
            super::super::expressive_support::disabled_container_with(
                s.on_surface,
                &theme.state_layers(),
            )
        } else {
            s.surface_container_high
        };
        let (look, mix) = self.look(theme, header.height, container, radius, s.on_surface);
        let (border, border_width) = look.border.unwrap_or((none, 0.0));
        let mut surface = shape(view, clip, look.radii, look.fill, border, border_width);
        if look.elevation != md3_design::tokens::Elevation::Level0 {
            surface = surface.with_elevation(look.elevation);
        }
        out.push(surface);
        let inner = clip.intersect(view);
        let opacity = mix.layer_opacity(
            InteractionFlags {
                hovered: self.hovered.is_some() && !expanded,
                pressed: false,
                focused: self.focused && !expanded,
            }
            .opacity_with(self.disabled, &theme.state_layers()),
        );
        if opacity > 0.0 {
            let mut p = shape(header, inner, look.radii, none, none, 0.0);
            p.state_color = state_layer(mix.layer_color(look.content), opacity);
            out.push(p);
        }
        let mut buttons: Vec<(Part, LayoutRect)> = self.trailing(header, expanded);
        if expanded && self.variant == SearchViewVariant::FullScreen {
            buttons.push((Part::Leading, self.leading_rect(header)));
        }
        for (part, r) in buttons {
            let flags = InteractionFlags {
                hovered: self.hovered == Some(part),
                pressed: self.pressed == Some(part),
                focused: false,
            };
            let o = flags.opacity_with(self.disabled, &theme.state_layers());
            if o > 0.0 {
                let mut p = shape(r, inner, [r.height * 0.5; 4], none, none, 0.0);
                p.state_color = state_layer(s.on_surface_variant, o);
                out.push(p);
            }
            if let Part::Action(i) = part {
                if self.actions.get(i).is_some_and(|a| a.avatar.is_some()) {
                    let a = centered(r, self.sizes().avatar_size, self.sizes().avatar_size);
                    out.push(shape(
                        a,
                        inner,
                        [a.height * 0.5; 4],
                        s.primary_container,
                        none,
                        0.0,
                    ));
                }
            }
        }
        if expanded {
            if self.suggestions > 0 {
                let y = header.y + header.height;
                let line = LayoutRect::new(view.x, y, view.width, 1.0);
                out.push(shape(line, inner, [0.0; 4], s.outline, none, 0.0));
            }
            if self.focused && !self.in_list {
                let text = self.text_rect(header, true);
                let h = self.metrics.type_style(TypeRole::BodyLarge).line_height;
                let shift = self.text_shift(text);
                let top = header.y + (header.height - h) * 0.5;
                let text_clip = inner.intersect(text);
                // Selection with the same highlight as the text field.
                let range = self.edit.selection();
                if range.start != range.end {
                    let x0 = self.x_of(range.start.col);
                    let x1 = self.x_of(range.end.col);
                    out.push(shape(
                        LayoutRect::new(text.x + x0 - shift, top, x1 - x0, h),
                        text_clip,
                        [0.0; 4],
                        s.primary.with_alpha(45),
                        none,
                        0.0,
                    ));
                }
                let caret_x = text.x + self.caret_offset() - shift;
                if self.blink.visible() {
                    let caret = LayoutRect::new(caret_x, top, CARET_WIDTH, h);
                    out.push(shape(caret, text_clip, [0.0; 4], s.primary, none, 0.0));
                }
                // IME composition underline, like in the text field.
                if let Some(preedit) = self.edit.preedit() {
                    let style = self.metrics.type_style(TypeRole::BodyLarge);
                    let w = styled_text_width(preedit, &style).max(8.0);
                    out.push(shape(
                        LayoutRect::new(caret_x, top + h - 1.0, w, 1.5),
                        text_clip,
                        [0.0; 4],
                        s.secondary,
                        none,
                        0.0,
                    ));
                }
            }
        }
    }

    pub(super) fn draw_text(
        &self,
        header: LayoutRect,
        expanded: bool,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let style = self.metrics.type_style(TypeRole::BodyLarge);
        let icon = self.sizes().icon_size;
        let inner = clip.intersect(header);
        // The fill and the corner do not change the content color.
        let ink = |c: Argb| {
            let own = if self.disabled {
                disabled_content_with(s.on_surface, &theme.state_layers())
            } else {
                c
            };
            self.look(theme, header.height, Argb::TRANSPARENT, 0.0, own)
                .0
                .content
        };
        let lead = self.leading_rect(header);
        let lead_icon = if expanded && self.variant == SearchViewVariant::FullScreen {
            Md3IconPaths::ARROW_BACK
        } else {
            self.leading_icon
        };
        let b = centered(lead, icon, icon);
        out.push(TextDrawCommand::icon(
            lead_icon,
            b.x,
            b.y,
            icon as u32,
            ink(s.on_surface).to_linear_f32_rgba(),
            inner.to_array(),
        ));
        for (part, r) in self.trailing(header, expanded) {
            let b = centered(r, icon, icon);
            match part {
                Part::Clear => out.push(TextDrawCommand::icon(
                    Md3IconPaths::CLOSE,
                    b.x,
                    b.y,
                    icon as u32,
                    ink(s.on_surface_variant).to_linear_f32_rgba(),
                    inner.to_array(),
                )),
                Part::Action(i) => {
                    let action = self.actions.get(i);
                    if let Some(path) = action.and_then(|a| a.icon) {
                        out.push(TextDrawCommand::icon(
                            path,
                            b.x,
                            b.y,
                            icon as u32,
                            ink(s.on_surface_variant).to_linear_f32_rgba(),
                            inner.to_array(),
                        ));
                    } else if let Some(text) = action.and_then(|a| a.avatar.as_ref()) {
                        let small = self.metrics.type_style(TypeRole::BodyMedium);
                        let w = styled_text_width(text, &small);
                        out.push(TextDrawCommand::styled(
                            text.clone(),
                            r.x + (r.width - w) * 0.5,
                            r.y + r.height * 0.5 + baseline_offset(small.size),
                            &small,
                            s.on_primary_container.to_linear_f32_rgba(),
                            inner.to_array(),
                        ));
                    }
                }
                _ => {}
            }
        }
        let text = self.text_rect(header, expanded);
        if expanded && self.focused && !self.in_list {
            if let Some(preedit) = self.edit.preedit() {
                out.push(styled_label_command(
                    preedit,
                    text.x + self.caret_offset() - self.text_shift(text),
                    text,
                    &style,
                    s.primary,
                    inner.intersect(text),
                ));
            }
        }
        let query = self.edit.line(0);
        if query.is_empty() && self.edit.preedit().is_some() {
            // The composition occupies the empty field: no placeholder underneath.
        } else if query.is_empty() {
            let placeholder = iron_engine_core::text::layout::ellipsize_weighted(
                &self.placeholder,
                style.size,
                style.weight,
                text.width,
            );
            out.push(styled_label_command(
                &placeholder,
                text.x,
                text,
                &style,
                ink(s.on_surface_variant),
                inner,
            ));
        } else {
            let shift = if expanded { self.text_shift(text) } else { 0.0 };
            let shown = if expanded {
                query.to_owned()
            } else {
                iron_engine_core::text::layout::ellipsize_weighted(
                    query,
                    style.size,
                    style.weight,
                    text.width,
                )
            };
            out.push(styled_label_command(
                &shown,
                text.x - shift,
                text,
                &style,
                ink(s.on_surface),
                inner.intersect(text),
            ));
        }
    }
}
