//! Global evaluation: contrast rules over the drawn scene.
//!
//! The tree rules of [`audit`](super::audit()) see roles, labels and boxes,
//! never colours. [`SceneSamples`] takes what a frame painted (fills, text,
//! borders and focus rings, icons) and [`audit_scene`] adds two WCAG 2.2 AA
//! rules to the tree's report:
//!
//! - `low-contrast-text` (1.4.3): text below 4.5:1, or 3:1 when large;
//! - `low-contrast-nontext` (1.4.11): a border, focus ring or icon below 3:1
//!   against what is next to it.
//!
//! A sample over a disabled node is not judged (both criteria exempt
//! inactive controls).
//!
//! The rules read flat fills only. A vector scene (a gradient, a chart, an
//! illustration) or a texture (an image, a video frame) has no single colour
//! to read, so a text or mark over one is **not judged**: measuring it against
//! the fill underneath the picture would report a contrast nobody sees.
//! [`SceneSamples::with_unread_areas`] records those areas.

use super::audit::{audit, AuditConfig, AuditReport, Finding, Rule};
use super::contrast::{
    background_at, check_contrast, contrast_ratio, estimate_text_rect, text_sample_point,
    PaintedRect, TextSample,
};
use super::snapshot::{Rect, Snapshot};
use crate::core::widget::TextDrawCommand;
use crate::layout::LayoutRect;
use crate::scene::instance::GpuPrimitiveInstance;
use crate::scene::paint::PaintCommand;
use crate::scene::transform::Affine2;

/// What a non-text mark is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkKind {
    /// The border of a control, or a focus ring.
    Border,
    /// An icon (a symbol or a vector icon).
    Icon,
}

/// A non-text mark of the frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarkSample {
    /// Where it is.
    pub rect: Rect,
    /// Linear RGBA colour.
    pub color: [f32; 4],
    /// Border or icon.
    pub kind: MarkKind,
}

/// What a frame painted, for the contrast rules.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SceneSamples {
    /// Text pieces.
    pub texts: Vec<TextSample>,
    /// Borders, focus rings and icons.
    pub marks: Vec<MarkSample>,
    /// Filled rectangles, in paint order.
    pub painted: Vec<PaintedRect>,
    /// Linear RGB of the window background.
    pub base: [f32; 3],
    /// Areas drawn by a vector scene or a texture, whose colours the rules
    /// cannot read: a sample over one is not judged.
    pub unread: Vec<Rect>,
}

/// Most text pieces and marks taken from one frame.
const MAX_SAMPLES: usize = 2_000;

fn rect_of(a: [f32; 4]) -> Rect {
    Rect {
        x: a[0],
        y: a[1],
        width: a[2],
        height: a[3],
    }
}

impl SceneSamples {
    /// The samples of a frame: its primitive and text layers (main and
    /// overlay), over the window background `base`. Only what its clip
    /// lets show (a text whose sample point, or a mark whose centre, is
    /// outside the clip was not painted: scrolled away or cut off).
    pub fn from_scene(
        instances: [&[GpuPrimitiveInstance]; 2],
        texts: [&[TextDrawCommand]; 2],
        base: [f32; 3],
    ) -> Self {
        let mut out = Self {
            base,
            ..Self::default()
        };
        for i in instances.iter().flat_map(|layer| layer.iter()) {
            if i.bg_color[3] > 0.0 {
                out.painted.push(PaintedRect {
                    rect: rect_of(i.bounds),
                    clip: rect_of(i.clip_bounds),
                    color: i.bg_color,
                });
            }
            let border = i.notch_data[2];
            if i.border_color[3] > 0.0
                && border > 0.0
                && out.marks.len() < MAX_SAMPLES
                && shows(&rect_of(i.bounds), &rect_of(i.clip_bounds))
            {
                out.marks.push(MarkSample {
                    rect: rect_of(i.bounds),
                    color: i.border_color,
                    kind: MarkKind::Border,
                });
            }
        }
        for t in texts.iter().flat_map(|layer| layer.iter()) {
            let clip = rect_of(t.clip_bounds);
            let icon =
                t.material_symbol.is_some() || t.icon_path.is_some() || t.owned_icon_path.is_some();
            if icon {
                let side = t.size_pt as f32;
                let rect = Rect {
                    x: t.x,
                    y: t.baseline_y - side,
                    width: side,
                    height: side,
                };
                if out.marks.len() < MAX_SAMPLES && shows(&rect, &clip) {
                    out.marks.push(MarkSample {
                        rect,
                        color: t.color,
                        kind: MarkKind::Icon,
                    });
                }
            } else if out.texts.len() < MAX_SAMPLES {
                let rect = estimate_text_rect(t.text.as_str(), t.x, t.baseline_y, t.size_pt);
                let (x, y) = text_sample_point(&rect);
                if clip.contains(x, y) {
                    out.texts.push(TextSample {
                        text: t.text.as_str().to_owned(),
                        rect,
                        size_pt: t.size_pt,
                        weight: t.weight,
                        color: t.color,
                    });
                }
            }
        }
        out
    }

    /// Records the areas of `commands` drawn by a vector scene or a texture
    /// (through the transforms and clips around them). Samples over them are
    /// left out of the contrast rules.
    pub fn with_unread_areas(mut self, commands: &[PaintCommand]) -> Self {
        collect_unread(commands, None, &mut self.unread);
        self
    }

    /// Whether the point is over an area the rules cannot read.
    fn unread_at(&self, x: f32, y: f32) -> bool {
        self.unread.iter().any(|r| r.contains(x, y))
    }
}

/// The outer transform and clip a command is drawn with.
type Outer = (Affine2, LayoutRect);

fn collect_unread(commands: &[PaintCommand], outer: Option<Outer>, out: &mut Vec<Rect>) {
    for command in commands {
        let area = match command {
            PaintCommand::Transform {
                matrix,
                clip,
                commands,
                ..
            } => {
                // Nested transforms are rare; the area of the inner one is
                // taken through both, clipped by the outer clip.
                let next = match outer {
                    Some((m, c)) => (matrix.then(m), c.intersect(m.bounds(*clip))),
                    None => (*matrix, *clip),
                };
                collect_unread(commands, Some(next), out);
                continue;
            }
            PaintCommand::Effects { commands, .. } => {
                collect_unread(commands, outer, out);
                continue;
            }
            PaintCommand::ExternalTexture { .. } => command.texture_area(),
            PaintCommand::Vector { .. } => command.vector_area(),
            _ => continue,
        };
        let area = match outer {
            Some((m, c)) => m.bounds(area.intersect(c)),
            None => area,
        };
        if area.width > 0.0 && area.height > 0.0 && out.len() < MAX_SAMPLES {
            out.push(Rect {
                x: area.x,
                y: area.y,
                width: area.width,
                height: area.height,
            });
        }
    }
}

/// Whether the centre of `rect` is inside `clip`.
fn shows(rect: &Rect, clip: &Rect) -> bool {
    clip.contains(rect.x + rect.width * 0.5, rect.y + rect.height * 0.5)
}

/// Minimum contrast of a non-text mark (WCAG 2.2, 1.4.11).
pub const NONTEXT_MIN_RATIO: f32 = 3.0;

/// The background next to `mark`: under an icon's centre, and just outside
/// the left edge of a border (what the border separates the control from).
fn mark_background(mark: &MarkSample, samples: &SceneSamples) -> [f32; 3] {
    let r = mark.rect;
    let (x, y) = match mark.kind {
        MarkKind::Icon => (r.x + r.width * 0.5, r.y + r.height * 0.5),
        MarkKind::Border => (r.x - 1.0, r.y + r.height * 0.5),
    };
    background_at(x, y, samples.base, &samples.painted)
}

/// The tree rules of [`audit`] plus the contrast rules over `samples`.
pub fn audit_scene(
    snapshot: &Snapshot,
    samples: &SceneSamples,
    config: AuditConfig,
) -> AuditReport {
    let mut report = audit(snapshot, config);
    let node_at = |r: &Rect| {
        snapshot
            .pick(r.x + r.width * 0.5, r.y + r.height * 0.5)
            .map(|n| (n.id, n.disabled))
    };
    for issue in check_contrast(&samples.texts, &samples.painted, samples.base) {
        let (x, y) = text_sample_point(&issue.sample.rect);
        if samples.unread_at(x, y) {
            continue;
        }
        let at = node_at(&issue.sample.rect);
        if at.is_some_and(|(_, disabled)| disabled) {
            continue;
        }
        report.findings.push(Finding {
            rule: Rule::LowContrastText,
            severity: Rule::LowContrastText.severity(),
            node: at.map_or(0, |(id, _)| id),
            message: format!(
                "text \"{}\" has a contrast of {:.2}:1, below {:.1}:1",
                issue.sample.text, issue.ratio, issue.required
            ),
        });
    }
    for mark in &samples.marks {
        if mark.color[3] <= 0.01 {
            continue;
        }
        let at = node_at(&mark.rect);
        if at.is_some_and(|(_, disabled)| disabled) {
            continue;
        }
        if samples.unread_at(
            mark.rect.x + mark.rect.width * 0.5,
            mark.rect.y + mark.rect.height * 0.5,
        ) {
            continue;
        }
        let ratio = contrast_ratio(mark.color, mark_background(mark, samples));
        if ratio + 1e-3 < NONTEXT_MIN_RATIO {
            let what = match mark.kind {
                MarkKind::Border => "border or focus ring",
                MarkKind::Icon => "icon",
            };
            report.findings.push(Finding {
                rule: Rule::LowContrastNonText,
                severity: Rule::LowContrastNonText.severity(),
                node: at.map_or(0, |(id, _)| id),
                message: format!(
                    "{what} has a contrast of {ratio:.2}:1 with what is next to it, below {NONTEXT_MIN_RATIO:.1}:1"
                ),
            });
        }
    }
    report.sort();
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::accessibility::{AccessibilityRole, AccessibilityTree, AccessibleNode};
    use crate::core::widget::WidgetId;
    use crate::layout::LayoutRect;

    /// Linear grey with the given relative luminance.
    fn grey(l: f32) -> [f32; 4] {
        [l, l, l, 1.0]
    }

    /// A field whose border is 1.5:1 against the page, a label at 3:1 and
    /// two neighbouring buttons with the same name: the three rules fire.
    #[test]
    fn the_test_screen_raises_the_three_rules() {
        let mut tree = AccessibilityTree::new();
        let root = WidgetId(1);
        tree.insert_node(
            AccessibleNode::new(
                root,
                AccessibilityRole::Window,
                LayoutRect::new(0.0, 0.0, 400.0, 300.0),
            ),
            None,
        );
        let field = AccessibleNode::new(
            WidgetId(2),
            AccessibilityRole::TextField,
            LayoutRect::new(20.0, 20.0, 200.0, 56.0),
        )
        .with_label("Name");
        tree.insert_node(field, Some(root));
        for (id, x) in [(3u64, 20.0f32), (4, 120.0)] {
            let button = AccessibleNode::new(
                WidgetId(id),
                AccessibilityRole::Button,
                LayoutRect::new(x, 120.0, 90.0, 48.0),
            )
            .with_label("Save");
            tree.insert_node(button, Some(root));
        }
        let snapshot = Snapshot::capture(&tree);
        // White page (luminance 1): a border of 0.65 gives (1.05)/(0.70) = 1.5.
        let samples = SceneSamples {
            base: [1.0; 3],
            painted: Vec::new(),
            unread: Vec::new(),
            marks: vec![MarkSample {
                rect: Rect {
                    x: 20.0,
                    y: 20.0,
                    width: 200.0,
                    height: 56.0,
                },
                color: grey(0.65),
                kind: MarkKind::Border,
            }],
            // 1.05 / (l + 0.05) = 3 gives l = 0.3.
            texts: vec![TextSample {
                text: "Name".into(),
                rect: estimate_text_rect("Name", 30.0, 60.0, 12),
                size_pt: 12,
                weight: 400,
                color: grey(0.3),
            }],
        };
        let report = audit_scene(&snapshot, &samples, AuditConfig::default());
        for rule in [
            Rule::LowContrastText,
            Rule::LowContrastNonText,
            Rule::DuplicateLabel,
        ] {
            assert!(
                report.has(rule),
                "{} missing:\n{}",
                rule.code(),
                report.to_text()
            );
        }
        // The tree alone knows nothing of colours.
        let tree_only = audit(&snapshot, AuditConfig::default());
        assert!(!tree_only.has(Rule::LowContrastText));
        assert!(tree_only.has(Rule::DuplicateLabel));
    }

    /// Enough contrast, or a disabled control, raises nothing.
    #[test]
    fn good_contrast_and_disabled_controls_pass() {
        let mut tree = AccessibilityTree::new();
        let root = WidgetId(1);
        tree.insert_node(
            AccessibleNode::new(
                root,
                AccessibilityRole::Window,
                LayoutRect::new(0.0, 0.0, 400.0, 300.0),
            ),
            None,
        );
        let mut off = AccessibleNode::new(
            WidgetId(2),
            AccessibilityRole::Button,
            LayoutRect::new(20.0, 200.0, 90.0, 48.0),
        )
        .with_label("Off");
        off.is_disabled = true;
        tree.insert_node(off, Some(root));
        let snapshot = Snapshot::capture(&tree);
        let text = |y: f32, l: f32| TextSample {
            text: "Text".into(),
            rect: estimate_text_rect("Text", 30.0, y, 12),
            size_pt: 12,
            weight: 400,
            color: grey(l),
        };
        let samples = SceneSamples {
            base: [1.0; 3],
            painted: Vec::new(),
            unread: Vec::new(),
            marks: vec![MarkSample {
                rect: Rect {
                    x: 20.0,
                    y: 20.0,
                    width: 200.0,
                    height: 56.0,
                },
                color: grey(0.2),
                kind: MarkKind::Border,
            }],
            texts: vec![text(60.0, 0.05), text(230.0, 0.6)],
        };
        let report = audit_scene(&snapshot, &samples, AuditConfig::default());
        assert!(!report.has(Rule::LowContrastText), "{}", report.to_text());
        assert!(
            !report.has(Rule::LowContrastNonText),
            "{}",
            report.to_text()
        );
    }

    /// A frame's layers become samples: fills, a bordered box and an icon.
    #[test]
    fn samples_come_from_the_frame() {
        let fill = GpuPrimitiveInstance {
            bounds: [0.0, 0.0, 100.0, 40.0],
            bg_color: [0.2, 0.2, 0.2, 1.0],
            border_color: [0.9, 0.9, 0.9, 1.0],
            notch_data: [0.0, 0.0, 1.0, 0.0],
            ..Default::default()
        };
        let mut icon = TextDrawCommand::text("", 4.0, 30.0, 24, [1.0; 4], [0.0, 0.0, 100.0, 40.0]);
        icon.material_symbol = Some(('x', md3_icons::MaterialSymbolStyle::Outlined));
        let label = TextDrawCommand::text("Ok", 40.0, 30.0, 14, [1.0; 4], [0.0, 0.0, 100.0, 40.0]);
        let s = SceneSamples::from_scene([&[fill], &[]], [&[icon, label], &[]], [1.0; 3]);
        assert_eq!(s.painted.len(), 1);
        assert_eq!(s.texts.len(), 1);
        assert_eq!(
            s.marks.iter().map(|m| m.kind).collect::<Vec<_>>(),
            [MarkKind::Border, MarkKind::Icon]
        );
    }

    /// What a clip hides was not painted, so it is not sampled. The
    /// A white title over a gradient drawn as a vector scene was measured
    /// against the page under the gradient (1.10:1) although it reads well:
    /// over an area the rules cannot read, nothing is judged.
    #[test]
    fn text_over_an_unread_area_is_not_judged() {
        let snapshot = Snapshot::capture(&AccessibilityTree::new());
        let text = TextSample {
            text: "Title".into(),
            rect: estimate_text_rect("Title", 20.0, 40.0, 22),
            size_pt: 22,
            weight: 400,
            color: [1.0; 4],
        };
        let mut samples = SceneSamples {
            base: [1.0; 3],
            texts: vec![text],
            ..SceneSamples::default()
        };
        let judged = audit_scene(&snapshot, &samples, AuditConfig::default());
        assert!(judged.has(Rule::LowContrastText), "{}", judged.to_text());
        samples.unread.push(Rect {
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 100.0,
        });
        let left_out = audit_scene(&snapshot, &samples, AuditConfig::default());
        assert!(
            !left_out.has(Rule::LowContrastText),
            "{}",
            left_out.to_text()
        );
    }

    /// gallery pass flagged two badges below the window (white "12" and "3"
    /// at 1.05:1): their red pills were clipped out, their text was not.
    #[test]
    fn clipped_out_pieces_are_not_sampled() {
        let clip = [0.0, 0.0, 100.0, 40.0];
        let hidden = GpuPrimitiveInstance {
            bounds: [0.0, 50.0, 100.0, 40.0],
            clip_bounds: clip,
            bg_color: [0.5, 0.0, 0.0, 1.0],
            border_color: [0.9, 0.9, 0.9, 1.0],
            notch_data: [0.0, 0.0, 1.0, 0.0],
            ..Default::default()
        };
        let mut icon = TextDrawCommand::text("", 4.0, 80.0, 24, [1.0; 4], clip);
        icon.material_symbol = Some(('x', md3_icons::MaterialSymbolStyle::Outlined));
        let below = TextDrawCommand::text("12", 4.0, 70.0, 14, [1.0; 4], clip);
        let shown = TextDrawCommand::text("Ok", 4.0, 30.0, 14, [0.0, 0.0, 0.0, 1.0], clip);
        let s = SceneSamples::from_scene([&[hidden], &[]], [&[icon, below, shown], &[]], [1.0; 3]);
        assert_eq!(
            s.texts.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
            ["Ok"]
        );
        assert!(s.marks.is_empty(), "{:?}", s.marks);
    }

    /// Focus that climbs back up the same column is flagged; a row read
    /// left to right, then the next row, is not.
    #[test]
    fn focus_moving_back_up_is_flagged() {
        let build = |boxes: &[(u64, f32, f32)]| {
            let mut tree = AccessibilityTree::new();
            let root = WidgetId(1);
            tree.insert_node(
                AccessibleNode::new(
                    root,
                    AccessibilityRole::Window,
                    LayoutRect::new(0.0, 0.0, 400.0, 400.0),
                ),
                None,
            );
            for &(id, x, y) in boxes {
                let mut n = AccessibleNode::new(
                    WidgetId(id),
                    AccessibilityRole::Button,
                    LayoutRect::new(x, y, 80.0, 48.0),
                )
                .with_label(format!("b{id}"));
                n.is_focusable = true;
                tree.insert_node(n, Some(root));
            }
            audit(&Snapshot::capture(&tree), AuditConfig::default())
        };
        let reading = build(&[
            (2, 0.0, 0.0),
            (3, 100.0, 0.0),
            (4, 0.0, 60.0),
            (5, 100.0, 60.0),
        ]);
        assert!(!reading.has(Rule::FocusOrder), "{}", reading.to_text());
        let climbing = build(&[(2, 0.0, 200.0), (3, 0.0, 100.0)]);
        assert!(climbing.has(Rule::FocusOrder), "{}", climbing.to_text());
    }
}

#[cfg(test)]
mod u9_tests {
    use crate::core::accessibility::{AccessibilityRole, AccessibilityTree, AccessibleNode};
    use crate::core::widget::WidgetId;
    use crate::inspector::{audit, AuditConfig, Rule, Severity, Snapshot};
    use crate::layout::LayoutRect;

    /// A 20 dp target is a warning by default and an error when
    /// the project sets 24 dp; a lone 40 dp one has a 48 dp touch area
    /// and is no finding either way.
    #[test]
    fn the_small_target_error_size_is_the_projects_choice() {
        let mut tree = AccessibilityTree::new();
        let root = WidgetId(1);
        tree.insert_node(
            AccessibleNode::new(
                root,
                AccessibilityRole::Window,
                LayoutRect::new(0.0, 0.0, 300.0, 300.0),
            ),
            None,
        );
        for (id, side) in [(2u64, 20.0f32), (3, 40.0)] {
            let b = AccessibleNode::new(
                WidgetId(id),
                AccessibilityRole::Button,
                LayoutRect::new(10.0, id as f32 * 60.0, side, side),
            )
            .with_label(format!("b{id}"))
            .with_focusable(true);
            tree.insert_node(b, Some(root));
        }
        let snapshot = Snapshot::capture(&tree);
        let severity = |config: AuditConfig, node: u64| {
            audit(&snapshot, config)
                .findings
                .iter()
                .find(|f| f.rule == Rule::SmallTarget && f.node == node)
                .map(|f| f.severity)
        };
        assert_eq!(severity(AuditConfig::default(), 2), Some(Severity::Warning));
        let strict = AuditConfig {
            small_target_error_below_dp: Some(24.0),
            ..AuditConfig::default()
        };
        assert_eq!(severity(strict, 2), Some(Severity::Error));
        assert_eq!(severity(AuditConfig::default(), 3), None);
        assert_eq!(severity(strict, 3), None);
    }
}
