//! Painting of the cascading menus: surfaces, items, levels and texts.

use md3_design::color::Argb;

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::TextDrawCommand;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::menu::{Md3MenuItem, MenuItemKind};
use super::menu_cascade::*;
use crate::widget_kit::expressive_support::{
    shape, state_layer, styled_label_command, styled_text_width,
};

/// Glyph size of the fallback marks drawn without the symbol font, in dp.
const FALLBACK_MARK_DP: f32 = 10.0;

/// M3 menu surface: `surface_container`, elevation level 2, corners
/// `corner` (token `menu-container-corner`), with the instance's `local` style
/// over the slot. A static menu keeps its flat, outline-free look unless
/// `local` sets the border or the elevation itself.
pub(crate) fn paint_surface(
    rect: LayoutRect,
    clip: LayoutRect,
    theme: &ThemeManager,
    elevated: bool,
    local: &crate::widget_kit::style::StyleOverride,
    marks: &crate::widget_kit::glass_chrome::SurfaceMarks,
    out: &mut Vec<GpuPrimitiveInstance>,
) {
    use crate::widget_kit::style::StyleOverride;
    use md3_design::app_style::{BorderRole, StyleSlot};
    // A static menu (inside a layout) is flat and has no outline.
    let local = if elevated {
        *local
    } else {
        StyleOverride {
            border: local.border.or(Some((BorderRole::Transparent, 0.0))),
            // style-variant: separator line and explicit no-shadow override
            elevation: local
                .elevation
                .or(Some(md3_design::tokens::Elevation::Level0)),
            ..*local
        }
    };
    let r = crate::widget_kit::style::resolve(theme, StyleSlot::Menu, &local, rect.height);
    // Only a floating menu is a glass surface; a static one is content.
    if elevated {
        marks.mark(out.len());
    }
    out.push(crate::widget_kit::style::paint_surface(
        theme, &r, rect, clip, 1.0,
    ));
}

/// Interaction state of an item (M3 state layers).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ItemState {
    /// Pointer over the item, or the item whose submenu is open.
    pub hovered: bool,
    /// Item lit by the keyboard: focus layer and focus ring.
    pub focus_visible: bool,
    /// Pointer pressed over the item.
    pub pressed: bool,
}

/// Opacity of the M3 state layer (pressed > focus > hover), from the theme's
/// central opacities.
pub(crate) fn state_opacity(st: ItemState, theme: &ThemeManager) -> f32 {
    theme
        .state_layers()
        .interaction(false, st.pressed, st.focus_visible, st.hovered)
}

/// Color of an item label: `on_surface`, `error` (destructive) or
/// `on_surface` at 38% (disabled).
pub(crate) fn label_color(item: &Md3MenuItem, theme: &ThemeManager) -> Argb {
    let s = theme.scheme();
    if item.is_disabled {
        s.on_surface.with_alpha(97)
    } else if item.is_destructive {
        s.error
    } else {
        s.on_surface
    }
}

/// Color of the icons and trailing text: `on_surface_variant` (38% disabled).
pub(crate) fn icon_color(item: &Md3MenuItem, theme: &ThemeManager) -> Argb {
    let s = theme.scheme();
    if item.is_disabled {
        s.on_surface.with_alpha(97)
    } else if item.is_destructive {
        s.error
    } else {
        s.on_surface_variant
    }
}

/// Primitives of an item (painter shared by `Md3ContextMenu`
/// and by the cascading menus): 1dp divider at full width, state
/// layer the size of the item (no corners, as in M3), focus ring following
/// the item shape, and the fallback mark without the symbol font.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_item(
    item: &Md3MenuItem,
    r: LayoutRect,
    lead: f32,
    mm: &MenuMetrics,
    theme: &ThemeManager,
    clip: LayoutRect,
    st: ItemState,
    rtl: bool,
    out: &mut Vec<GpuPrimitiveInstance>,
) {
    let s = theme.scheme();
    if item.is_separator() {
        let line = LayoutRect::new(r.x, r.y + (r.height - 1.0) * 0.5, r.width, 1.0);
        out.push(shape(
            line,
            clip,
            [0.0; 4],
            s.outline_variant, // style-variant: separator line and explicit no-shadow override
            Argb::TRANSPARENT,
            0.0,
        ));
        return;
    }
    if !item.is_disabled {
        let opacity = state_opacity(st, theme);
        if opacity > 0.0 {
            let mut p = shape(r, clip, [0.0; 4], Argb::TRANSPARENT, Argb::TRANSPARENT, 0.0);
            p.state_color = state_layer(s.on_surface, opacity);
            out.push(p);
        }
        if st.focus_visible {
            // Same stroke as the central focus ring, on the item's own shape.
            out.push(crate::widget_kit::expressive_support::focus_ring_shape(
                r, clip, [0.0; 4], theme,
            ));
        }
    }
    let symbols = md3_icons::MaterialSymbolStyle::Outlined.is_available();
    if item.checked && lead > 0.0 && !symbols {
        // Without the symbol font: a filled dot (radio) or square (check).
        let size = FALLBACK_MARK_DP;
        let b = mm.lead_box(r);
        let mark = mirror(
            LayoutRect::new(
                b.x + (b.width - size) * 0.5,
                b.y + (b.height - size) * 0.5,
                size,
                size,
            ),
            r,
            rtl,
        );
        let radius = if item.kind == MenuItemKind::Radio {
            size * 0.5
        } else {
            2.0
        };
        out.push(shape(
            mark,
            clip,
            [radius; 4],
            icon_color(item, theme),
            Argb::TRANSPARENT,
            0.0,
        ));
    }
}

fn symbol_command(
    name: &str,
    b: LayoutRect,
    color: Argb,
    clip: LayoutRect,
) -> Option<TextDrawCommand> {
    if !md3_icons::MaterialSymbolStyle::Outlined.is_available() {
        return None;
    }
    let sym = md3_icons::find_symbol(name)?;
    Some(TextDrawCommand::symbol(
        sym.codepoint,
        md3_icons::MaterialSymbolStyle::Outlined,
        b.x,
        b.y,
        b.height.round().max(1.0) as u32,
        color.to_linear_f32_rgba(),
        clip.to_array(),
    ))
}

/// Texts and symbols of an item: leading icon (or the `check` mark
/// of checked checkboxes and radios), label (wrapped onto several lines when
/// `wrap`), and, aligned to the end, shortcut, trailing icon and submenu arrow.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_item_text(
    item: &Md3MenuItem,
    r: LayoutRect,
    lead: f32,
    mm: &MenuMetrics,
    theme: &ThemeManager,
    clip: LayoutRect,
    rtl: bool,
    wrapped: Option<&[String]>,
    out: &mut Vec<TextDrawCommand>,
) {
    if item.is_separator() || r.intersect(clip).is_empty() {
        return;
    }
    let item_clip = r.intersect(clip);
    let color = label_color(item, theme);
    let icon = icon_color(item, theme);
    // Leading slot.
    let lead_name =
        if item.checked && matches!(item.kind, MenuItemKind::Check | MenuItemKind::Radio) {
            Some("check")
        } else {
            item.leading_icon.as_deref()
        };
    if let (Some(name), true) = (lead_name, lead > 0.0) {
        let b = mirror(mm.lead_box(r), r, rtl);
        if let Some(cmd) = symbol_command(name, b, icon, item_clip) {
            out.push(cmd);
        }
    }
    // Label: wrapped by the caller (`Md3ContextMenu` measured its
    // rows once), or on one line.
    let label_box = mirror(mm.label_box(item, r, lead), r, rtl);
    let label_clip = label_box.intersect(clip);
    let lh = mm.label.line_height;
    let label_lines = wrapped.map_or(1, <[String]>::len).max(1) as f32;
    // The label (and the supporting line under it) centered as a block.
    let top = r.y + (r.height - label_lines * lh - mm.supporting_height(item)) * 0.5;
    if let Some(text) = &item.supporting_text {
        let row = LayoutRect::new(
            r.x,
            top + label_lines * lh,
            r.width,
            mm.supporting.line_height,
        );
        let x = if rtl {
            label_box.x + label_box.width - styled_text_width(text, &mm.supporting)
        } else {
            label_box.x
        };
        out.push(styled_label_command(
            text,
            x,
            row,
            &mm.supporting,
            icon,
            label_clip,
        ));
    }
    if let Some(lines) = wrapped {
        for (n, line) in lines.iter().enumerate() {
            let row = LayoutRect::new(r.x, top + n as f32 * lh, r.width, lh);
            let x = if rtl {
                label_box.x + label_box.width - styled_text_width(line, &mm.label)
            } else {
                label_box.x
            };
            out.push(styled_label_command(
                line, x, row, &mm.label, color, label_clip,
            ));
        }
    } else {
        let text = parse_mnemonic(&item.label).text;
        let x = if rtl {
            label_box.x + label_box.width - styled_text_width(&text, &mm.label)
        } else {
            label_box.x
        };
        // Without a supporting line the label is centered in the row, as before.
        let row = if item.supporting_text.is_some() {
            LayoutRect::new(r.x, top, r.width, lh)
        } else {
            r
        };
        out.push(styled_label_command(
            &text, x, row, &mm.label, color, label_clip,
        ));
    }
    // Trailing elements, from the end of the row: arrow, icon, shortcut.
    let mut end = r.x + r.width - mm.inset;
    let icon_box = |end: f32| {
        mirror(
            LayoutRect::new(
                end - mm.icon,
                r.y + (r.height - mm.icon) * 0.5,
                mm.icon,
                mm.icon,
            ),
            r,
            rtl,
        )
    };
    if item.has_submenu() {
        let b = icon_box(end);
        let name = if rtl { "arrow_left" } else { "arrow_right" };
        match symbol_command(name, b, icon, item_clip) {
            Some(cmd) => out.push(cmd),
            None => {
                let glyph = if rtl { "‹" } else { "›" };
                let w = styled_text_width(glyph, &mm.label);
                out.push(styled_label_command(
                    glyph,
                    b.x + (b.width - w) * 0.5,
                    r,
                    &mm.label,
                    icon,
                    item_clip,
                ));
            }
        }
        end -= mm.icon + mm.trailing_gap;
    }
    if let Some(name) = &item.trailing_icon {
        if let Some(cmd) = symbol_command(name, icon_box(end), icon, item_clip) {
            out.push(cmd);
        }
        end -= mm.icon + mm.trailing_gap;
    }
    if let Some(sc) = &item.shortcut {
        let w = styled_text_width(sc, &mm.label);
        let b = mirror(LayoutRect::new(end - w, r.y, w, r.height), r, rtl);
        out.push(styled_label_command(sc, b.x, r, &mm.label, icon, item_clip));
    }
}

/// Painting parameters of a level.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LevelPaint {
    pub rect: LayoutRect,
    pub hovered: Option<usize>,
    /// Item whose submenu is open (stays lit).
    pub open_child: Option<usize>,
    pub show_mnemonics: bool,
    pub elevated: bool,
    /// Scroll of the level (see [`scrolled`]).
    pub scroll: f32,
    /// The lit item came from the keyboard (focus layer and ring).
    pub focus_visible: bool,
    /// Text direction.
    pub rtl: bool,
    /// The instance's style over the `Menu` slot.
    pub style: crate::widget_kit::style::StyleOverride,
    /// Paint the level's own container. A level that sits inside a surface
    /// painted by its owner (the columns of the mega menu panel) leaves it
    /// out, so a translucent or glass panel is not covered.
    pub container: bool,
}

/// Surface, items (shared painter) and underline of the mnemonics.
pub(crate) fn paint_level(
    items: &[Md3MenuItem],
    lp: LevelPaint,
    mm: &MenuMetrics,
    theme: &ThemeManager,
    clip: LayoutRect,
    marks: &crate::widget_kit::glass_chrome::SurfaceMarks,
    out: &mut Vec<GpuPrimitiveInstance>,
) {
    let s = theme.scheme();
    let clip = clip.intersect(lp.rect);
    if lp.container {
        paint_surface(lp.rect, clip, theme, lp.elevated, &lp.style, marks, out);
    }
    let lead = mm.lead(items);
    let content = scrolled(items, lp.rect, mm, lp.scroll);
    // A level taller than its box shows where the scroll is.
    if let Some(thumb) = scroll_thumb(lp.rect, content_height(items, mm), lp.scroll, lp.rtl) {
        out.push(shape(
            thumb,
            clip,
            [2.0; 4],
            s.on_surface_variant.with_alpha(110),
            Argb::TRANSPARENT,
            0.0,
        ));
    }
    for (i, (item, r)) in items.iter().zip(item_rects(items, content, mm)).enumerate() {
        let lit = lp.hovered == Some(i);
        let st = ItemState {
            hovered: lit || lp.open_child == Some(i),
            focus_visible: lit && lp.focus_visible,
            pressed: false,
        };
        paint_item(item, r, lead, mm, theme, clip, st, lp.rtl, out);
        if lp.show_mnemonics && !item.is_separator() {
            let m = parse_mnemonic(&item.label);
            if let (Some(index), Some(ch)) =
                (m.index, m.index.and_then(|ix| m.text[ix..].chars().next()))
            {
                let b = mm.label_box(item, r, lead);
                let x = b.x + styled_text_width(&m.text[..index], &mm.label);
                let w = styled_text_width(&ch.to_string(), &mm.label);
                let y = r.y + r.height * 0.5 + mm.label.line_height * 0.5 - 2.0;
                let color = if item.is_disabled {
                    s.on_surface.with_alpha(97)
                } else {
                    s.on_surface
                };
                out.push(shape(
                    mirror(LayoutRect::new(x, y, w.max(1.0), 1.0), r, lp.rtl),
                    clip,
                    [0.0; 4],
                    color,
                    Argb::TRANSPARENT,
                    0.0,
                ));
            }
        }
    }
}

/// Labels, shortcuts, icons, submenu arrows and marks of a level.
pub(crate) fn paint_level_text(
    items: &[Md3MenuItem],
    lp: LevelPaint,
    mm: &MenuMetrics,
    theme: &ThemeManager,
    clip: LayoutRect,
    out: &mut Vec<TextDrawCommand>,
) {
    let clip = clip.intersect(lp.rect);
    let lead = mm.lead(items);
    let content = scrolled(items, lp.rect, mm, lp.scroll);
    for (item, r) in items.iter().zip(item_rects(items, content, mm)) {
        paint_item_text(item, r, lead, mm, theme, clip, lp.rtl, None, out);
    }
}

/// Paints levels `from..` of an open cascade, one per rectangle of
/// `rects`; `elevated(depth)` says whether the level has a shadow.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_cascade(
    roots: &[Md3MenuItem],
    cascade: &MenuCascade,
    rects: &[LayoutRect],
    from: usize,
    show_mnemonics: bool,
    elevated: impl Fn(usize) -> bool,
    style: &crate::widget_kit::style::StyleOverride,
    mm: &MenuMetrics,
    theme: &ThemeManager,
    clip: LayoutRect,
    marks: &crate::widget_kit::glass_chrome::SurfaceMarks,
    out: &mut Vec<GpuPrimitiveInstance>,
) {
    for (depth, r) in rects.iter().enumerate().skip(from) {
        let Some(&level) = cascade.levels.get(depth) else {
            continue;
        };
        paint_level(
            items_at(roots, &cascade.path(depth)),
            LevelPaint {
                rect: *r,
                hovered: level.hovered,
                open_child: cascade.levels.get(depth + 1).map(|l| l.parent),
                show_mnemonics,
                elevated: elevated(depth),
                scroll: level.scroll,
                focus_visible: cascade.keyboard,
                rtl: cascade.rtl,
                style: *style,
                container: true,
            },
            mm,
            theme,
            clip,
            marks,
            out,
        );
    }
}

/// Text of levels `from..` of an open cascade (counterpart of [`paint_cascade`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_cascade_text(
    roots: &[Md3MenuItem],
    cascade: &MenuCascade,
    rects: &[LayoutRect],
    from: usize,
    mm: &MenuMetrics,
    theme: &ThemeManager,
    clip: LayoutRect,
    out: &mut Vec<TextDrawCommand>,
) {
    for (depth, r) in rects.iter().enumerate().skip(from) {
        let Some(&level) = cascade.levels.get(depth) else {
            continue;
        };
        paint_level_text(
            items_at(roots, &cascade.path(depth)),
            LevelPaint {
                rect: *r,
                hovered: level.hovered,
                open_child: None,
                show_mnemonics: false,
                elevated: false,
                scroll: level.scroll,
                focus_visible: cascade.keyboard,
                rtl: cascade.rtl,
                style: Default::default(),
                container: true,
            },
            mm,
            theme,
            clip,
            out,
        );
    }
}
