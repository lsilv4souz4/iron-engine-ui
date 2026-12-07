//! How a tool call names a node.
//!
//! Two ways to point at a node reach the same tree:
//!
//! - `selector`: text in the grammar of [`iron_engine_core::core::selector`];
//! - the older fields `role`, `label` and `label_exact`, turned into selectors
//!   by [`legacy_selectors`] so there is one label match in the workspace
//!   ([`NameMatch`]). Two things have no form in the grammar and keep their own
//!   path in [`McpServer::resolve`]: `id` (a node by number) and `tag` (the
//!   newest tagged widget on screen, where `@tag` answers every tagged one).
//!
//! Giving `selector` together with an older field is an error that names the
//! field to drop. Every message here is written for the person or the model
//! that reads it next: what happened, and what to do.

use super::*;
use iron_engine_core::core::accessibility::AccessibilityRole;
use iron_engine_core::core::selector::{NameMatch, Segment, Selector};

/// Older fields that name a node; they cannot be mixed with `selector`.
const OLD_FIELDS: [&str; 5] = ["id", "tag", "label", "label_exact", "role"];

/// Most candidates listed in a "more than one node" answer.
const MAX_CANDIDATES: usize = 5;

/// The selectors that mean what `role`, `label` and `label_exact` meant before
/// the selector existed, in the order they are tried: the first that finds a
/// node wins. The label is compared without the spaces at its ends and without
/// case, equal first and, unless `exact_only`, containing next (an empty label
/// never matches by containing). `None` when the role name is one no role has,
/// which matched nothing before and still matches nothing.
pub(super) fn legacy_selectors(
    role: Option<&str>,
    label: Option<&str>,
    exact_only: bool,
) -> Option<Vec<Selector>> {
    let roles = match role {
        Some(name) => vec![AccessibilityRole::from_name(name)?],
        None => Vec::new(),
    };
    let segment = |name: Option<NameMatch>| {
        Selector::from_segments(vec![Segment {
            roles: roles.clone(),
            name,
            ..Segment::default()
        }])
    };
    let Some(label) = label.map(str::trim) else {
        return Some(vec![segment(None)]);
    };
    let mut queries = vec![segment(Some(NameMatch::equals(label)))];
    if !exact_only && !label.is_empty() {
        queries.push(segment(Some(NameMatch::contains(label))));
    }
    Some(queries)
}

/// `#id role "label"`, one line, for the candidates of an ambiguous answer;
/// a node scrolled out of its area or hidden says so.
pub(super) fn candidate_line(node: &AccessibleNode) -> String {
    let label = node.label.as_deref().unwrap_or("");
    let shown: String = label.chars().take(40).collect();
    let more = if shown.len() < label.len() { "…" } else { "" };
    let place = if node.hidden {
        " (hidden)"
    } else if node.offscreen {
        " (scrolled out of view)"
    } else {
        ""
    };
    format!(
        "#{} {} {:?}{more}{place}",
        node.id.0,
        node.role.short().to_lowercase(),
        shown
    )
}

/// The candidates of a "several nodes labeled" answer, one per line, each
/// with its role, label and whether it is out of view: the reader sees which
/// one it meant instead of a bare list of ids (IMM-V2).
pub(super) fn candidates(many: &[&AccessibleNode]) -> String {
    let lines: Vec<String> = many.iter().take(6).map(|n| candidate_line(n)).collect();
    format!(
        ":
{}",
        lines.join(
            "
"
        )
    )
}

impl McpServer {
    /// The node a label means among several matches: the only one a person
    /// could use (enabled, and focusable or activatable), and, with
    /// `on_screen`, among several of those the only one on screen
    /// ([`on_screen`](Self::on_screen)): an item of an open menu wins over a
    /// row of the same name scrolled out of a list (IMM-V2). `None` when that
    /// still leaves more than one, or none.
    pub(super) fn prefer_usable<'a>(
        &self,
        many: &[&'a AccessibleNode],
        on_screen: bool,
    ) -> Option<&'a AccessibleNode> {
        let usable: Vec<&AccessibleNode> = many
            .iter()
            .copied()
            .filter(|n| !n.is_disabled && (n.is_focusable || n.activates()))
            .collect();
        if let [one] = usable.as_slice() {
            return Some(one);
        }
        if !on_screen {
            return None;
        }
        let on_screen: Vec<&AccessibleNode> =
            usable.into_iter().filter(|n| self.on_screen(n)).collect();
        match on_screen.as_slice() {
            [one] => Some(one),
            _ => None,
        }
    }

    /// Whether some of `node` shows in the window: not hidden, not marked
    /// offscreen, inside the window and, for a node of a widget, inside
    /// every scrolling area above it. A virtual node (an item drawn by its
    /// owner, such as the rows of an open menu on the overlay layer) is
    /// judged by its own flag and the window only: its owner clips it
    /// ([`AccessibleNode::within`]), and the areas above the owner do not
    /// clip a popup.
    pub(super) fn on_screen(&self, node: &AccessibleNode) -> bool {
        let Some(tree) = self.tree.as_ref() else {
            return false;
        };
        let shows = |area: iron_engine_core::layout::LayoutRect| {
            let r = node.bounds.intersect(area);
            r.width > 0.0 && r.height > 0.0
        };
        if node.hidden || node.offscreen {
            return false;
        }
        if let Some(window) = tree.root.as_ref().map(|r| r.bounds) {
            if window.width > 0.0 && window.height > 0.0 && !shows(window) {
                return false;
            }
        }
        if tree.virtual_owners.contains_key(&node.id) {
            return true;
        }
        let parents: HashMap<WidgetId, WidgetId> = tree
            .children
            .iter()
            .flat_map(|(parent, kids)| kids.iter().map(move |kid| (*kid, *parent)))
            .collect();
        let mut at = node.id;
        while let Some(parent) = parents.get(&at).copied() {
            if let Some(area) = tree.nodes.get(&parent).filter(|p| p.scroll.is_some()) {
                if !shows(area.bounds) {
                    return false;
                }
            }
            if parent == at {
                break;
            }
            at = parent;
        }
        true
    }

    /// Nodes of `role` (any case: `tab`, `textfield`) whose label is `label`
    /// (equal first, then containing unless `exact_only`), in tree order.
    pub(super) fn matching(
        &self,
        role: Option<&str>,
        label: Option<&str>,
        exact_only: bool,
    ) -> Result<Vec<&AccessibleNode>, String> {
        self.label_matches(role, label, exact_only, false)
    }

    /// The one label match: the older fields through [`legacy_selectors`].
    /// With `activatable` only nodes that activate count, and the "containing"
    /// step runs when no activatable node is equal.
    pub(super) fn label_matches(
        &self,
        role: Option<&str>,
        label: Option<&str>,
        exact_only: bool,
        activatable: bool,
    ) -> Result<Vec<&AccessibleNode>, String> {
        let tree = self.tree.as_ref().ok_or("no frame yet")?;
        let Some(queries) = legacy_selectors(role, label, exact_only) else {
            return Ok(Vec::new());
        };
        for query in &queries {
            let found: Vec<&AccessibleNode> = query
                .select(tree)
                .iter()
                .filter_map(|id| tree.nodes.get(id))
                .filter(|n| !activatable || n.activates())
                .collect();
            if !found.is_empty() {
                return Ok(found);
            }
        }
        Ok(Vec::new())
    }

    /// The other nodes the `label` of `args` names (equal or containing),
    /// beside `chosen`, as a sentence to add to a refusal: a click refused
    /// on one node must not hide that the label also named others (IMM-V2).
    /// Empty without a label or without others.
    pub(super) fn other_label_matches(&self, args: &Json, chosen: WidgetId) -> String {
        let Some(label) = args.get("label").and_then(Json::as_str) else {
            return String::new();
        };
        let Some(tree) = self.tree.as_ref() else {
            return String::new();
        };
        let role = args.get("role").and_then(Json::as_str);
        let exact = super::dev::label_exact(args);
        let Some(queries) = legacy_selectors(role, Some(label), exact) else {
            return String::new();
        };
        let mut seen = std::collections::HashSet::from([chosen]);
        let others: Vec<&AccessibleNode> = queries
            .iter()
            .flat_map(|q| q.select(tree))
            .filter(|id| seen.insert(*id))
            .filter_map(|id| tree.nodes.get(&id))
            .collect();
        if others.is_empty() {
            return String::new();
        }
        let mut lines: Vec<String> = others
            .iter()
            .take(MAX_CANDIDATES)
            .map(|n| candidate_line(n))
            .collect();
        if others.len() > MAX_CANDIDATES {
            lines.push(format!("and {} more", others.len() - MAX_CANDIDATES));
        }
        format!(
            ". The label {label:?} also names other nodes; give id= (or a selector) for the one you mean:\n{}",
            lines.join("\n")
        )
    }

    /// The `selector` argument, checked: a text, and none of the older fields.
    pub(super) fn selector_arg<'a>(&self, args: &'a Json) -> Result<Option<&'a str>, String> {
        let Some(value) = args.get("selector") else {
            return Ok(None);
        };
        let text = value.as_str().ok_or(
            "selector must be text, for example role=button name=Save (see the tool's description for the grammar)",
        )?;
        if let Some(field) = OLD_FIELDS.iter().find(|f| args.get(f).is_some()) {
            return Err(format!(
                "give either selector or the older fields (id, tag, label, label_exact, role), not both: this call has selector and {field}. Drop {field} and say it in the selector (role=button name=Save, or @tag), or drop selector"
            ));
        }
        Ok(Some(text))
    }

    /// Nodes a selector text matches, in tree order. A text that does not parse
    /// is an error with the byte position, what was expected and an example.
    pub(super) fn select_text(&self, text: &str) -> Result<Vec<&AccessibleNode>, String> {
        let tree = self.tree.as_ref().ok_or("no frame yet")?;
        let selector = Selector::parse(text).map_err(|e| e.to_string())?;
        Ok(selector
            .select(tree)
            .iter()
            .filter_map(|id| tree.nodes.get(id))
            .collect())
    }

    /// The one node a selector text must match, or an answer that says how many
    /// matched and what to change.
    pub(super) fn one_by_selector(&self, text: &str) -> Result<&AccessibleNode, String> {
        let nodes = self.select_text(text)?;
        self.single(text, &nodes)
    }

    /// `nodes` (the matches of `text`) as the one node a tool needs.
    pub(super) fn single<'a>(
        &self,
        text: &str,
        nodes: &[&'a AccessibleNode],
    ) -> Result<&'a AccessibleNode, String> {
        match nodes {
            [one] => Ok(one),
            [] => {
                let total = self.tree.as_ref().map_or(0, |t| t.nodes.len());
                Err(format!(
                    "no node matched selector {text:?} (0 of {total} nodes). Read the names and roles with inspect_tree, then loosen the selector: name~=part for part of a name, no state=, or another role="
                ))
            }
            many => {
                let mut lines: Vec<String> = many
                    .iter()
                    .take(MAX_CANDIDATES)
                    .map(|n| candidate_line(n))
                    .collect();
                if many.len() > MAX_CANDIDATES {
                    lines.push(format!("and {} more", many.len() - MAX_CANDIDATES));
                }
                Err(format!(
                    "{} nodes matched selector {text:?}; this tool needs exactly one. Add nth=1 for the first (nth=-1 for the last), or a filter such as role=, name= or state=. Candidates:\n{}",
                    many.len(),
                    lines.join("\n")
                ))
            }
        }
    }
}
