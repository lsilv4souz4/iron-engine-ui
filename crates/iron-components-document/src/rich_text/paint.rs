//! Painting shared by [`Md3RichText`](super::Md3RichText) (and, through
//! it, by [`Md3Markdown`](super::Md3Markdown)) and by
//! [`Md3DocumentEditor`](crate::document::Md3DocumentEditor).
//!
//! Both draw the same block kinds with the same functions:
//! block backgrounds and frames (code, raw block, alert, quote, horizontal
//! rule, table cell), the marks of each span (inline code,
//! underline and link, strikethrough), the text color, the list and task
//! marker and the alert header (icon and title). This way the same input
//! comes out with the same primitives in both widgets.

use super::layout::{BlockGeom, Line, CODE_PAD, INDENT};
use super::{Block, BlockKind, MarkdownAlert, SpanStyle};
use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_controls::widget_kit::expressive_support::shape;
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::widget::TextDrawCommand;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::UiStrings;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::color::{Argb, DynamicScheme};

/// Thickness of the alert's colored border, in dp.
pub(crate) const ALERT_BORDER: f32 = 4.0;
/// Inner margin of the alert above and below, in dp.
pub(crate) const ALERT_PAD_Y: f32 = 12.0;
/// Inner margin of the alert between the border and the content (and on the other side),
/// in dp.
pub(crate) const ALERT_PAD_X: f32 = 16.0;
/// Size of the alert title icon, in dp.
pub(crate) const ALERT_ICON: f32 = 20.0;
/// Space between the icon and the title, in dp.
pub(crate) const ALERT_GAP: f32 = 8.0;
/// Space between the alert header and body, in dp.
pub(crate) const ALERT_HEADER_GAP: f32 = 4.0;

/// Role of the language text in the code block header.
pub(crate) const CODE_LABEL_ROLE: TypeRole = TypeRole::LabelMedium;
/// Indentation of the language text in the code block header.
pub(crate) const CODE_LABEL_PAD: f32 = 12.0;

/// Height of the header with the language above a fenced
/// code block in the editor.
pub(crate) fn code_header_height(metrics: &UiMetrics) -> f32 {
    metrics.type_style(CODE_LABEL_ROLE).line_height + 8.0
}

/// Height of the alert header (icon or title line, whichever is larger).
pub(crate) fn alert_header_height(metrics: &UiMetrics) -> f32 {
    ALERT_ICON.max(metrics.type_style(TypeRole::TitleSmall).line_height)
}

fn rect(bounds: [f32; 4], clip: LayoutRect, color: Argb) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds,
        clip_bounds: clip.to_array(),
        bg_color: color.to_linear_f32_rgba(),
        ..Default::default()
    }
}

/// Frame of a raw block (`surface_container_low` background with a thin
/// `outline_variant` border): the source text that is not edited as rich
/// text stays visibly separated.
pub(crate) fn raw_frame(
    bounds: LayoutRect,
    clip: LayoutRect,
    s: &DynamicScheme,
) -> GpuPrimitiveInstance {
    shape(
        bounds,
        clip,
        [8.0; 4],
        s.surface_container_low,
        s.outline_variant,
        1.0,
    )
}

/// Alert box: background of the kind's role and a 4 dp border on the
/// start side (right in RTL).
pub(crate) fn alert_frame(
    kind: MarkdownAlert,
    bounds: LayoutRect,
    clip: LayoutRect,
    rtl: bool,
    s: &DynamicScheme,
    out: &mut Vec<GpuPrimitiveInstance>,
) {
    out.push(shape(
        bounds,
        clip,
        [4.0; 4],
        kind.background_role().color(s),
        Argb::TRANSPARENT,
        0.0,
    ));
    let x = if rtl {
        bounds.x + bounds.width - ALERT_BORDER
    } else {
        bounds.x
    };
    out.push(shape(
        LayoutRect::new(x, bounds.y, ALERT_BORDER, bounds.height),
        clip,
        [0.0; 4],
        kind.color_role().color(s),
        Argb::TRANSPARENT,
        0.0,
    ));
}

/// Alert header in the box that starts at `bounds` (only `x`, `y` and
/// the width count): kind icon and title in the language of `strings`, in the color
/// of the kind's role; on the right side in RTL.
#[allow(clippy::too_many_arguments)]
pub(crate) fn alert_header(
    kind: MarkdownAlert,
    bounds: LayoutRect,
    rtl: bool,
    strings: &UiStrings,
    metrics: &UiMetrics,
    s: &DynamicScheme,
    clip: [f32; 4],
    out: &mut Vec<TextDrawCommand>,
) {
    let color = kind.color_role().color(s).to_linear_f32_rgba();
    let header = alert_header_height(metrics);
    let top = bounds.y + ALERT_PAD_Y;
    let style = metrics.type_style(TypeRole::TitleSmall);
    let title = kind.title(strings);
    let title_w =
        iron_engine_core::text::layout::TextLayout::shape_weighted(title, style.size, style.weight)
            .width;
    let (icon_x, title_x) = if rtl {
        let icon_x = bounds.x + bounds.width - ALERT_BORDER - ALERT_PAD_X - ALERT_ICON;
        (icon_x, icon_x - ALERT_GAP - title_w)
    } else {
        let icon_x = bounds.x + ALERT_BORDER + ALERT_PAD_X;
        (icon_x, icon_x + ALERT_ICON + ALERT_GAP)
    };
    if let Some(symbol) = md3_icons::find_symbol(kind.icon()) {
        out.push(TextDrawCommand::symbol(
            symbol.codepoint,
            md3_icons::MaterialSymbolStyle::Outlined,
            icon_x,
            top + (header - ALERT_ICON) * 0.5,
            ALERT_ICON.round() as u32,
            color,
            clip,
        ));
    }
    out.push(TextDrawCommand::styled(
        title,
        title_x,
        top + header * 0.5 + baseline_offset(style.size),
        &style,
        color,
        clip,
    ));
}

/// Marker of the first line of a list or task item.
pub(crate) fn list_marker(block: &Block) -> Option<String> {
    match block.kind {
        BlockKind::ListItem {
            ordered: true,
            number,
        } => Some(format!("{number}.")),
        BlockKind::ListItem { .. } => Some(
            match usize::from(block.depth) % 3 {
                0 => "•",
                1 => "◦",
                _ => "▪",
            }
            .to_owned(),
        ),
        BlockKind::TaskItem { checked } => Some(if checked { "☑" } else { "☐" }.to_owned()),
        _ => None,
    }
}

/// Text color of a span with style `st` in a block of kind `kind`.
pub(crate) fn text_color(st: &SpanStyle, kind: BlockKind, s: &DynamicScheme) -> Argb {
    st.color
        .map(|c| c.resolve(s))
        .unwrap_or(if st.link.is_some() {
            s.primary
        } else if st.raw {
            s.on_surface_variant
        } else if st.code || kind.is_code() {
            s.on_surface
        } else if kind == BlockKind::Quote {
            s.on_surface_variant
        } else {
            s.on_surface
        })
}

/// Color of the marks (underline, strikethrough) of a span.
fn mark_color(st: &SpanStyle, s: &DynamicScheme) -> Argb {
    st.color
        .map(|c| c.resolve(s))
        .unwrap_or(if st.link.is_some() {
            s.primary
        } else {
            s.on_surface
        })
}

/// Where and how to paint a rich-text layout.
#[derive(Clone, Copy)]
pub(crate) struct Painter<'a> {
    /// Color scheme.
    pub(crate) s: &'a DynamicScheme,
    /// Clip.
    pub(crate) clip: LayoutRect,
    /// Horizontal origin of the layout coordinates on screen.
    pub(crate) ox: f32,
    /// Vertical origin of the layout coordinates on screen.
    pub(crate) oy: f32,
    /// Layout width (RTL mirroring of markers and bars).
    pub(crate) width: f32,
    /// Width of the block backgrounds (code, raw, alert, rule).
    pub(crate) fill_width: f32,
    /// The fenced code block has, above the background, the header with
    /// the language (the layout reserved the space; editor).
    pub(crate) code_header: bool,
    /// Corner radius of code and raw block backgrounds (theme `Small`).
    pub(crate) block_corner: f32,
    /// Corner radius of inline marks (theme `ExtraSmall`).
    pub(crate) inline_corner: f32,
}

impl Painter<'_> {
    /// The block and inline corner radii the theme gives the rich text marks.
    pub(crate) fn corners(theme: &iron_engine_core::core::theme::ThemeManager) -> (f32, f32) {
        let shape = &theme.tokens().shape;
        (
            shape.radius(md3_design::tokens::CornerRole::Small, 0.0),
            shape.radius(md3_design::tokens::CornerRole::ExtraSmall, 0.0),
        )
    }
}

impl Painter<'_> {
    /// Background or frame of the block: code, raw block, alert, quote, horizontal
    /// rule and the line under the table cell.
    pub(crate) fn block_decoration(
        &self,
        block: &Block,
        geom: &BlockGeom,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let (ox, oy, s, clip) = (self.ox, self.oy, self.s, self.clip);
        let h = geom.bottom - geom.top;
        let top = oy + geom.top;
        match block.kind {
            BlockKind::CodeBlock | BlockKind::FencedCode(_) => {
                let x0 = (geom.indent - CODE_PAD).max(0.0);
                out.push(GpuPrimitiveInstance {
                    corner_radii: [self.block_corner; 4],
                    ..rect(
                        [ox + x0, top, self.fill_width - x0, h],
                        clip,
                        s.surface_container_high,
                    )
                });
            }
            BlockKind::Raw => {
                let x0 = (geom.indent - CODE_PAD).max(0.0);
                out.push(raw_frame(
                    LayoutRect::new(ox + x0, top, self.fill_width - x0, h),
                    clip,
                    s,
                ));
            }
            BlockKind::Rule => out.push(rect(
                [ox, top + h * 0.5, self.fill_width, 1.0],
                clip,
                s.outline_variant,
            )),
            BlockKind::TableCell { .. } => out.push(rect(
                [
                    ox + geom.indent,
                    oy + geom.bottom + 3.0,
                    self.fill_width - geom.indent,
                    1.0,
                ],
                clip,
                s.outline_variant,
            )),
            BlockKind::Alert(kind) => {
                let x0 = INDENT * f32::from(block.depth);
                alert_frame(
                    kind,
                    LayoutRect::new(ox + x0, top, self.fill_width - x0, h),
                    clip,
                    geom.rtl,
                    s,
                    out,
                );
            }
            BlockKind::Quote => {
                let x = if geom.rtl {
                    ox + self.width - geom.indent + 8.0
                } else {
                    ox + geom.indent - 12.0
                };
                out.push(rect([x, top, 4.0, h], clip, s.outline_variant));
            }
            _ => {}
        }
    }

    /// Marks of the spans on the block's lines `lines`: inline code
    /// background, underline (and link) and strikethrough.
    pub(crate) fn fragment_decorations(
        &self,
        block: &Block,
        geom: &BlockGeom,
        lines: &[Line],
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let (ox, oy, s, clip) = (self.ox, self.oy, self.s, self.clip);
        let lh = geom.style.line_height;
        for line in lines {
            for frag in &line.frags {
                let Some(span) = block.spans.get(frag.span) else {
                    continue;
                };
                let st = &span.style;
                let x = ox + frag.x;
                let color = mark_color(st, s);
                if st.code && !block.kind.is_code() {
                    out.push(GpuPrimitiveInstance {
                        corner_radii: [self.inline_corner; 4],
                        ..rect(
                            [x - 1.0, oy + line.top + 2.0, frag.width + 2.0, lh - 4.0],
                            clip,
                            s.surface_container_highest,
                        )
                    });
                }
                if st.underline || st.link.is_some() {
                    out.push(rect(
                        [x, oy + line.baseline + 2.0, frag.width, 1.0],
                        clip,
                        color,
                    ));
                }
                if st.strike {
                    out.push(rect(
                        [
                            x,
                            oy + line.baseline - geom.style.size as f32 * 0.3,
                            frag.width,
                            1.0,
                        ],
                        clip,
                        color,
                    ));
                }
            }
        }
    }

    /// Block text: list marker on the first line, alert
    /// header and the spans of the lines `lines`.
    pub(crate) fn block_text(
        &self,
        block: &Block,
        geom: &BlockGeom,
        lines: &[Line],
        strings: &UiStrings,
        metrics: &UiMetrics,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let (ox, oy, s) = (self.ox, self.oy, self.s);
        let clip = self.clip.to_array();
        if let (Some(marker), Some(first)) = (list_marker(block), lines.first()) {
            let x = if geom.rtl {
                ox + self.width - geom.indent + 6.0
            } else {
                ox + geom.indent - INDENT + 4.0
            };
            out.push(TextDrawCommand::styled(
                marker,
                x,
                oy + first.baseline,
                &geom.style,
                s.on_surface_variant.to_linear_f32_rgba(),
                clip,
            ));
        }
        if let BlockKind::FencedCode(lang) = block.kind {
            if self.code_header && !lang.is_empty() {
                // The language as in the Md3Markdown header.
                let style = metrics.type_style(CODE_LABEL_ROLE);
                let x0 = (geom.indent - CODE_PAD).max(0.0);
                let h = code_header_height(metrics);
                out.push(TextDrawCommand::styled(
                    lang.as_str().to_owned(),
                    ox + x0 + CODE_LABEL_PAD,
                    oy + geom.top - h + h * 0.5 + baseline_offset(style.size),
                    &style,
                    s.on_surface_variant.to_linear_f32_rgba(),
                    clip,
                ));
            }
        }
        if let BlockKind::Alert(kind) = block.kind {
            let x0 = INDENT * f32::from(block.depth);
            alert_header(
                kind,
                LayoutRect::new(ox + x0, oy + geom.top, self.fill_width - x0, 0.0),
                geom.rtl,
                strings,
                metrics,
                s,
                clip,
                out,
            );
        }
        for line in lines {
            for frag in &line.frags {
                let (Some(span), Some(piece)) = (
                    block.spans.get(frag.span),
                    geom.text.get(frag.range.clone()),
                ) else {
                    continue;
                };
                if piece.trim().is_empty() {
                    continue;
                }
                let color = text_color(&span.style, block.kind, s);
                out.push(
                    TextDrawCommand::text(
                        piece.to_owned(),
                        ox + frag.x,
                        oy + line.baseline,
                        geom.style.size,
                        color.to_linear_f32_rgba(),
                        clip,
                    )
                    .with_weight(frag.weight)
                    .with_italic(frag.italic),
                );
            }
        }
    }
}
