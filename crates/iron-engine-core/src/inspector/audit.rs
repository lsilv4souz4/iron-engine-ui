//! Auditor: accessibility and Material Design 3 rules over a snapshot.

use super::json;
use super::snapshot::{Rect, Snapshot};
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
    /// Node outside its parent's rectangle.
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
    /// Enables the `outside-parent` rule (many false positives with scrolling).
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

/// Runs all the rules over the snapshot.
pub fn audit(snapshot: &Snapshot, config: AuditConfig) -> AuditReport {
    let mut findings = Vec::new();
    let mut push = |rule: Rule, node: u64, message: String| {
        findings.push(Finding {
            rule,
            severity: rule.severity(),
            node,
            message,
        });
    };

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
        if config.check_outside_parent && !n.hidden {
            if let Some(parent) = n.parent.and_then(|p| snapshot.find(p)) {
                let has_area = b.width > 0.0 && b.height > 0.0;
                if has_area && !parent.bounds.encloses(&b) {
                    push(
                        Rule::OutsideParent,
                        n.id,
                        format!(
                            "leaves the parent rectangle #{} (clipping or scrolling?)",
                            parent.id
                        ),
                    );
                }
            }
        }
    }

    small_targets(snapshot, config, &mut push);
    duplicate_labels(snapshot, &mut push);
    focus_order(snapshot, &mut push);
    // Below the project's error size, a small target is an error.
    if let Some(min) = config.small_target_error_below_dp {
        for f in findings.iter_mut().filter(|f| f.rule == Rule::SmallTarget) {
            let below = snapshot
                .find(f.node)
                .is_some_and(|n| n.bounds.width < min || n.bounds.height < min);
            if below {
                f.severity = Severity::Error;
            }
        }
    }
    let mut report = AuditReport { findings };
    report.sort();
    report
}

fn layout_rect(r: Rect) -> LayoutRect {
    LayoutRect::new(r.x, r.y, r.width, r.height)
}

fn encloses(outer: &LayoutRect, inner: &LayoutRect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.width <= outer.x + outer.width
        && inner.y + inner.height <= outer.y + outer.height
}

fn overlaps(a: &LayoutRect, b: &LayoutRect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

/// The touch area a target keeps, measured as the touch hit test
/// assigns presses ([`InteractionManager::pointer_hit`]): a press on another
/// focusable drawing goes to that one, and between two grown areas it goes
/// to the nearer center. So each neighbour cuts the grown area on the side it
/// stands, at its drawing edge, or halfway between the centers when it grows
/// too. A container around the target (the page's scroll area, a clickable
/// card) takes nothing; a neighbour whose drawing overlaps this one's leaves
/// only the drawing.
///
/// [`InteractionManager::pointer_hit`]: crate::core::interaction::InteractionManager::pointer_hit
fn kept_touch_area(
    own: LayoutRect,
    focusable: bool,
    others: impl Iterator<Item = (u64, LayoutRect, bool)>,
) -> (LayoutRect, Option<u64>) {
    if !focusable {
        return (own, None);
    }
    let mut by = None;
    let grown = touch_area(own);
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
        if overlaps(&own, &other) {
            return (own, Some(other_id));
        }
        by = by.or(Some(other_id));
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
    }
    let kept = LayoutRect::new(left, top, (right - left).max(0.0), (bottom - top).max(0.0));
    (kept, by)
}

/// `small-target` over the touch area each target keeps and over the
/// drawing a pointer reaches.
fn small_targets(
    snapshot: &Snapshot,
    config: AuditConfig,
    push: &mut impl FnMut(Rule, u64, String),
) {
    let shown = |n: &&super::snapshot::NodeView| {
        // A target scrolled out of view is measured once it shows.
        !n.hidden && !n.offscreen && !n.disabled && n.bounds.width > 0.0 && n.bounds.height > 0.0
    };
    // Boxes the touch hit test sees: focusable ones win a press on their
    // drawing and grow; the others only take their drawing.
    let targets: Vec<(u64, LayoutRect, bool)> = snapshot
        .nodes
        .iter()
        .filter(shown)
        .filter(|n| n.activatable || n.focusable)
        .map(|n| (n.id, layout_rect(n.bounds), n.focusable))
        .collect();
    let parents: std::collections::HashMap<u64, Option<u64>> =
        snapshot.nodes.iter().map(|n| (n.id, n.parent)).collect();
    for n in snapshot
        .nodes
        .iter()
        .filter(shown)
        .filter(|n| n.activatable)
    {
        let own = layout_rect(n.bounds);
        let min_side = own.width.min(own.height);
        if min_side < config.min_pointer_target_dp {
            push(
                Rule::SmallTarget,
                n.id,
                format!(
                    "drawn {}×{} dp, below the {} dp a mouse or pen needs",
                    own.width, own.height, config.min_pointer_target_dp
                ),
            );
            continue;
        }
        if min_side >= config.min_target_dp {
            continue;
        }
        // The target's own containers are under it wherever it is
        // scrolled to, even past the edge where they stop enclosing it.
        let ancestors = ancestors_of(&parents, n.parent);
        let (kept, by) = kept_touch_area(
            own,
            n.focusable,
            targets
                .iter()
                .filter(|(id, _, _)| *id != n.id && !ancestors.contains(id))
                .map(|(id, r, grows)| (*id, *r, *grows)),
        );
        if kept.width + 0.01 < config.min_target_dp || kept.height + 0.01 < config.min_target_dp {
            push(
                Rule::SmallTarget,
                n.id,
                match by {
                    Some(other) => format!(
                        "drawn {}×{} dp; a finger reaches {:.0}×{:.0} dp, below the {} dp                          minimum: #{other} takes the rest",
                        own.width, own.height, kept.width, kept.height, config.min_target_dp
                    ),
                    None => format!(
                        "drawn {}×{} dp and does not receive focus, so a finger gets no                          larger area; the minimum is {} dp",
                        own.width, own.height, config.min_target_dp
                    ),
                },
            );
        }
    }
}

/// Ids from `parent` up to the root.
fn ancestors_of(
    parents: &std::collections::HashMap<u64, Option<u64>>,
    mut parent: Option<u64>,
) -> Vec<u64> {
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

fn interactive(n: &super::snapshot::NodeView) -> bool {
    (n.activatable || n.focusable) && !n.hidden && !n.disabled
}

/// Roles of content items. A set repeats them on purpose (two cells
/// "0", two code lines "}") and the position in the set tells them apart.
const CONTENT_ITEM_ROLES: [&str; 5] = ["ListItem", "GridCell", "Row", "TreeItem", "Cell"];

/// The second and later interactive siblings sharing role and name.
/// Content items are left out; a text block (`Group` with a value)
/// is told apart by its text, which the screen reader reads after the name.
fn duplicate_labels(snapshot: &Snapshot, push: &mut impl FnMut(Rule, u64, String)) {
    let mut seen: std::collections::HashMap<(Option<u64>, &str, String, &str), u64> =
        std::collections::HashMap::new();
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

/// A focusable node wholly above the previous one in focus order (the
/// tree order the keyboard follows), with the two in the same column.
fn focus_order(snapshot: &Snapshot, push: &mut impl FnMut(Rule, u64, String)) {
    let mut previous: Option<&super::snapshot::NodeView> = None;
    for n in snapshot
        .nodes
        .iter()
        .filter(|n| n.focusable && !n.hidden && !n.offscreen && !n.disabled)
    {
        let b = n.bounds;
        if b.width <= 0.0 || b.height <= 0.0 {
            continue;
        }
        if let Some(p) = previous {
            let a = p.bounds;
            let same_column = b.x < a.x + a.width && a.x < b.x + b.width;
            if same_column && b.y + b.height <= a.y {
                push(
                    Rule::FocusOrder,
                    n.id,
                    format!(
                        "the keyboard comes here from #{}, which is below it: focus moves back up",
                        p.id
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
