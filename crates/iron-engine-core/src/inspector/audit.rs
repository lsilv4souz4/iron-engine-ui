//! Auditor: accessibility and Material Design 3 rules over a snapshot.

use std::collections::HashMap;

use super::json;
use super::scrolled;
use super::snapshot::{NodeView, Rect, Snapshot};
use super::tree_facts::TreeFacts;
use crate::core::interaction::touch_area;
use crate::layout::LayoutRect;

/// Severity of a finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Information; may be intentional.
    Info,
    /// Likely usage problem.
    Warning,
    /// Breaks accessibility or state.
    Error,
}

impl Severity {
    /// Short lowercase name.
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }
}

/// Auditor rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rule {
    /// Activatable or focusable node without a label.
    MissingLabel,
    /// Activatable target whose touch area is below the minimum (48 dp in
    /// MD3), or whose drawing is below the pointer minimum (24 dp, WCAG 2.5.8).
    SmallTarget,
    /// Focusable node with zero width or height.
    ZeroSizeFocusable,
    /// Disabled node marked as focused.
    FocusedDisabled,
    /// Hidden node that receives focus.
    HiddenFocusable,
    /// Invalid numeric range.
    RangeInvalid,
    /// Position in the set is zero or greater than the set size.
    SetPosition,
    /// Hierarchical level outside 1..=6.
    HeadingLevel,
    /// Node with no path to the root.
    OrphanNode,
    /// Node outside its parent's rectangle and what the parent can scroll to.
    OutsideParent,
    /// Text below the WCAG AA contrast (4.5:1, 3:1 when large), seen
    /// in the drawn scene ([`audit_scene`](super::audit_scene)).
    LowContrastText,
    /// Border, focus ring or icon below 3:1 against what is next to it
    /// (WCAG 1.4.11), seen in the drawn scene.
    LowContrastNonText,
    /// Two interactive siblings with the same role and the same name:
    /// a screen reader cannot tell them apart.
    DuplicateLabel,
    /// The keyboard moves back up the screen: a focusable node sits
    /// above the one before it in focus order, in the same column.
    FocusOrder,
}

impl Rule {
    /// Stable identifier, used in reports and tests.
    pub fn code(self) -> &'static str {
        match self {
            Rule::MissingLabel => "missing-label",
            Rule::SmallTarget => "small-target",
            Rule::ZeroSizeFocusable => "zero-size-focusable",
            Rule::FocusedDisabled => "focused-disabled",
            Rule::HiddenFocusable => "hidden-focusable",
            Rule::RangeInvalid => "range-invalid",
            Rule::SetPosition => "set-position",
            Rule::HeadingLevel => "heading-level",
            Rule::OrphanNode => "orphan-node",
            Rule::OutsideParent => "outside-parent",
            Rule::LowContrastText => "low-contrast-text",
            Rule::LowContrastNonText => "low-contrast-nontext",
            Rule::DuplicateLabel => "duplicate-label",
            Rule::FocusOrder => "focus-order",
        }
    }

    /// Default severity.
    pub fn severity(self) -> Severity {
        match self {
            Rule::MissingLabel
            | Rule::ZeroSizeFocusable
            | Rule::FocusedDisabled
            | Rule::HiddenFocusable
            | Rule::RangeInvalid
            | Rule::LowContrastText => Severity::Error,
            Rule::SmallTarget
            | Rule::SetPosition
            | Rule::HeadingLevel
            | Rule::OrphanNode
            | Rule::LowContrastNonText
            | Rule::DuplicateLabel
            | Rule::FocusOrder => Severity::Warning,
            Rule::OutsideParent => Severity::Info,
        }
    }
}

/// A finding from the auditor.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    /// Rule that fired.
    pub rule: Rule,
    /// Severity.
    pub severity: Severity,
    /// Affected node.
    pub node: u64,
    /// One-sentence explanation.
    pub message: String,
}

/// Auditor settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AuditConfig {
    /// Minimum side of the touch area, in dp (MD3: 48). The touch area is
    /// the drawing grown as the touch hit test grows it
    /// ([`touch_area`](crate::core::interaction::touch_area)), minus what a
    /// neighbouring target takes.
    pub min_target_dp: f32,
    /// Minimum side of the drawing itself, in dp: what a mouse or a
    /// pen reaches, since only a finger gets the grown area (WCAG 2.2 SC
    /// 2.5.8: 24).
    pub min_pointer_target_dp: f32,
    /// Enables the `outside-parent` rule. A [`Snapshot`] does not tell what
    /// scrolls, so [`audit`] also flags scrolled content;
    /// [`audit_tree`](super::audit_tree) does not.
    pub check_outside_parent: bool,
    /// A target smaller than this side, in dp, is an error instead
    /// of a warning (WCAG 2.2 SC 2.5.8 asks 24 × 24). `None`, the default:
    /// `small-target` stays a warning, whatever the size; projects choose.
    pub small_target_error_below_dp: Option<f32>,
}

impl Default for AuditConfig {
    fn default() -> Self {
        Self {
            min_target_dp: 48.0,
            min_pointer_target_dp: 24.0,
            check_outside_parent: true,
            small_target_error_below_dp: None,
        }
    }
}

static PROJECT_AUDIT: std::sync::RwLock<Option<AuditConfig>> = std::sync::RwLock::new(None);

/// The audit settings the project chose (its configuration file or
/// code); the in-app inspector and the MCP `inspect_audit` use them.
pub fn set_project_audit_config(config: AuditConfig) {
    *PROJECT_AUDIT.write().unwrap_or_else(|e| e.into_inner()) = Some(config);
}

/// The project's audit settings, [`AuditConfig::default`] until it sets any.
pub fn project_audit_config() -> AuditConfig {
    PROJECT_AUDIT
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .unwrap_or_default()
}

/// Auditor result.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AuditReport {
    /// Findings, from most to least severe, and by id within the same severity.
    pub findings: Vec<Finding>,
}

impl AuditReport {
    /// How many findings have the given severity.
    pub fn count(&self, severity: Severity) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity == severity)
            .count()
    }

    /// Whether any finding uses the given rule.
    pub fn has(&self, rule: Rule) -> bool {
        self.findings.iter().any(|f| f.rule == rule)
    }

    /// Most severe first, then by node: the order of [`audit`].
    pub fn sort(&mut self) {
        self.findings
            .sort_by(|a, b| b.severity.cmp(&a.severity).then(a.node.cmp(&b.node)));
    }

    /// One line per finding.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for f in &self.findings {
            out.push_str(&format!(
                "[{}] {} #{}: {}\n",
                f.severity.as_str(),
                f.rule.code(),
                f.node,
                f.message
            ));
        }
        out
    }

    /// JSON in the format `{"findings":[{...}]}`.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"findings\":[");
        for (i, f) in self.findings.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"rule\":");
            json::string(&mut out, f.rule.code());
            out.push_str(",\"severity\":");
            json::string(&mut out, f.severity.as_str());
            out.push_str(&format!(",\"node\":{},\"message\":", f.node));
            json::string(&mut out, &f.message);
            out.push('}');
        }
        out.push_str("]}");
        out
    }
}

/// Runs all the rules over the snapshot. With the tree at hand,
/// [`audit_tree`](super::audit_tree) knows what scrolls and which nodes are
/// parts of one component, and judges more precisely.
pub fn audit(snapshot: &Snapshot, config: AuditConfig) -> AuditReport {
    audit_with(snapshot, &TreeFacts::default(), config)
}

/// [`audit`] with what the tree tells beyond the snapshot.
pub(super) fn audit_with(
    snapshot: &Snapshot,
    facts: &TreeFacts,
    config: AuditConfig,
) -> AuditReport {
    let mut findings = Vec::new();
    let mut push = |rule: Rule, node: u64, message: String| {
        findings.push(Finding {
            rule,
            severity: rule.severity(),
            node,
            message,
        });
    };

    let by_id: HashMap<u64, &NodeView> = snapshot.nodes.iter().map(|n| (n.id, n)).collect();
    for n in &snapshot.nodes {
        let b = n.bounds;
        let interactive = (n.activatable || n.focusable) && !n.hidden && !n.disabled;
        let unlabeled = n.label.as_deref().is_none_or(|l| l.trim().is_empty());

        if interactive && unlabeled {
            push(
                Rule::MissingLabel,
                n.id,
                format!(
                    "{} interactive without a label: the screen reader has nothing to announce",
                    n.role
                ),
            );
        }
        if n.focusable && !n.hidden && !n.offscreen && (b.width <= 0.0 || b.height <= 0.0) {
            push(
                Rule::ZeroSizeFocusable,
                n.id,
                "receives focus but has no area: the focus ring is invisible".to_string(),
            );
        }
        if n.focused && n.disabled {
            push(
                Rule::FocusedDisabled,
                n.id,
                "is disabled and focused at the same time".to_string(),
            );
        }
        if n.hidden && n.focusable && !n.disabled {
            push(
                Rule::HiddenFocusable,
                n.id,
                "outside the exposed tree, but the keyboard still reaches it".to_string(),
            );
        }
        if let Some((value, min, max)) = n.range {
            if !(value.is_finite() && min.is_finite() && max.is_finite()) {
                push(
                    Rule::RangeInvalid,
                    n.id,
                    "range with a non-finite number".to_string(),
                );
            } else if min > max {
                push(
                    Rule::RangeInvalid,
                    n.id,
                    format!("minimum {min} greater than maximum {max}"),
                );
            } else if value < min || value > max {
                push(
                    Rule::RangeInvalid,
                    n.id,
                    format!("value {value} outside {min}..{max}"),
                );
            }
        }
        match n.set_position {
            (Some(0), _) => push(
                Rule::SetPosition,
                n.id,
                "position 0; counting starts at 1".to_string(),
            ),
            (Some(pos), Some(size)) if pos > size => push(
                Rule::SetPosition,
                n.id,
                format!("position {pos} greater than the set size {size}"),
            ),
            _ => {}
        }
        if let Some(level) = n.level {
            if !(1..=6).contains(&level) {
                push(
                    Rule::HeadingLevel,
                    n.id,
                    format!("level {level} outside 1..6"),
                );
            }
        }
        if n.orphan {
            push(
                Rule::OrphanNode,
                n.id,
                "is in the map but has no path to the root".to_string(),
            );
        }
        // A node marked `offscreen` was scrolled out by the widget that shows it.
        if config.check_outside_parent && !n.hidden && !n.offscreen {
            if let Some(parent) = holder(&by_id, n, facts) {
                // A part is held by its drawing: the margin that only a finger
                // reaches may pass the edge. One its viewport cuts is held by
                // what shows.
                let drawn = facts.drawn(n);
                let held = if facts.whole(n) == b { drawn } else { b };
                let has_area = b.width > 0.0 && b.height > 0.0;
                // What the parent can scroll to counts as inside it; content
                // past that range can never be shown.
                let mut reach = parent.bounds;
                if let Some(s) = facts.scroll.get(&parent.id) {
                    reach.x -= s.x;
                    reach.width += s.x_max;
                    reach.y -= s.y;
                    reach.height += s.y_max;
                }
                if has_area && !reach.encloses(&held) {
                    let why = if facts.known {
                        "and what it can scroll to: it is cut off or drawn outside it"
                    } else {
                        "(clipping or scrolling?)"
                    };
                    push(
                        Rule::OutsideParent,
                        n.id,
                        format!("leaves the parent rectangle #{} {why}", parent.id),
                    );
                }
            }
        }
    }

    small_targets(snapshot, &by_id, facts, config, &mut push);
    duplicate_labels(snapshot, &mut push);
    focus_order(snapshot, facts, &mut push);
    // Below the project's error size, a small target is an error.
    if let Some(min) = config.small_target_error_below_dp {
        for f in findings.iter_mut().filter(|f| f.rule == Rule::SmallTarget) {
            let below = snapshot
                .find(f.node)
                .map(|n| facts.drawn(n))
                .is_some_and(|b| b.width < min || b.height < min);
            if below {
                f.severity = Severity::Error;
            }
        }
    }
    let mut report = AuditReport { findings };
    report.sort();
    report
}

/// The node whose rectangle has to hold `n`: its nearest ancestor, past the
/// controls `n` only stands beside and past where one of the two stands over
/// the window (a sheet over its page). A field owns the meter or the note under
/// it, a tab list its panels and a splitter its panes, all drawn across from
/// its long side; they are held by what holds the control. A tab, another part
/// of a tab list or a splitter and a control of a field belong inside it, and
/// so does whatever left it by an end.
fn holder<'a>(
    by_id: &HashMap<u64, &'a NodeView>,
    n: &NodeView,
    facts: &TreeFacts,
) -> Option<&'a NodeView> {
    const SLACK: f32 = 0.5;
    let b = n.bounds;
    let apart = |at: f32, len: f32, other: f32, other_len: f32| {
        at + len <= other + SLACK || other + other_len <= at + SLACK
    };
    let beside = |p: &NodeView| {
        let r = p.bounds;
        let below = apart(b.y, b.height, r.y, r.height);
        let across = if r.width >= r.height {
            below
        } else {
            apart(b.x, b.width, r.x, r.width)
        };
        let part = facts.part_of.get(&n.id) == Some(&p.id);
        match p.role.as_str() {
            "TextField" => below && !n.activatable && !n.focusable,
            "TabList" => across && n.role != "Tab" && !part,
            "Splitter" => across && !part,
            _ => false,
        }
    };
    let place = facts.place(n);
    let over = |p: &NodeView| {
        place
            .zip(facts.base_place(p.id))
            .is_some_and(|(n, p)| n.is_over_the_window_of(&p) || p.is_over_the_window_of(&n))
    };
    let mut at = n.parent.and_then(|p| by_id.get(&p).copied());
    // The root stands for the window, which holds every layer.
    while let Some(p) = at.filter(|p| beside(p) || (p.parent.is_some() && over(p))) {
        at = p.parent.and_then(|id| by_id.get(&id).copied());
    }
    at
}

fn layout_rect(r: Rect) -> LayoutRect {
    LayoutRect::new(r.x, r.y, r.width, r.height)
}

pub(super) fn encloses(outer: &LayoutRect, inner: &LayoutRect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.width <= outer.x + outer.width
        && inner.y + inner.height <= outer.y + outer.height
}

/// Sides that share this much or less, in dp, only touch.
pub(super) const ROUNDING: f32 = 0.01;

/// Whether the two share an area. Boxes that only touch do not, whatever the
/// rounding of their edges.
pub(super) fn overlaps(a: &LayoutRect, b: &LayoutRect) -> bool {
    let shared = a.intersect(*b);
    shared.width > ROUNDING && shared.height > ROUNDING
}

/// What a target keeps of `grown`, the area a finger reaches for it alone,
/// measured as the touch hit test
/// assigns presses ([`InteractionManager::pointer_hit`]): a press on another
/// focusable drawing goes to that one, and between two grown areas it goes
/// to the nearer center. So each neighbour cuts the grown area on the side it
/// stands, at its drawing edge, or halfway between the centers when it grows
/// too. A container around the target (the page's scroll area, a clickable
/// card) takes nothing, and neither does a part drawn inside the target that
/// does not grow: it has its own drawing, not the area around the target. Any
/// other neighbour whose drawing overlaps this one's leaves only the drawing.
///
/// [`InteractionManager::pointer_hit`]: crate::core::interaction::InteractionManager::pointer_hit
fn kept_touch_area(
    own: LayoutRect,
    grown: LayoutRect,
    others: impl Iterator<Item = (u64, LayoutRect, bool)>,
) -> (LayoutRect, Option<u64>) {
    let mut by = None;
    let (mut left, mut top) = (grown.x, grown.y);
    let (mut right, mut bottom) = (grown.x + grown.width, grown.y + grown.height);
    let (cx, cy) = (own.x + own.width * 0.5, own.y + own.height * 0.5);
    for (other_id, other, other_grows) in others {
        let reach = if other_grows {
            touch_area(other)
        } else {
            other
        };
        // A container under the target (scroll area, clickable card) does
        // not take the grown area: the touch hit test lets growth win there.
        if !overlaps(&grown, &reach) || encloses(&other, &own) {
            continue;
        }
        if !other_grows && encloses(&own, &other) {
            continue;
        }
        if overlaps(&own, &other) {
            return (own, Some(other_id));
        }
        let before = (left, top, right, bottom);
        let (ox, oy) = (other.x + other.width * 0.5, other.y + other.height * 0.5);
        // Where the neighbour's share starts, seen from this target's edge
        // `near` towards its edge `far` (the gap between them is >= 0 on the
        // chosen axis, since the drawings do not overlap).
        let cut = |near: f32, far: f32, own_c: f32, other_c: f32| {
            let c = if other_grows {
                far.min((own_c + other_c) * 0.5)
            } else {
                far
            };
            c.max(near)
        };
        // The side the neighbour stands on: the axis with the wider gap.
        let gap_x = (other.x - (own.x + own.width)).max(own.x - (other.x + other.width));
        let gap_y = (other.y - (own.y + own.height)).max(own.y - (other.y + other.height));
        if gap_x >= gap_y {
            if ox > cx {
                right = right.min(cut(own.x + own.width, other.x, cx, ox));
            } else {
                left = left.max(-cut(-own.x, -(other.x + other.width), -cx, -ox));
            }
        } else if oy > cy {
            bottom = bottom.min(cut(own.y + own.height, other.y, cy, oy));
        } else {
            top = top.max(-cut(-own.y, -(other.y + other.height), -cy, -oy));
        }
        if before != (left, top, right, bottom) {
            by = by.or(Some(other_id));
        }
    }
    let kept = LayoutRect::new(left, top, (right - left).max(0.0), (bottom - top).max(0.0));
    (kept, by)
}

/// A link in a line of text that says more than the link does: it is as tall
/// as its line (WCAG 2.5.8, Inline). A link that is all of some line is a
/// target like any other.
fn in_a_sentence(by_id: &HashMap<u64, &NodeView>, n: &NodeView) -> bool {
    let Some(label) = n.label.as_deref().map(str::trim).filter(|l| !l.is_empty()) else {
        return false;
    };
    let in_text = |text: &str| {
        text.lines().any(|line| line.contains(label))
            && !text.lines().any(|line| line.trim() == label)
    };
    n.role == "Link"
        && n.parent.and_then(|p| by_id.get(&p)).is_some_and(|p| {
            matches!(p.role.as_str(), "Group" | "StaticText")
                && p.value.as_deref().is_some_and(in_text)
        })
}

/// `small-target` over the touch area each target keeps and over the
/// drawing a pointer reaches. A part whose component handles its presses is
/// measured by the drawing and the finger area the component declares. What a
/// scroll area does not show takes nothing outside it, and what stands outside
/// a scroll area, or in a layer over it, takes nothing from a target that
/// scrolling moves clear of it. A floating window covers what is behind it.
fn small_targets(
    snapshot: &Snapshot,
    by_id: &HashMap<u64, &NodeView>,
    facts: &TreeFacts,
    config: AuditConfig,
    push: &mut impl FnMut(Rule, u64, String),
) {
    // A target scrolled out of view is measured once it shows.
    let shown = |n: &NodeView| {
        !n.hidden && !n.offscreen && !n.disabled && n.bounds.width > 0.0 && n.bounds.height > 0.0
    };
    let parents: HashMap<u64, Option<u64>> =
        snapshot.nodes.iter().map(|n| (n.id, n.parent)).collect();
    let areas = scrolled::areas(snapshot, facts);
    // Floating windows and dialogs, with their position in the tree.
    let floating: HashMap<u64, (usize, LayoutRect)> = snapshot
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.parent.is_some() && matches!(n.role.as_str(), "Window" | "Dialog"))
        .map(|(index, n)| (n.id, (index, layout_rect(n.bounds))))
        .collect();
    // Boxes the touch hit test sees: focusable ones win a press on their
    // drawing and grow; the others only take their drawing.
    let targets: Vec<scrolled::Target> = snapshot
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| shown(n) && (n.activatable || n.focusable))
        .map(|(index, node)| {
            let ancestors = ancestors_of(&parents, node.parent);
            // An area under the layer a target is in does not move it.
            let moves = |id: &u64| {
                areas.contains_key(id) && by_id.get(id).is_some_and(|a| facts.is_moved_by(node, a))
            };
            scrolled::Target {
                node,
                index,
                rect: layout_rect(node.bounds),
                grows: node.focusable,
                areas: ancestors.iter().copied().filter(moves).collect(),
                ancestors,
            }
        })
        .collect();
    let farthest: Vec<LayoutRect> = targets.iter().map(scrolled::Target::farthest).collect();
    let mut fixed = scrolled::Fixed::default();
    let tenth = |v: f32| (v * 10.0).round() / 10.0;
    for target in targets.iter().filter(|t| t.node.activatable) {
        let n = target.node;
        if in_a_sentence(by_id, n) {
            continue;
        }
        // A target its viewport cuts is measured whole, as one scrolled out
        // of view is once it shows.
        let visible = target.rect;
        let own = layout_rect(facts.drawn(n));
        let (width, height) = (tenth(own.width), tenth(own.height));
        let min_side = own.width.min(own.height);
        if min_side < config.min_pointer_target_dp {
            push(
                Rule::SmallTarget,
                n.id,
                format!(
                    "drawn {width}×{height} dp, below the {} dp a mouse or pen needs",
                    config.min_pointer_target_dp
                ),
            );
            continue;
        }
        if min_side >= config.min_target_dp {
            continue;
        }
        let declared = facts.declared_finger(n);
        let grown = match declared {
            Some(finger) => finger,
            None if n.focusable => touch_area(own),
            None => own,
        };
        // The windows this target is in, which cover what is behind them.
        let windows: Vec<(u64, usize, LayoutRect)> = target
            .ancestors
            .iter()
            .filter_map(|id| floating.get(id).map(|(index, r)| (*id, *index, *r)))
            .collect();
        let behind = |t: &scrolled::Target, window: u64, index: usize| {
            !t.ancestors.contains(&window)
                && match facts.place(t.node).zip(facts.base_place(window)) {
                    Some((t, window)) => window.is_over(&t),
                    None => t.index < index,
                }
        };
        // The target's own containers are under it wherever it is scrolled
        // to, even past the edge where they stop enclosing it. A component
        // that declares a finger area has shared it among its parts.
        let owner = facts.part_of.get(&n.id);
        let stranger = |t: &scrolled::Target| {
            t.node.id != n.id
                && !target.ancestors.contains(&t.node.id)
                && !(declared.is_some()
                    && owner.is_some()
                    && facts.part_of.get(&t.node.id) == owner)
        };
        // Neighbours, with the part of each that shows; none grows past the
        // target when only the drawing counts.
        let mut others: Vec<(&scrolled::Target, LayoutRect)> = Vec::new();
        if declared.is_some() || n.focusable {
            let near = targets.iter().zip(&farthest);
            for (t, _) in near.filter(|(_, far)| overlaps(far, &grown)) {
                let Some(rect) = stranger(t)
                    .then(|| t.shown_outside(&target.areas, n.id, &areas))
                    .flatten()
                else {
                    continue;
                };
                let shared = grown.intersect(t.reach(rect));
                let covered = windows
                    .iter()
                    .any(|(id, index, w)| encloses(w, &shared) && behind(t, *id, *index));
                // What stands where the target is cut off is no neighbour.
                let past_the_cut = overlaps(&own, &rect) && !overlaps(&visible, &rect);
                if !covered && !past_the_cut {
                    others.push((t, rect));
                }
            }
        }
        let measure = |others: &[(&scrolled::Target, LayoutRect)]| {
            let others = others.iter().map(|(t, rect)| (t.node.id, *rect, t.grows));
            kept_touch_area(own, grown, others)
        };
        let short = |kept: &LayoutRect| {
            kept.width + 0.01 < config.min_target_dp || kept.height + 0.01 < config.min_target_dp
        };
        let (mut kept, mut by) = measure(&others);
        if by.is_some() && short(&kept) && !target.areas.is_empty() {
            let meets = |t: &scrolled::Target| {
                stranger(t) && !windows.iter().any(|(id, index, _)| behind(t, *id, *index))
            };
            let freed =
                scrolled::area_that_frees(target, grown, &targets, &areas, &mut fixed, meets);
            if let Some(area) = freed {
                others.retain(|(t, _)| t.areas.contains(&area));
                (kept, by) = measure(&others);
            }
        }
        if !short(&kept) {
            continue;
        }
        let (kept_w, kept_h) = (kept.width.round(), kept.height.round());
        let min = config.min_target_dp;
        push(
            Rule::SmallTarget,
            n.id,
            match by {
                Some(other) => format!(
                    "drawn {width}×{height} dp; a finger reaches {kept_w}×{kept_h} dp, below the {min} dp minimum: #{other} takes the rest"
                ),
                None if declared.is_some() => format!(
                    "drawn {width}×{height} dp; its component gives a finger {kept_w}×{kept_h} dp, below the {min} dp minimum"
                ),
                None => format!(
                    "drawn {width}×{height} dp and does not receive focus, so a finger gets no larger area; the minimum is {min} dp"
                ),
            },
        );
    }
}

/// Ids from `parent` up to the root.
fn ancestors_of(parents: &HashMap<u64, Option<u64>>, mut parent: Option<u64>) -> Vec<u64> {
    let mut out = Vec::new();
    while let Some(id) = parent {
        if out.contains(&id) {
            break;
        }
        out.push(id);
        parent = parents.get(&id).copied().flatten();
    }
    out
}

fn interactive(n: &NodeView) -> bool {
    (n.activatable || n.focusable) && !n.hidden && !n.disabled
}

/// Roles of content items. A set repeats them on purpose (two cells
/// "0", two code lines "}") and the position in the set tells them apart.
const CONTENT_ITEM_ROLES: [&str; 5] = ["ListItem", "GridCell", "Row", "TreeItem", "Cell"];

/// The second and later interactive siblings sharing role and name.
/// Content items are left out; a text block (`Group` with a value)
/// is told apart by its text, which the screen reader reads after the name.
fn duplicate_labels(snapshot: &Snapshot, push: &mut impl FnMut(Rule, u64, String)) {
    let mut seen: HashMap<(Option<u64>, &str, String, &str), u64> = HashMap::new();
    for n in snapshot
        .nodes
        .iter()
        .filter(|n| interactive(n) && !CONTENT_ITEM_ROLES.contains(&n.role.as_str()))
    {
        let Some(label) = n.label.as_deref().map(str::trim).filter(|l| !l.is_empty()) else {
            continue;
        };
        let content = match n.role.as_str() {
            "Group" => n.value.as_deref().unwrap_or(""),
            _ => "",
        };
        let key = (n.parent, n.role.as_str(), label.to_lowercase(), content);
        match seen.get(&key) {
            Some(first) => push(
                Rule::DuplicateLabel,
                n.id,
                format!(
                    "{} \"{label}\" has the same name as its sibling #{first}: name each by what it does",
                    n.role
                ),
            ),
            None => {
                seen.insert(key, n.id);
            }
        }
    }
}

/// Where `node` shows when the keyboard reaches it: brought into every scroll
/// area above it that does not move `other` too.
fn reached_at(
    node: &NodeView,
    other: &NodeView,
    by_id: &HashMap<u64, &NodeView>,
    parents: &HashMap<u64, Option<u64>>,
    facts: &TreeFacts,
) -> Rect {
    let shared = ancestors_of(parents, other.parent);
    let mut r = node.bounds;
    for id in ancestors_of(parents, node.parent) {
        let Some(area) = by_id.get(&id) else {
            continue;
        };
        // The other node may itself be the scroll area this one is in.
        if shared.contains(&id) && facts.is_moved_by(other, area) {
            break;
        }
        let Some(scroll) = facts
            .scroll
            .get(&id)
            .filter(|_| facts.is_moved_by(node, area))
        else {
            continue;
        };
        let area = area.bounds;
        if scroll.x_max > 0.0 {
            r.width = r.width.min(area.width);
            r.x = r.x.min(area.x + area.width - r.width).max(area.x);
        }
        if scroll.y_max > 0.0 {
            r.height = r.height.min(area.height);
            r.y = r.y.min(area.y + area.height - r.height).max(area.y);
        }
    }
    r
}

/// A focusable node wholly above the previous one in focus order (the
/// tree order the keyboard follows), with the two in the same column. A
/// component that takes the focus itself is one Tab stop: past its last part
/// the keyboard leaves from the component.
fn focus_order(snapshot: &Snapshot, facts: &TreeFacts, push: &mut impl FnMut(Rule, u64, String)) {
    let by_id: HashMap<u64, &NodeView> = snapshot.nodes.iter().map(|n| (n.id, n)).collect();
    let parents: HashMap<u64, Option<u64>> =
        snapshot.nodes.iter().map(|n| (n.id, n.parent)).collect();
    let mut previous: Option<&NodeView> = None;
    for n in snapshot
        .nodes
        .iter()
        .filter(|n| n.focusable && !n.hidden && !n.offscreen && !n.disabled)
        .filter(|n| n.bounds.width > 0.0 && n.bounds.height > 0.0)
    {
        if let Some(p) = previous {
            let owner = facts.part_of.get(&p.id);
            let same_component = owner.is_some() && owner == facts.part_of.get(&n.id);
            // Thumbs and handles follow the order of their values, wherever
            // the values put them.
            let by_value = same_component && p.role == "Slider" && n.role == "Slider";
            let from = owner
                .filter(|_| !same_component)
                .and_then(|id| by_id.get(id).copied())
                .filter(|o| o.focusable)
                .unwrap_or(p);
            let a = reached_at(from, n, &by_id, &parents, facts);
            let b = reached_at(n, from, &by_id, &parents, facts);
            let same_column = b.x < a.x + a.width && a.x < b.x + b.width;
            if !by_value && same_column && b.y + b.height <= a.y {
                push(
                    Rule::FocusOrder,
                    n.id,
                    format!(
                        "the keyboard comes here from #{}, which is below it: focus moves back up",
                        from.id
                    ),
                );
            }
        }
        previous = Some(n);
    }
}

#[cfg(test)]
mod r78_small_target_tests {
    use crate::core::accessibility::{AccessibilityRole, AccessibilityTree, AccessibleNode};
    use crate::core::interaction::touch_area;
    use crate::core::widget::WidgetId;
    use crate::inspector::{audit, AuditConfig, Rule, Snapshot};
    use crate::layout::LayoutRect;

    /// Buttons (id, rect) under a window; `card` wraps them in a clickable
    /// focusable card.
    fn small(buttons: &[(u64, LayoutRect)], card: bool) -> Vec<u64> {
        let mut tree = AccessibilityTree::new();
        let root = WidgetId(1);
        let window = LayoutRect::new(0.0, 0.0, 600.0, 600.0);
        tree.insert_node(
            AccessibleNode::new(root, AccessibilityRole::Window, window),
            None,
        );
        let parent = if card {
            let c = AccessibleNode::new(
                WidgetId(100),
                AccessibilityRole::Button,
                LayoutRect::new(0.0, 0.0, 400.0, 200.0),
            )
            .with_label("card")
            .with_focusable(true);

            tree.insert_node(c, Some(root));
            WidgetId(100)
        } else {
            root
        };
        for (id, rect) in buttons {
            let b = AccessibleNode::new(WidgetId(*id), AccessibilityRole::Button, *rect)
                .with_label(format!("b{id}"))
                .with_focusable(true);

            tree.insert_node(b, Some(parent));
        }
        let mut ids: Vec<u64> = audit(&Snapshot::capture(&tree), AuditConfig::default())
            .findings
            .iter()
            .filter(|f| f.rule == Rule::SmallTarget)
            .map(|f| f.node)
            .collect();
        ids.sort_unstable();
        ids
    }

    /// A button below the fold of its scroll area (the parent no longer
    /// encloses it) is measured as if scrolled in: its own container never
    /// takes its touch area.
    #[test]
    fn a_button_past_its_scroll_area_edge_is_not_crowded_by_it() {
        assert!(small(&[(2, LayoutRect::new(10.0, 200.0, 100.0, 40.0))], true).is_empty());
        assert!(small(&[(2, LayoutRect::new(10.0, 180.0, 100.0, 40.0))], true).is_empty());
    }

    #[test]
    fn a_lone_40_dp_button_has_a_48_dp_touch_area() {
        assert_eq!(
            touch_area(LayoutRect::new(100.0, 100.0, 120.0, 40.0)),
            LayoutRect::new(100.0, 96.0, 120.0, 48.0)
        );
        assert!(small(&[(2, LayoutRect::new(100.0, 100.0, 120.0, 40.0))], false).is_empty());
    }

    #[test]
    fn spaced_40_dp_buttons_keep_their_touch_area() {
        let row = [
            (2, LayoutRect::new(100.0, 100.0, 40.0, 40.0)),
            (3, LayoutRect::new(148.0, 100.0, 40.0, 40.0)),
        ];
        assert!(small(&row, false).is_empty());
    }

    #[test]
    fn touching_40_dp_buttons_share_the_gap_and_both_fall_short() {
        let row = [
            (2, LayoutRect::new(100.0, 100.0, 40.0, 40.0)),
            (3, LayoutRect::new(140.0, 100.0, 40.0, 40.0)),
        ];
        assert_eq!(small(&row, false), vec![2, 3]);
    }

    #[test]
    fn a_drawing_below_24_dp_is_small_even_alone() {
        assert_eq!(
            small(&[(2, LayoutRect::new(100.0, 100.0, 18.0, 18.0))], false),
            vec![2]
        );
    }

    #[test]
    fn a_button_inside_a_clickable_card_keeps_its_grown_area() {
        assert!(small(&[(2, LayoutRect::new(100.0, 100.0, 40.0, 40.0))], true).is_empty());
    }
}

#[cfg(test)]
mod r78_duplicate_label_tests {
    use crate::core::accessibility::{AccessibilityRole, AccessibilityTree, AccessibleNode};
    use crate::core::widget::WidgetId;
    use crate::inspector::{audit, AuditConfig, Rule, Snapshot};
    use crate::layout::LayoutRect;

    fn duplicates(nodes: Vec<AccessibleNode>) -> usize {
        let mut tree = AccessibilityTree::new();
        let root = WidgetId(1);
        tree.insert_node(
            AccessibleNode::new(
                root,
                AccessibilityRole::Window,
                LayoutRect::new(0.0, 0.0, 600.0, 600.0),
            ),
            None,
        );
        for n in nodes {
            tree.insert_node(n, Some(root));
        }
        audit(&Snapshot::capture(&tree), AuditConfig::default())
            .findings
            .iter()
            .filter(|f| f.rule == Rule::DuplicateLabel)
            .count()
    }

    fn node(id: u64, role: AccessibilityRole, label: &str) -> AccessibleNode {
        AccessibleNode::new(
            WidgetId(id),
            role,
            LayoutRect::new(0.0, id as f32 * 50.0, 100.0, 48.0),
        )
        .with_label(label)
        .with_focusable(true)
    }

    #[test]
    fn two_buttons_with_one_name_are_still_a_finding() {
        let a = node(2, AccessibilityRole::Button, "Save");
        let b = node(3, AccessibilityRole::Button, "Save");
        assert_eq!(duplicates(vec![a, b]), 1);
    }

    #[test]
    fn repeated_content_items_are_not_a_finding() {
        let a = node(2, AccessibilityRole::ListItem, "}");
        let b = node(3, AccessibilityRole::ListItem, "}");
        let c = node(4, AccessibilityRole::GridCell, "0");
        let d = node(5, AccessibilityRole::GridCell, "0");
        assert_eq!(duplicates(vec![a, b, c, d]), 0);
    }

    #[test]
    fn text_blocks_are_told_apart_by_their_text() {
        let a = node(2, AccessibilityRole::Group, "Formatted text").with_value("First");
        let b = node(3, AccessibilityRole::Group, "Formatted text").with_value("Second");
        assert_eq!(duplicates(vec![a, b]), 0);
        let c = node(4, AccessibilityRole::Group, "Scroll area");
        let d = node(5, AccessibilityRole::Group, "Scroll area");
        assert_eq!(duplicates(vec![c, d]), 1);
    }
}

#[cfg(test)]
mod tree_rule_tests {
    use crate::core::accessibility::{
        AccessibilityRole, AccessibilityTree, AccessibleNode, AccessibleScroll,
    };
    use crate::core::widget::WidgetId;
    use crate::inspector::{audit_tree, AuditConfig, AuditReport, Rule, Severity};
    use crate::layout::LayoutRect;

    const ROOT: u64 = 1;

    fn window() -> AccessibilityTree {
        let mut tree = AccessibilityTree::new();
        let r = LayoutRect::new(0.0, 0.0, 800.0, 800.0);
        let root = AccessibleNode::new(WidgetId(ROOT), AccessibilityRole::Window, r);
        tree.insert_node(root, None);
        tree
    }

    fn node(id: u64, role: AccessibilityRole, r: [f32; 4]) -> AccessibleNode {
        AccessibleNode::new(WidgetId(id), role, LayoutRect::new(r[0], r[1], r[2], r[3]))
            .with_label(format!("n{id}"))
    }

    fn button(id: u64, r: [f32; 4]) -> AccessibleNode {
        node(id, AccessibilityRole::Button, r).with_focusable(true)
    }

    fn put(tree: &mut AccessibilityTree, n: AccessibleNode, parent: u64) {
        tree.insert_node(n, Some(WidgetId(parent)));
    }

    /// A part of `owner` with no widget of its own.
    fn part(tree: &mut AccessibilityTree, n: AccessibleNode, owner: u64) {
        tree.virtual_owners.insert(n.id, WidgetId(owner));
        put(tree, n, owner);
    }

    fn run(tree: &AccessibilityTree) -> AuditReport {
        audit_tree(tree, None, AuditConfig::default())
    }

    fn flagged(tree: &AccessibilityTree, rule: Rule) -> Vec<u64> {
        let report = run(tree);
        let of_rule = report.findings.iter().filter(|f| f.rule == rule);
        of_rule.map(|f| f.node).collect()
    }

    fn scroll(y: f32, y_max: f32) -> AccessibleScroll {
        AccessibleScroll {
            y,
            y_max,
            ..Default::default()
        }
    }

    /// What a scroll area can bring into view is inside it; what no scrolling
    /// reaches is not, and neither is what leaves a node that does not scroll.
    #[test]
    fn scrolled_content_is_not_outside_its_parent() {
        let group = |s: Option<AccessibleScroll>| {
            let mut g = node(2, AccessibilityRole::Group, [0.0, 100.0, 200.0, 100.0]);
            g.scroll = s;
            g
        };
        let outside = |s: Option<AccessibleScroll>, r: [f32; 4]| {
            let mut tree = window();
            put(&mut tree, group(s), ROOT);
            put(&mut tree, button(3, r), 2);
            !flagged(&tree, Rule::OutsideParent).is_empty()
        };
        let below = [0.0, 400.0, 100.0, 48.0];
        assert!(!outside(Some(scroll(0.0, 500.0)), below));
        assert!(outside(None, below), "the parent does not scroll");
        assert!(outside(Some(scroll(0.0, 100.0)), below), "past the end");
        assert!(outside(Some(scroll(500.0, 500.0)), below), "at the end");
        let above = [0.0, -300.0, 100.0, 48.0];
        assert!(!outside(Some(scroll(500.0, 500.0)), above));
        assert!(outside(Some(scroll(0.0, 500.0)), above));
        let sideways = [150.0, 120.0, 100.0, 48.0];
        assert!(outside(Some(scroll(0.0, 500.0)), sideways));

        // An item its list marked as scrolled out.
        let mut tree = window();
        put(&mut tree, group(None), ROOT);
        let area = LayoutRect::new(0.0, 100.0, 200.0, 100.0);
        put(&mut tree, button(3, below).within(area), 2);
        assert!(flagged(&tree, Rule::OutsideParent).is_empty());
    }

    /// A control owns what it draws beside itself; what holds the control has
    /// to hold that too. A part that leaves the control partly is still cut.
    #[test]
    fn what_stands_beside_its_control_is_held_by_the_container() {
        let outside = |owner: AccessibilityRole, child: AccessibilityRole, r: [f32; 4]| {
            let mut tree = window();
            let section = node(2, AccessibilityRole::Group, [0.0, 0.0, 200.0, 300.0]);
            put(&mut tree, section, ROOT);
            put(&mut tree, node(3, owner, [0.0, 100.0, 200.0, 48.0]), 2);
            put(&mut tree, node(4, child, r), 3);
            flagged(&tree, Rule::OutsideParent)
        };
        let below = [0.0, 148.0, 200.0, 32.0];
        let (field, tabs) = (AccessibilityRole::TextField, AccessibilityRole::TabList);
        let (meter, text) = (AccessibilityRole::Meter, AccessibilityRole::StaticText);
        assert!(outside(field, meter, below).is_empty());
        assert!(outside(tabs, text, below).is_empty());
        assert!(outside(AccessibilityRole::Splitter, text, below).is_empty());
        assert_eq!(outside(field, meter, [0.0, 148.0, 240.0, 32.0]), [4]);
        assert_eq!(outside(field, meter, [0.0, 130.0, 200.0, 32.0]), [4]);
        assert_eq!(outside(tabs, AccessibilityRole::Tab, below), [4]);
        assert_eq!(outside(AccessibilityRole::Group, text, below), [4]);
        // The panel of a tab list may be one control; the clear button of a
        // field may not stand under it.
        let pressed = AccessibilityRole::Button;
        assert!(meter_part_is_held(), "a part of the field too");
        assert!(outside(tabs, pressed, below).is_empty());
        assert_eq!(outside(field, pressed, below), [4]);
        // Pushed out by the end of the control: nobody's panel.
        for owner in [field, tabs, AccessibilityRole::Splitter] {
            for child in [pressed, meter] {
                assert_eq!(outside(owner, child, [204.0, 100.0, 48.0, 48.0]), [4]);
            }
        }
    }

    fn meter_part_is_held() -> bool {
        let mut tree = window();
        let field = node(3, AccessibilityRole::TextField, [0.0, 100.0, 200.0, 48.0]);
        put(&mut tree, field, ROOT);
        let meter = node(4, AccessibilityRole::Meter, [0.0, 148.0, 200.0, 32.0]);
        part(&mut tree, meter, 3);
        flagged(&tree, Rule::OutsideParent).is_empty()
    }

    /// Panes stand on both sides of a tall splitter, not past its ends, and a
    /// part of a control is never its panel.
    #[test]
    fn panes_stand_across_from_a_splitter() {
        let outside = |r: [f32; 4], own_part: bool| {
            let mut tree = window();
            let bar = node(2, AccessibilityRole::Splitter, [100.0, 0.0, 4.0, 300.0]);
            put(&mut tree, bar, ROOT);
            let pane = node(3, AccessibilityRole::Group, r);
            if own_part {
                part(&mut tree, pane, 2);
            } else {
                put(&mut tree, pane, 2);
            }
            !flagged(&tree, Rule::OutsideParent).is_empty()
        };
        assert!(!outside([0.0, 0.0, 100.0, 300.0], false));
        assert!(!outside([104.0, 0.0, 100.0, 300.0], false));
        assert!(outside([100.0, 300.0, 4.0, 40.0], false));
        assert!(outside([104.0, 0.0, 100.0, 300.0], true));
    }

    /// The boxes the hit test ranks, for a tree built by hand.
    fn stacked(boxes: &[(u64, [f32; 4], u32)]) {
        let hits: Vec<_> = boxes
            .iter()
            .map(|&(id, r, z_layer)| crate::core::interaction::WidgetHitBox {
                geometry: None,
                id: WidgetId(id),
                rect: LayoutRect::new(r[0], r[1], r[2], r[3]),
                clip: LayoutRect::new(0.0, 0.0, 800.0, 800.0),
                z_layer,
                is_focusable: true,
            })
            .collect();
        crate::inspector::note_stack(&hits);
    }

    /// A standard sheet lies over the end of its page, in the same scroll area:
    /// the page does not hold it, and its handle takes nothing from a button
    /// that scrolls clear of it. A panel of the page itself still does.
    #[test]
    fn a_sheet_over_the_page_is_like_a_fixed_bar() {
        const PAGE: [f32; 4] = [0.0, 0.0, 400.0, 760.0];
        const SHEET: [f32; 4] = [0.0, 700.0, 420.0, 60.0];
        const TARGET: [f32; 4] = [20.0, 658.0, 120.0, 40.0];
        const OK: [f32; 4] = [0.0, 700.0, 100.0, 56.0];
        // The panel has a box of its own, or only its owner (7) has one.
        let found = |layer: u32, y_max: f32, owner: u64| {
            let mut tree = window();
            let mut area = node(2, AccessibilityRole::Group, PAGE);
            area.scroll = Some(scroll(0.0, y_max));
            put(&mut tree, area, ROOT);
            put(&mut tree, button(4, TARGET), 2);
            put(&mut tree, node(3, AccessibilityRole::Group, SHEET), 2);
            let handle = button(5, [150.0, 700.0, 100.0, 48.0]);
            tree.virtual_owners.insert(handle.id, WidgetId(owner));
            put(&mut tree, handle, 3);
            put(&mut tree, button(6, OK), 3);
            stacked(&[
                (1, [0.0, 0.0, 800.0, 800.0], 0),
                (2, PAGE, 0),
                (owner, PAGE, 0),
                (4, TARGET, 0),
                (owner, SHEET, layer),
                (6, OK, layer.saturating_add(1)),
            ]);
            [Rule::SmallTarget, Rule::OutsideParent].map(|rule| flagged(&tree, rule))
        };
        let (over, none) = (u32::MAX / 2, Vec::new());
        assert_eq!(found(over, 400.0, 7), [none.clone(), none.clone()]);
        assert_eq!(found(over, 0.0, 7), [vec![4], none], "nothing scrolls");
        assert_eq!(found(1000, 400.0, 7), [vec![4], vec![3]]);
        assert_eq!(found(0, 400.0, 3), [vec![4], vec![3]]);
    }

    /// Whatever its layer, nothing goes past the window without a notice.
    #[test]
    fn what_stands_over_the_window_is_held_by_the_root() {
        let found = |x: f32| {
            let mut tree = window();
            put(&mut tree, button(4, [x, 100.0, 300.0, 56.0]), ROOT);
            stacked(&[
                (1, [0.0, 0.0, 800.0, 800.0], 0),
                (4, [x, 100.0, 300.0, 56.0], u32::MAX / 2),
            ]);
            flagged(&tree, Rule::OutsideParent)
        };
        assert_eq!(found(700.0), vec![4]);
        assert!(found(100.0).is_empty());
    }

    /// A swatch declared with its finger area passes the edge of its
    /// component by that margin; its drawing may not, and a part that declares
    /// nothing is held as it is.
    #[test]
    fn the_finger_margin_of_a_part_may_pass_the_edge() {
        let outside = |x: f32, drawn: Option<[f32; 4]>| {
            let mut tree = window();
            let group = node(2, AccessibilityRole::Group, [100.0, 100.0, 200.0, 100.0]);
            put(&mut tree, group, ROOT);
            let mut swatch = button(3, [x, 120.0, 48.0, 48.0]).with_focusable(false);
            if let Some([x, y, w, h]) = drawn {
                let finger = swatch.bounds;
                swatch = swatch.with_finger_area(LayoutRect::new(x, y, w, h), finger);
            }
            part(&mut tree, swatch, 2);
            !flagged(&tree, Rule::OutsideParent).is_empty()
        };
        assert!(!outside(94.0, Some([100.0, 126.0, 36.0, 36.0])));
        assert!(outside(80.0, Some([86.0, 126.0, 36.0, 36.0])));
        assert!(outside(94.0, None), "drawn at 48 dp, for all it says");
    }

    /// A part is measured by the drawing and the finger area its component
    /// declares, whatever its neighbours in the component are; other widgets
    /// still keep the presses on their drawings.
    #[test]
    fn a_declared_finger_area_is_what_counts() {
        let message = |finger: Option<[f32; 4]>, below: Option<f32>| {
            let mut tree = window();
            let bar = node(2, AccessibilityRole::TabList, [0.0, 100.0, 400.0, 36.0]);
            put(&mut tree, bar, ROOT);
            let tab = button(3, [0.0, 100.0, 120.0, 36.0]);
            part(&mut tree, tab, 2);
            // What a node declared goes with its id and its place.
            let id = if finger.is_some() { 4 } else { 6 };
            let mut close = button(id, [90.0, 106.0, 24.0, 24.0]).with_focusable(false);
            if let Some([x, y, w, h]) = finger {
                let drawn = close.bounds;
                close = close.with_finger_area(drawn, LayoutRect::new(x, y, w, h));
            }
            part(&mut tree, close, 2);
            if let Some(y) = below {
                put(&mut tree, button(5, [0.0, y, 400.0, 200.0]), ROOT);
            }
            let report = run(&tree);
            let of_close =
                |f: &&super::Finding| f.rule == Rule::SmallTarget && [4, 6].contains(&f.node);
            report
                .findings
                .iter()
                .find(of_close)
                .map(|f| f.message.clone())
        };
        let says = |m: Option<String>, part: &str| {
            let m = m.unwrap_or_default();
            assert!(m.contains(part), "{part}: {m}");
        };
        let whole = Some([72.0, 94.0, 48.0, 48.0]);
        assert_eq!(message(whole, None), None);
        assert_eq!(message(whole, Some(142.0)), None);
        says(message(whole, Some(136.0)), "reaches 48×42 dp");
        says(message(whole, Some(136.0)), "#5 takes the rest");
        let low = Some([72.0, 100.0, 48.0, 36.0]);
        says(message(low, Some(136.0)), "gives a finger 48×36 dp");
        says(message(None, None), "does not receive focus");
    }

    /// A page (0..700) that scrolls, over a fixed bar (700..764): the bar takes
    /// nothing from a button that scrolling moves clear of it.
    #[test]
    fn a_fixed_bar_takes_nothing_from_what_scrolls_clear_of_it() {
        let small = |s: Option<AccessibleScroll>, y: f32, bar_in_page: bool| {
            let mut tree = window();
            let mut page = node(2, AccessibilityRole::Group, [0.0, 0.0, 400.0, 700.0]);
            page.scroll = s;
            put(&mut tree, page, ROOT);
            put(&mut tree, button(3, [20.0, y, 120.0, 40.0]), 2);
            let bar = button(4, [0.0, 700.0, 100.0, 64.0]);
            put(&mut tree, bar, if bar_in_page { 2 } else { ROOT });
            flagged(&tree, Rule::SmallTarget).contains(&3)
        };
        for y in [658.0, 680.0, 740.0] {
            assert!(!small(Some(scroll(0.0, 400.0)), y, false), "{y}");
            assert!(small(None, y, false), "nothing scrolls: {y}");
            assert!(small(Some(scroll(0.0, 400.0)), y, true), "same page: {y}");
        }
        // At the end of the page, two dp from the bar, there is only the way
        // back down, which moves it further under the bar.
        assert!(small(Some(scroll(400.0, 400.0)), 658.0, false));
        assert!(small(Some(scroll(0.0, 1.0)), 658.0, false));
        assert!(!small(Some(scroll(0.0, 2.0)), 658.0, false));
        // A page that only scrolls sideways cannot lift it either.
        let sideways = AccessibleScroll {
            x_max: 10.0,
            ..Default::default()
        };
        assert!(small(Some(sideways), 658.0, false));
    }

    /// What a floating window covers takes nothing from a button in it; what
    /// is in the window with the button, or in another window, does.
    #[test]
    fn a_floating_window_covers_what_is_behind_it() {
        let small = |splitter_in: u64, window: [f32; 4]| {
            let mut tree = window_with_two_panels(window);
            put(&mut tree, splitter(), splitter_in);
            if splitter_in == ROOT {
                // Drawn before the windows.
                if let Some(drawn) = tree.children.get_mut(&WidgetId(ROOT)) {
                    drawn.rotate_right(1);
                }
            }
            flagged(&tree, Rule::SmallTarget).contains(&4)
        };
        let whole = [50.0, 50.0, 300.0, 300.0];
        assert!(!small(ROOT, whole));
        assert!(small(2, whole));
        assert!(small(3, whole));
        // The button leaves the window: there the splitter is not covered.
        assert!(small(ROOT, [50.0, 50.0, 300.0, 60.0]));
    }

    fn splitter() -> AccessibleNode {
        node(9, AccessibilityRole::Splitter, [150.0, 0.0, 4.0, 600.0]).with_focusable(true)
    }

    /// What is drawn over the window is not covered by it: a bar that comes
    /// after it in the tree or, when the tree was built with hit boxes, one
    /// the hit test ranks above it, wherever the tree has it.
    #[test]
    fn a_window_does_not_cover_what_is_over_it() {
        const FIRST: [f32; 4] = [50.0, 50.0, 300.0, 300.0];
        let small = |bar: [f32; 4]| {
            let mut tree = window_with_two_panels(FIRST);
            put(&mut tree, button(9, bar), ROOT);
            flagged(&tree, Rule::SmallTarget).contains(&4)
        };
        assert!(small([60.0, 142.0, 200.0, 48.0]));
        assert!(small([60.0, 120.0, 200.0, 56.0]));
        const BAR: [f32; 4] = [150.0, 0.0, 4.0, 600.0];
        let ranked = |bar_layer: u32, window_layer: u32| {
            let mut tree = window_with_two_panels(FIRST);
            put(&mut tree, splitter(), ROOT);
            stacked(&[(9, BAR, bar_layer), (2, FIRST, window_layer)]);
            flagged(&tree, Rule::SmallTarget).contains(&4)
        };
        assert!(!ranked(0, 1000), "after the window in the tree, under it");
        assert!(!ranked(0, 0), "the window is drawn last");
        assert!(ranked(1, 0));
    }

    /// Two floating windows (2 and 3), with button 4 in the first.
    fn window_with_two_panels(first: [f32; 4]) -> AccessibilityTree {
        let mut tree = window();
        put(&mut tree, node(2, AccessibilityRole::Window, first), ROOT);
        let second = node(3, AccessibilityRole::Window, [140.0, 0.0, 60.0, 600.0]);
        put(&mut tree, second, ROOT);
        put(&mut tree, button(4, [80.0, 100.0, 120.0, 40.0]), 2);
        tree
    }

    /// Segments that share an edge keep the area above and below them, even
    /// when the edge is rounded to two values.
    #[test]
    fn a_rounded_shared_edge_is_not_an_overlap() {
        let mut tree = window();
        put(&mut tree, button(2, [153.6, 100.0, 52.800_003, 40.0]), ROOT);
        put(&mut tree, button(3, [206.4, 100.0, 52.799_988, 40.0]), ROOT);
        assert!(flagged(&tree, Rule::SmallTarget).is_empty());
    }

    /// Clear of one fixed neighbour is not enough when the rest of the way is
    /// taken by another.
    #[test]
    fn a_target_has_to_clear_every_fixed_neighbour() {
        let small = |cover: f32| {
            let mut tree = window();
            let mut page = node(2, AccessibilityRole::Group, [0.0, 0.0, 400.0, 700.0]);
            page.scroll = Some(scroll(0.0, 900.0));
            put(&mut tree, page, ROOT);
            put(&mut tree, button(3, [20.0, 680.0, 120.0, 40.0]), 2);
            put(&mut tree, button(4, [0.0, 700.0, 100.0, 64.0]), ROOT);
            put(&mut tree, button(5, [0.0, 10.0, 100.0, cover]), ROOT);
            flagged(&tree, Rule::SmallTarget).contains(&3)
        };
        assert!(!small(500.0));
        assert!(small(660.0));
    }

    /// Content past the edge of its scroll area is not there for a finger.
    #[test]
    fn content_scrolled_away_takes_nothing_outside_its_area() {
        let small = |scrolls: bool| {
            let mut tree = window();
            let mut list = node(2, AccessibilityRole::Group, [0.0, 0.0, 400.0, 100.0]);
            list.scroll = scrolls.then_some(scroll(0.0, 400.0));
            put(&mut tree, list, ROOT);
            put(&mut tree, button(3, [0.0, 150.0, 100.0, 56.0]), 2);
            put(&mut tree, button(4, [20.0, 160.0, 120.0, 40.0]), ROOT);
            flagged(&tree, Rule::SmallTarget).contains(&4)
        };
        assert!(!small(true));
        assert!(small(false));
    }

    /// An item its viewport cuts is measured whole; an item too small when
    /// whole is still too small, and the project's error size reads the same
    /// rectangle.
    #[test]
    fn a_cut_item_is_measured_whole() {
        let small = |height: f32, shown: f32, below: Option<u64>| {
            let mut tree = window();
            let list = LayoutRect::new(0.0, 0.0, 200.0, 100.0 + shown);
            let cell = node(
                910,
                AccessibilityRole::GridCell,
                [0.0, 100.0, 120.0, height],
            );
            put(&mut tree, cell.with_activatable(true).within(list), ROOT);
            // A button under the list, where the cut part would be.
            if let Some(id) = below {
                put(
                    &mut tree,
                    button(id, [0.0, 100.0 + shown, 120.0, 48.0]),
                    ROOT,
                );
            }
            let config = AuditConfig {
                small_target_error_below_dp: Some(24.0),
                ..AuditConfig::default()
            };
            let report = audit_tree(&tree, None, config);
            let of_cell = |f: &&super::Finding| f.rule == Rule::SmallTarget && f.node == 910;
            report.findings.iter().find(of_cell).map(|f| f.severity)
        };
        assert_eq!(small(52.0, 44.0, None), None);
        assert_eq!(small(52.0, 16.0, None), None);
        assert_eq!(small(52.0, 16.0, Some(3)), None);
        assert_eq!(small(20.0, 10.0, None), Some(Severity::Error));
        assert_eq!(small(40.0, 10.0, None), Some(Severity::Warning));
    }

    /// A close button drawn inside a tab takes its own drawing, not the area
    /// that grows around the tab. One that grows itself does share it.
    #[test]
    fn a_part_inside_a_target_leaves_its_grown_area() {
        let tab_is_small = |close_grows: bool| {
            let mut tree = window();
            let tab = node(2, AccessibilityRole::Tab, [0.0, 100.0, 101.0, 36.0]);
            put(&mut tree, tab.with_focusable(true), ROOT);
            let close = button(3, [53.0, 100.0, 48.0, 36.0]).with_focusable(close_grows);
            put(&mut tree, close, ROOT);
            flagged(&tree, Rule::SmallTarget).contains(&2)
        };
        assert!(!tab_is_small(false));
        assert!(tab_is_small(true));
    }

    #[test]
    fn a_link_in_a_sentence_may_be_as_tall_as_its_line() {
        let small = |role: AccessibilityRole, text: &str| {
            let mut tree = window();
            let block = node(2, role, [0.0, 0.0, 400.0, 200.0]).with_value(text);
            put(&mut tree, block, ROOT);
            let mut link = node(3, AccessibilityRole::Link, [40.0, 20.0, 100.0, 18.0]);
            link.label = Some("Material guide".to_owned());
            put(&mut tree, link, 2);
            !flagged(&tree, Rule::SmallTarget).is_empty()
        };
        let text = AccessibilityRole::Group;
        assert!(!small(text, "First.\nSee the Material guide or ask."));
        assert!(small(text, "Material guide"));
        assert!(small(text, "First paragraph.\nMaterial guide"));
        assert!(small(text, "The link is elsewhere."));
        let list = AccessibilityRole::List;
        assert!(small(list, "See the Material guide or ask."));
    }

    /// The messages read as sentences, with sizes of one decimal at most.
    #[test]
    fn small_target_messages_are_clean() {
        let mut tree = window();
        put(&mut tree, button(2, [0.0, 0.0, 40.056_03, 40.0]), ROOT);
        put(&mut tree, button(3, [40.056_03, 0.0, 40.0, 40.0]), ROOT);
        let quiet = button(4, [0.0, 200.0, 40.0, 40.0]).with_focusable(false);
        put(&mut tree, quiet, ROOT);
        put(&mut tree, button(5, [0.0, 400.0, 23.64, 40.0]), ROOT);
        let report = run(&tree);
        let text = report.to_text();
        for part in [
            "drawn 40.1×40 dp; a finger reaches",
            "below the 48 dp minimum: #3 takes the rest",
            "so a finger gets no larger area; the minimum is 48 dp",
            "drawn 23.6×40 dp, below the 24 dp",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(!text.contains("  "), "{text}");
    }

    /// Steps of a stepper (one Tab stop) with a button between the first and
    /// the last: Tab goes from the stepper to the button, never from a step.
    #[test]
    fn parts_of_one_tab_stop_are_not_tab_stops() {
        let climbs = |button_y: f32| {
            let mut tree = window();
            put(&mut tree, button(2, [0.0, 100.0, 300.0, 300.0]), ROOT);
            for (id, y) in [(3, 100.0), (4, 250.0), (5, 350.0)] {
                part(&mut tree, button(id, [0.0, y, 300.0, 48.0]), 2);
            }
            put(&mut tree, button(6, [20.0, button_y, 100.0, 48.0]), 2);
            let report = run(&tree);
            let found = report.findings.iter().find(|f| f.rule == Rule::FocusOrder);
            found.map(|f| (f.node, f.message.contains("from #2,")))
        };
        assert_eq!(climbs(160.0), None);
        assert_eq!(climbs(20.0), Some((6, true)), "above the stepper itself");
    }

    /// Thumbs follow their values; other parts, and sliders of their own,
    /// follow the screen.
    #[test]
    fn only_thumbs_of_one_control_may_climb() {
        let climbs = |role: AccessibilityRole, one_control: bool| {
            let mut tree = window();
            let owner = node(2, AccessibilityRole::Group, [0.0, 0.0, 48.0, 400.0]);
            put(&mut tree, owner, ROOT);
            for (id, y) in [(3, 300.0), (4, 100.0)] {
                let thumb = node(id, role, [0.0, y, 48.0, 48.0]).with_focusable(true);
                if one_control {
                    part(&mut tree, thumb, 2);
                } else {
                    put(&mut tree, thumb, 2);
                }
            }
            !flagged(&tree, Rule::FocusOrder).is_empty()
        };
        assert!(!climbs(AccessibilityRole::Slider, true));
        assert!(climbs(AccessibilityRole::Slider, false));
        assert!(climbs(AccessibilityRole::Button, true));
    }

    /// Focus scrolls what it reaches into view, so content past the edge of a
    /// scroll area is compared where it will show.
    #[test]
    fn scrolled_content_is_compared_where_focus_shows_it() {
        let climbs = |scrolls: bool, inner: &[(u64, f32)], after: Option<f32>, focusable: bool| {
            let mut tree = window();
            let mut area = node(2, AccessibilityRole::Group, [0.0, 100.0, 300.0, 200.0]);
            area.is_focusable = focusable;
            area.scroll = scrolls.then_some(scroll(400.0, 900.0));
            put(&mut tree, area, ROOT);
            for &(id, y) in inner {
                put(&mut tree, button(id, [0.0, y, 100.0, 48.0]), 2);
            }
            if let Some(y) = after {
                put(&mut tree, button(9, [0.0, y, 100.0, 48.0]), ROOT);
            }
            !flagged(&tree, Rule::FocusOrder).is_empty()
        };
        // The end of a long preview, then the control after it.
        assert!(!climbs(true, &[(3, 900.0)], Some(320.0), false));
        assert!(climbs(false, &[(3, 900.0)], Some(320.0), false));
        assert!(climbs(true, &[(3, 900.0)], Some(20.0), false));
        // Inside one scroll area the order is the drawn one.
        assert!(climbs(true, &[(3, 500.0), (4, 400.0)], None, false));
        // From a focusable scroll area to its first child, scrolled out above.
        assert!(!climbs(true, &[(3, -50.0)], None, true));
        assert!(climbs(false, &[(3, -50.0)], None, true));
    }
}
