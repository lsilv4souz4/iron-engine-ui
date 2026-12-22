//! Widget for a result row (`PaletteRowWidget`).

use super::*;

#[derive(Debug)]
pub(super) struct PaletteRowWidget {
    pub(super) id: WidgetId,
    /// Key of the row this widget shows. The results list keeps rows by key
    /// across re-queries, so the position is looked up on every use.
    pub(super) key: u64,
    pub(super) state: Rc<RefCell<PaletteState>>,
    pub(super) metrics: UiMetrics,
    /// The row's keycaps in [`ShortcutStyle::Kbd`] (empty otherwise,
    /// or when the item has no shortcut that reads as a chord).
    pub(super) kbd: Vec<Box<dyn Widget>>,
}

/// Chord of a shortcut text: `Ctrl+Shift+P` (the [`KeyChord::parse`]
/// syntax) or the macOS symbols `⌃⌥⇧⌘` followed by a key name (`⇧⌘P`).
/// `⌃` and `⌘` both read as the action modifier, as in [`KeyChord`].
pub(super) fn chord_from_text(text: &str) -> Option<KeyChord> {
    if let Ok(chord) = KeyChord::parse(text) {
        return Some(chord);
    }
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    let mut rest = text.trim();
    while let Some(c) = rest.chars().next() {
        match c {
            '⌘' | '⌃' => ctrl = true,
            '⌥' => alt = true,
            '⇧' => shift = true,
            _ => break,
        }
        rest = rest.get(c.len_utf8()..).unwrap_or_default();
    }
    let key = KeyCode::from_name(rest)?;
    Some(KeyChord {
        key,
        ctrl,
        shift,
        alt,
    })
}

impl PaletteRowWidget {
    /// Current position of this row in the results, found by its key.
    pub(super) fn index_in(&self, state: &PaletteState) -> Option<usize> {
        state.keys.iter().position(|k| *k == self.key)
    }

    /// Keeps the keycaps in step with the item at `index`: mounts an
    /// [`Md3Kbd`] in [`ShortcutStyle::Kbd`] when the item has a chord, and
    /// nothing in [`ShortcutStyle::Text`].
    pub(super) fn sync_kbd(&mut self) {
        let (chord, platform) = {
            let state = self.state.borrow();
            let chord = match (
                state.shortcut_style,
                self.index_in(&state).and_then(|i| state.rows.get(i)),
            ) {
                (ShortcutStyle::Kbd, Some(PaletteRow::Item(item))) => {
                    item.shortcut.as_deref().and_then(chord_from_text)
                }
                _ => None,
            };
            (chord, state.platform)
        };
        let Some(chord) = chord else {
            self.kbd.clear();
            return;
        };
        let current = self
            .kbd
            .first_mut()
            .and_then(|w| w.as_any_mut().downcast_mut::<Md3Kbd>());
        match current {
            Some(kbd) => kbd.set_chord(chord),
            None => {
                self.kbd = vec![Box::new(
                    Md3Kbd::new(chord)
                        .with_size(KbdSize::Small)
                        .with_platform(platform),
                )];
            }
        }
    }

    /// Width taken by the keycaps on the right of the row, if any.
    fn kbd_width(&self) -> Option<f32> {
        self.kbd
            .first()
            .and_then(|w| w.as_any().downcast_ref::<Md3Kbd>())
            .map(Md3Kbd::measured_width)
    }
}

/// Splits `title` into (text, matched) runs from sorted byte offsets.
pub(super) fn runs<'a>(title: &'a str, positions: &[usize]) -> Vec<(&'a str, bool)> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut current = false;
    for (byte, _) in title.char_indices() {
        let matched = positions.binary_search(&byte).is_ok();
        if matched != current && byte > start {
            out.push((&title[start..byte], current));
            start = byte;
        }
        if matched != current {
            current = matched;
            start = byte;
        }
    }
    if start < title.len() {
        out.push((&title[start..], current));
    }
    out
}

impl Widget for PaletteRowWidget {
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
        self.metrics = ctx.ui_metrics;
        self.sync_kbd();
        if self.kbd.is_empty() {
            let style = FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0));
            return engine
                .create_flex_node(&style, ctx)
                .unwrap_or_else(|_| engine.fallback_leaf_node());
        }
        // Keycaps at the right end, vertically centered, where the shortcut
        // text would be.
        let style = FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0))
            .with_justify_content(iron_engine_core::layout::JustifyContent::FlexEnd)
            .with_align_items(iron_engine_core::layout::AlignItems::Center)
            .with_padding(0.0, 16.0, 0.0, 16.0);
        let children: Vec<iron_engine_core::layout::NodeId> = self
            .kbd
            .iter_mut()
            .map(|child| child.laid_out(engine, ctx))
            .collect();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &children);
        node
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.kbd
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.kbd
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let state = self.state.borrow();
        if state.active.is_none() || state.active != self.index_in(&state) {
            return;
        }
        let s = theme.scheme();
        out.push(GpuPrimitiveInstance {
            bounds: rect.inset(4.0, 2.0).to_array(),
            clip_bounds: clip.to_array(),
            corner_radii: iron_controls::widget_kit::style::corners(
                theme,
                md3_design::tokens::CornerRole::Medium,
                0.0,
            ),
            bg_color: s.secondary_container.to_linear_f32_rgba(),
            ..Default::default()
        });
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let state = self.state.borrow();
        let Some(row) = self.index_in(&state).and_then(|i| state.rows.get(i)) else {
            return;
        };
        let s = theme.scheme();
        let clip = clip.intersect(rect);
        match row {
            PaletteRow::Header(title) => {
                let style = self.metrics.type_style(TypeRole::LabelLarge);
                let baseline = rect.y + rect.height * 0.5 + style.size as f32 * (4.0 / 13.0);
                out.push(TextDrawCommand::styled(
                    title.clone(),
                    rect.x + 16.0,
                    baseline,
                    &style,
                    s.primary.to_linear_f32_rgba(),
                    clip.to_array(),
                ));
            }
            PaletteRow::Item(item) => {
                let active = state.active.is_some() && state.active == self.index_in(&state);
                let alpha = if item.enabled { 255 } else { 97 };
                let ink = if active {
                    s.on_secondary_container
                } else {
                    s.on_surface
                };
                let color = ink.with_alpha(alpha).to_linear_f32_rgba();
                let muted = s.on_surface_variant.with_alpha(alpha).to_linear_f32_rgba();
                let style = self.metrics.type_style(TypeRole::BodyLarge);
                let mut bold = style;
                bold.weight = 700;
                let small = self.metrics.type_style(TypeRole::LabelMedium);
                let baseline = rect.y + rect.height * 0.5 + style.size as f32 * (4.0 / 13.0);
                let mut x = rect.x + 16.0;
                if let Some(icon) = item.icon {
                    out.push(TextDrawCommand::icon(
                        icon,
                        x,
                        rect.y + (rect.height - 20.0) * 0.5,
                        20,
                        muted,
                        clip.to_array(),
                    ));
                }
                x += 32.0;
                // Right side: shortcut, and the section while searching.
                let mut right = rect.x + rect.width - 16.0;
                let mut trailing = Vec::new();
                match self.kbd_width() {
                    // The keycaps child paints the shortcut.
                    Some(width) => right -= width + 16.0,
                    None => {
                        if let Some(shortcut) = &item.shortcut {
                            trailing.push(shortcut.as_str());
                        }
                    }
                }
                if !state.query.trim().is_empty() {
                    trailing.push(item.section.as_str());
                }
                for text in trailing {
                    let width =
                        iron_engine_core::text::layout::TextLayout::shape_styled(text, &small)
                            .width;
                    right -= width;
                    out.push(TextDrawCommand::styled(
                        text.to_owned(),
                        right,
                        baseline,
                        &small,
                        muted,
                        clip.to_array(),
                    ));
                    right -= 16.0;
                }
                let title_clip = clip.intersect(LayoutRect::new(
                    x,
                    rect.y,
                    (right - x).max(0.0),
                    rect.height,
                ));
                for (text, strong) in runs(&item.title, &item.positions) {
                    let st = if strong { &bold } else { &style };
                    out.push(TextDrawCommand::styled(
                        text.to_owned(),
                        x,
                        baseline,
                        st,
                        color,
                        title_clip.to_array(),
                    ));
                    x += iron_engine_core::text::layout::TextLayout::shape_styled(text, st).width;
                }
            }
        }
    }
}
