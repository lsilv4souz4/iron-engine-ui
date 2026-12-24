//! Global evaluation: contrast rules over the drawn scene.
//!
//! The tree rules of [`audit`](super::audit()) see roles, labels and boxes,
//! never colours. [`SceneSamples`] takes what a frame painted (fills, text,
//! borders and focus rings, icons) and [`audit_scene`] adds two WCAG 2.2 AA
//! rules to the tree's report:
//!
//! - `low-contrast-text` (1.4.3): text below 4.5:1, or 3:1 when large;
//! - `low-contrast-nontext` (1.4.11): a border that identifies a control, a
//!   focus ring or an icon below 3:1 against what is next to it.
//!
//! [`audit_tree`] reads the tree itself and tells the border of a container,
//! which is decoration, from one a control needs. [`audit_scene`] has only a
//! snapshot, which does not say where the focus is inside a composite, and
//! judges every border.
//!
//! A sample over a disabled node is not judged (both criteria exempt
//! inactive controls).
//!
//! The rules read flat fills only. A vector scene (a gradient, a chart, an
//! illustration) or a texture (an image, a video frame) has no single colour
//! to read, so a text or mark over one is **not judged**: measuring it against
//! the fill underneath the picture would report a contrast nobody sees.
//! [`SceneSamples::with_unread_areas`] records those areas.

use super::audit::{audit_with, AuditConfig, AuditReport, Finding, Rule};
use super::contrast::{
    background_at, check_contrast, contrast_ratio, estimate_text_rect, minimum_ratio,
    text_sample_point, PaintedRect, TextSample,
};
use super::snapshot::{NodeView, Rect, Snapshot};
use super::tree_facts::TreeFacts;
use crate::core::accessibility::AccessibilityTree;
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
            // An empty path reserves the place of an icon and draws nothing.
            let empty = |path: Option<&str>| path.is_some_and(|p| p.trim().is_empty());
            if t.material_symbol.is_none() && empty(t.vector_data()) {
                continue;
            }
            let icon =
                t.material_symbol.is_some() || t.icon_path.is_some() || t.owned_icon_path.is_some();
            if icon {
                let side = t.size_pt as f32;
                // An icon command carries the top of its box, not a baseline.
                let rect = Rect {
                    x: t.x,
                    y: t.baseline_y,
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

/// The contrast of `mark` with what is next to it: just outside the left edge
/// of a border (what the border separates the control from), and under most of
/// an icon. The icon is read at its centre and in its four quarters and the
/// middle value counts, since a badge over a corner may reach the centre.
fn mark_ratio(mark: &MarkSample, samples: &SceneSamples) -> f32 {
    let r = mark.rect;
    let at = |x: f32, y: f32| {
        let under = background_at(
            r.x + r.width * x,
            r.y + r.height * y,
            samples.base,
            &samples.painted,
        );
        contrast_ratio(mark.color, under)
    };
    match mark.kind {
        MarkKind::Icon => {
            let mut ratios = [
                at(0.5, 0.5),
                at(0.25, 0.25),
                at(0.75, 0.25),
                at(0.25, 0.75),
                at(0.75, 0.75),
            ];
            ratios.sort_by(f32::total_cmp);
            let [_, _, middle, _, _] = ratios;
            middle
        }
        MarkKind::Border => {
            let (x, y) = (r.x - 1.0, r.y + r.height * 0.5);
            contrast_ratio(
                mark.color,
                background_at(x, y, samples.base, &samples.painted),
            )
        }
    }
}

/// How far a focus ring may lie from the box of its node, on each side, in dp.
const RING_REACH: f32 = 8.0;

/// Whether `mark` runs along the edges of `bounds`.
fn follows(mark: &Rect, bounds: &Rect) -> bool {
    let near = |a: f32, b: f32| (a - b).abs() <= RING_REACH + 0.5;
    near(mark.x, bounds.x)
        && near(mark.y, bounds.y)
        && near(mark.x + mark.width, bounds.x + bounds.width)
        && near(mark.y + mark.height, bounds.y + bounds.height)
}

/// Which edges (left, top, right, bottom) of `mark` lie on those of `bounds`.
fn near_edges(mark: &Rect, bounds: &Rect) -> [bool; 4] {
    let on = |a: f32, b: f32| (a - b).abs() <= 1.0;
    [
        on(mark.x, bounds.x),
        on(mark.y, bounds.y),
        on(mark.x + mark.width, bounds.x + bounds.width),
        on(mark.y + mark.height, bounds.y + bounds.height),
    ]
}

/// Whether `mark` is the focus ring: the last border painted along the box of
/// the focused node or, when a focused composite names an item, along or
/// inside the box of that item (the ring may follow only its indicator). The
/// ring is painted over the control, so an earlier border there is the
/// control's own. After a pointer press no ring is painted.
fn is_focus_ring(
    mark: &MarkSample,
    snapshot: &Snapshot,
    facts: &TreeFacts,
    samples: &SceneSamples,
) -> bool {
    if !crate::core::interaction::focus_visible() {
        return false;
    }
    snapshot
        .nodes
        .iter()
        .filter(|n| n.focused && !n.hidden)
        .any(|n| {
            let item = facts.current_item.get(&n.id);
            let item = item
                .and_then(|id| snapshot.find(*id))
                .map(|i| facts.whole(i));
            let whole = facts.whole(n);
            let around = |m: &Rect| match &item {
                Some(item) => item.encloses(m) || follows(m, item) || follows(m, &whole),
                None => follows(m, &whole),
            };
            samples
                .marks
                .iter()
                .rev()
                .find(|m| m.kind == MarkKind::Border && around(&m.rect))
                == Some(mark)
        })
}

/// Whether a text or an icon inside `area` reads well enough to say what is
/// there.
fn identified_inside(area: &Rect, samples: &SceneSamples) -> bool {
    let text = samples.texts.iter().any(|t| {
        let (x, y) = text_sample_point(&t.rect);
        !t.text.trim().is_empty()
            && area.contains(x, y)
            && contrast_ratio(t.color, background_at(x, y, samples.base, &samples.painted)) + 1e-3
                >= minimum_ratio(t.size_pt, t.weight)
    });
    text || samples.marks.iter().any(|m| {
        m.kind == MarkKind::Icon
            && shows(&m.rect, area)
            && mark_ratio(m, samples) + 1e-3 >= NONTEXT_MIN_RATIO
    })
}

/// Whether the border `mark` is needed to see a control or its focus. The
/// edge of a container is decoration, and a button whose text or icon reads
/// well is identified without its outline. A field, a switch and a slider are
/// their edge, but not the edge of a block of content inside them; a check box
/// or a radio button is, unless its content is inside the border.
fn border_is_needed(
    mark: &MarkSample,
    snapshot: &Snapshot,
    facts: &TreeFacts,
    samples: &SceneSamples,
) -> bool {
    if is_focus_ring(mark, snapshot, facts, samples) {
        return true;
    }
    let is_edge = |n: &NodeView| {
        matches!(
            n.role.as_str(),
            "TextField" | "ComboBox" | "SpinButton" | "Switch" | "Slider"
        )
    };
    let size = |r: Rect| r.width * r.height;
    let owner = snapshot
        .nodes
        .iter()
        .filter(|n| !n.hidden && !n.orphan && !n.offscreen)
        .filter(|n| n.activatable || is_edge(n))
        .map(|n| (n, facts.whole(n)))
        .filter(|(_, whole)| whole.encloses(&mark.rect))
        .min_by(|a, b| size(a.1).total_cmp(&size(b.1)));
    match owner {
        None => false,
        Some((n, _)) if n.disabled => false,
        Some((n, whole)) if is_edge(n) => {
            let around_a_block = || {
                snapshot
                    .nodes
                    .iter()
                    .filter(|b| !b.hidden && !b.activatable && !is_edge(b))
                    .filter(|b| near_edges(&mark.rect, &facts.whole(b)) == [true; 4])
                    .any(|b| snapshot.path(b.id).iter().any(|a| a.id == n.id))
            };
            // The field's own outline runs along its box, or, over a note or
            // under a label that are also the field, along three of its edges.
            let [left, top, right, bottom] = near_edges(&mark.rect, &whole);
            (left && right && (top || bottom)) || !around_a_block()
        }
        Some((n, whole)) => {
            let box_beside_label = matches!(
                n.role.as_str(),
                "CheckBox" | "RadioButton" | "MenuItemCheckBox" | "MenuItemRadio"
            );
            let area = if box_beside_label { mark.rect } else { whole };
            !identified_inside(&area, samples)
        }
    }
}

/// Whether `text`, drawn at the point, is decoration: signs without a letter
/// or a digit (a colour swatch made of blocks, a bullet) drawn by a node hidden
/// from assistive technology. Hidden words are still read on the screen, signs
/// in the exposed tree are announced, and the sign of a control (the plus of a
/// labelled button) is what tells it apart on the screen: all are judged as
/// text.
fn is_decoration(text: &str, x: f32, y: f32, snapshot: &Snapshot, facts: &TreeFacts) -> bool {
    if text.chars().any(char::is_alphanumeric) {
        return false;
    }
    let under = snapshot
        .nodes
        .iter()
        .filter(|n| !n.orphan && n.bounds.contains(x, y))
        .max_by_key(|n| n.depth);
    let Some(drawn_by) = under.filter(|n| n.hidden) else {
        return false;
    };
    // A page takes the focus to scroll, and is no control for that.
    let control = |n: &NodeView| {
        !n.hidden && (n.activatable || (n.focusable && !facts.scroll.contains_key(&n.id)))
    };
    !snapshot.path(drawn_by.id).into_iter().any(control)
}

/// All the rules over the tree of a frame, with the contrast rules when
/// `samples` has what the frame painted. The tree tells what a [`Snapshot`]
/// leaves out: what scrolls and how far, which nodes are parts of one
/// component, where the focus is inside a composite, and how large a node cut
/// by its viewport is.
pub fn audit_tree(
    tree: &AccessibilityTree,
    samples: Option<&SceneSamples>,
    config: AuditConfig,
) -> AuditReport {
    let snapshot = Snapshot::capture(tree);
    let facts = TreeFacts::of(tree);
    match samples {
        Some(samples) => audit_scene_with(&snapshot, &facts, samples, config),
        None => audit_with(&snapshot, &facts, config),
    }
}

/// The tree rules of [`audit`](super::audit()) plus the contrast rules over
/// `samples`. With the tree at hand, [`audit_tree`] judges more precisely.
pub fn audit_scene(
    snapshot: &Snapshot,
    samples: &SceneSamples,
    config: AuditConfig,
) -> AuditReport {
    audit_scene_with(snapshot, &TreeFacts::default(), samples, config)
}

fn audit_scene_with(
    snapshot: &Snapshot,
    facts: &TreeFacts,
    samples: &SceneSamples,
    config: AuditConfig,
) -> AuditReport {
    let mut report = audit_with(snapshot, facts, config);
    let node_at = |r: &Rect| {
        snapshot
            .pick(r.x + r.width * 0.5, r.y + r.height * 0.5)
            .map(|n| (n.id, n.disabled))
    };
    for issue in check_contrast(&samples.texts, &samples.painted, samples.base) {
        let (x, y) = text_sample_point(&issue.sample.rect);
        if samples.unread_at(x, y) || is_decoration(&issue.sample.text, x, y, snapshot, facts) {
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
        let ratio = mark_ratio(mark, samples);
        let judged = || {
            !facts.known
                || mark.kind == MarkKind::Icon
                || border_is_needed(mark, snapshot, facts, samples)
        };
        if ratio + 1e-3 < NONTEXT_MIN_RATIO && judged() {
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
    use crate::core::accessibility::{AccessibilityRole, AccessibleNode};
    use crate::core::widget::WidgetId;
    use crate::inspector::audit;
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
        let mut icon = TextDrawCommand::text("", 4.0, 8.0, 24, [1.0; 4], [0.0, 0.0, 100.0, 40.0]);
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

#[cfg(test)]
mod border_tests {
    use super::*;
    use crate::core::accessibility::{AccessibilityRole, AccessibleNode};
    use crate::core::widget::WidgetId;

    const BOX: [f32; 4] = [20.0, 20.0, 200.0, 56.0];
    /// Luminance of a border at 1.5:1 with the white page.
    const PALE: f32 = 0.65;

    fn grey(l: f32) -> [f32; 4] {
        [l, l, l, 1.0]
    }

    /// An icon is measured where it is drawn: its command carries the top of
    /// its box. One icon height above, a white icon on a dark button was
    /// measured against the white page.
    #[test]
    fn an_icon_is_measured_against_its_own_button() {
        let fails = |fill: f32| {
            let button = GpuPrimitiveInstance {
                bounds: [20.0, 20.0, 40.0, 40.0],
                bg_color: grey(fill),
                ..Default::default()
            };
            let clip = [0.0, 0.0, 200.0, 200.0];
            let mut icon = TextDrawCommand::text("", 28.0, 28.0, 24, [1.0; 4], clip);
            icon.material_symbol = Some(('x', md3_icons::MaterialSymbolStyle::Outlined));
            let s = SceneSamples::from_scene([&[button], &[]], [&[icon], &[]], [1.0; 3]);
            assert_eq!(s.marks.first().map(|m| m.rect.y), Some(28.0));
            let nothing = Snapshot::capture(&AccessibilityTree::new());
            audit_scene(&nothing, &s, AuditConfig::default()).has(Rule::LowContrastNonText)
        };
        assert!(!fails(0.0), "white on black");
        assert!(fails(1.0), "white on white");
    }

    fn border(r: [f32; 4], l: f32) -> MarkSample {
        MarkSample {
            rect: rect_of(r),
            color: grey(l),
            kind: MarkKind::Border,
        }
    }

    fn control(id: u64, role: AccessibilityRole, r: [f32; 4]) -> AccessibleNode {
        AccessibleNode::new(WidgetId(id), role, LayoutRect::new(r[0], r[1], r[2], r[3]))
            .with_label(format!("n{id}"))
    }

    /// Whether a white page with `nodes`, `marks` and a text of luminance
    /// `text` inside [`BOX`] fails the non-text rule.
    fn fails(nodes: Vec<AccessibleNode>, marks: Vec<MarkSample>, text: Option<f32>) -> bool {
        let mut tree = AccessibilityTree::new();
        let page = control(1, AccessibilityRole::Window, [0.0, 0.0, 400.0, 300.0]);
        tree.insert_node(page, None);
        for n in nodes {
            tree.insert_node(n, Some(WidgetId(1)));
        }
        let texts = text.map(|l| TextSample {
            text: "Label".into(),
            rect: estimate_text_rect("Label", 60.0, 52.0, 14),
            size_pt: 14,
            weight: 400,
            color: grey(l),
        });
        let samples = SceneSamples {
            base: [1.0; 3],
            texts: texts.into_iter().collect(),
            marks,
            ..SceneSamples::default()
        };
        audit_tree(&tree, Some(&samples), AuditConfig::default()).has(Rule::LowContrastNonText)
    }

    /// A pale border fails only where the control cannot be told without it.
    #[test]
    fn only_a_border_a_control_needs_is_judged() {
        let pale = || vec![border(BOX, PALE)];
        let one = |role| vec![control(2, role, BOX)];
        // A card, alone and with a button in it.
        assert!(!fails(one(AccessibilityRole::Group), pale(), None));
        let inner = control(3, AccessibilityRole::Button, [30.0, 24.0, 90.0, 48.0]);
        let card = control(2, AccessibilityRole::Group, BOX);
        assert!(!fails(vec![card, inner], pale(), Some(0.0)));
        // A button: its label is enough, when it reads.
        let button = || one(AccessibilityRole::Button);
        assert!(!fails(button(), pale(), Some(0.0)));
        assert!(fails(button(), pale(), None));
        assert!(fails(button(), pale(), Some(0.5)));
        let off = control(2, AccessibilityRole::Button, BOX).with_disabled(true);
        assert!(!fails(vec![off], pale(), None));
        // A field is its edge.
        let field = one(AccessibilityRole::TextField);
        assert!(fails(field, pale(), Some(0.0)));
        // A check box beside its label, and one that holds its label.
        let check = || one(AccessibilityRole::CheckBox);
        let small = vec![border([24.0, 39.0, 18.0, 18.0], PALE)];
        assert!(fails(check(), small, Some(0.0)));
        assert!(!fails(check(), pale(), Some(0.0)));
    }

    /// The outline of a block of text inside an editor is not the edge of the
    /// editor, whose own outline is.
    #[test]
    fn a_block_inside_a_field_is_not_its_edge() {
        let judged = |mark: [f32; 4], block: bool| {
            let mut tree = AccessibilityTree::new();
            let page = control(1, AccessibilityRole::Window, [0.0, 0.0, 400.0, 300.0]);
            tree.insert_node(page, None);
            let editor = control(2, AccessibilityRole::TextField, [20.0, 20.0, 300.0, 200.0]);
            tree.insert_node(editor, Some(WidgetId(1)));
            if block {
                let quote = control(3, AccessibilityRole::StaticText, [40.0, 60.0, 200.0, 60.0]);
                tree.insert_node(quote, Some(WidgetId(2)));
            }
            let samples = SceneSamples {
                base: [1.0; 3],
                marks: vec![border(mark, PALE)],
                ..SceneSamples::default()
            };
            audit_tree(&tree, Some(&samples), AuditConfig::default()).has(Rule::LowContrastNonText)
        };
        assert!(!judged([40.0, 60.0, 200.0, 60.0], true));
        assert!(judged([40.0, 60.0, 200.0, 60.0], false));
        assert!(judged([20.0, 20.0, 300.0, 200.0], true));
        assert!(judged([36.0, 56.0, 208.0, 68.0], true), "around the block");
    }

    /// The outline of a field whose box includes the note under it, with its
    /// text inside: the outline is the field's own.
    #[test]
    fn the_outline_over_a_note_is_the_edge_of_the_field() {
        let judged = |text: [f32; 4]| {
            let mut tree = AccessibilityTree::new();
            let page = control(1, AccessibilityRole::Window, [0.0, 0.0, 400.0, 300.0]);
            tree.insert_node(page, None);
            let field = control(2, AccessibilityRole::TextField, [20.0, 20.0, 200.0, 80.0]);
            tree.insert_node(field, Some(WidgetId(1)));
            let value = control(3, AccessibilityRole::StaticText, text);
            tree.insert_node(value, Some(WidgetId(2)));
            let samples = SceneSamples {
                base: [1.0; 3],
                marks: vec![border([20.0, 20.0, 200.0, 56.0], PALE)],
                ..SceneSamples::default()
            };
            audit_tree(&tree, Some(&samples), AuditConfig::default()).has(Rule::LowContrastNonText)
        };
        assert!(judged([24.0, 24.0, 192.0, 48.0]));
        assert!(judged([20.0, 20.0, 200.0, 56.0]));
    }

    /// A badge over a corner of an icon, reaching its centre, is not what the
    /// icon is drawn on; a fill under all of it is.
    #[test]
    fn a_badge_over_a_corner_is_not_the_background_of_an_icon() {
        let weak = |badge: [f32; 4]| {
            let icon = MarkSample {
                rect: rect_of([20.0, 20.0, 24.0, 24.0]),
                color: grey(0.05),
                kind: MarkKind::Icon,
            };
            let fill = PaintedRect {
                rect: rect_of(badge),
                clip: rect_of([0.0, 0.0, 400.0, 300.0]),
                color: grey(0.1),
            };
            let samples = SceneSamples {
                base: [1.0; 3],
                marks: vec![icon],
                painted: vec![fill],
                ..SceneSamples::default()
            };
            let nothing = Snapshot::capture(&AccessibilityTree::new());
            audit_scene(&nothing, &samples, AuditConfig::default()).has(Rule::LowContrastNonText)
        };
        assert!(!weak([31.0, 17.0, 34.0, 16.0]));
        assert!(weak([16.0, 16.0, 32.0, 32.0]));
        assert!(weak([22.0, 22.0, 20.0, 20.0]), "a disc under the icon");
    }

    /// An empty path keeps the place of an icon and paints nothing.
    #[test]
    fn an_empty_icon_is_not_a_mark() {
        let clip = [0.0, 0.0, 100.0, 100.0];
        let marks = |path: &'static str| {
            let mut icon = TextDrawCommand::text("", 4.0, 8.0, 24, [1.0; 4], clip);
            icon.icon_path = Some(path);
            let s = SceneSamples::from_scene([&[], &[]], [&[icon], &[]], [1.0; 3]);
            (s.marks.len(), s.texts.len())
        };
        assert_eq!(marks(""), (0, 0));
        assert_eq!(marks("M0 0h24v24z"), (1, 0));
    }

    /// Only signs without letters, in a node hidden from assistive
    /// technology, are decoration.
    #[test]
    fn a_hidden_swatch_is_not_text() {
        let within = |parent: AccessibleNode, text: &str, hidden: bool| {
            let mut tree = AccessibilityTree::new();
            tree.insert_node(parent, None);
            let label = control(2, AccessibilityRole::StaticText, BOX).with_hidden(hidden);
            tree.insert_node(label, Some(WidgetId(1)));
            let samples = SceneSamples {
                base: [1.0; 3],
                texts: vec![TextSample {
                    text: text.into(),
                    rect: estimate_text_rect(text, 60.0, 52.0, 14),
                    size_pt: 14,
                    weight: 400,
                    color: grey(PALE),
                }],
                ..SceneSamples::default()
            };
            audit_tree(&tree, Some(&samples), AuditConfig::default()).has(Rule::LowContrastText)
        };
        let page = || control(1, AccessibilityRole::Window, [0.0, 0.0, 400.0, 300.0]);
        let judged = |text: &str, hidden: bool| within(page(), text, hidden);
        // The sign of a labelled button is all that shows of what it does.
        let button = || control(1, AccessibilityRole::Button, [20.0, 20.0, 300.0, 56.0]);
        assert!(within(button(), "+", true));
        assert!(!within(button().with_hidden(true), "+", true));
        let mut scrolls = page().with_focusable(true);
        assert!(within(scrolls.clone(), "+", true));
        scrolls.scroll = Some(Default::default());
        assert!(!within(scrolls, "+", true), "focusable only to scroll");
        assert!(!judged("\u{25a0}\u{25a0}", true));
        assert!(judged("\u{25a0}\u{25a0}", false), "announced as text");
        assert!(judged("Blue", true), "still read on the screen");
    }

    /// The focus ring is always judged, whatever the control says of itself.
    #[test]
    fn a_weak_focus_ring_is_a_finding() {
        const RING: [f32; 4] = [17.0, 17.0, 206.0, 62.0];
        let focused = || {
            let n = control(2, AccessibilityRole::Button, BOX).with_focusable(true);
            vec![n.with_focused(true)]
        };
        let (strong, faint, label) = (0.2, 0.9, Some(0.0));
        // Its own strong outline does not stand for the ring.
        let weak_ring = vec![border(BOX, strong), border(RING, faint)];
        assert!(fails(focused(), weak_ring, label));
        let good_ring = vec![border(BOX, PALE), border(RING, strong)];
        assert!(!fails(focused(), good_ring, label));
        // A composite keeps the focus and names the item with the ring.
        let mut tabs = control(2, AccessibilityRole::TabList, [20.0, 20.0, 380.0, 56.0]);
        tabs = tabs.with_focusable(true).with_focused(true);
        tabs.active_descendant = Some(WidgetId(3));
        let tab = control(3, AccessibilityRole::Tab, BOX);
        let ring = vec![border(BOX, faint)];
        let nodes = vec![tabs, tab];
        assert!(fails(nodes.clone(), ring, label));
        // Drawn on the indicator inside the item, or around the composite.
        let inside = vec![border([40.0, 28.0, 56.0, 32.0], faint)];
        assert!(fails(nodes.clone(), inside, label));
        let around = vec![border([20.0, 20.0, 380.0, 56.0], faint)];
        assert!(fails(nodes, around, label));
    }

    /// A press focuses a button without a ring: its own pale outline is not
    /// taken for one.
    #[test]
    fn a_pressed_button_has_no_ring_to_judge() {
        let mut manager = crate::core::interaction::InteractionManager::new();
        let fails_when = |manager: &mut crate::core::interaction::InteractionManager, ring| {
            manager.set_focus_visible(ring);
            let n = control(2, AccessibilityRole::Button, BOX).with_focusable(true);
            let marks = vec![border(BOX, PALE)];
            fails(vec![n.with_focused(true)], marks, Some(0.0))
        };
        assert!(!fails_when(&mut manager, false));
        assert!(fails_when(&mut manager, true));
    }
}
