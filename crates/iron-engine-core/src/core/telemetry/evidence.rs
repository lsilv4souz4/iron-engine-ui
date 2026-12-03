//! Evidence of dead clicks and rage bursts.
//!
//! The raw event ring can be trimmed by an export (the web beacon keeps only
//! the newest raw events), so the events of a dead click on one page could be
//! gone from the file that reports it. This module keeps, apart from the ring,
//! a bounded list of **full records**: for every dead click the press/release
//! pair, where it happened, what was under the pointer (the hit-test chain)
//! and the raw events just before it; for every rage burst the same for each
//! click of the burst.
//!
//! * Bounded: at most [`EVIDENCE_CAPACITY`] entries (the oldest leave and are
//!   counted), [`EVIDENCE_CONTEXT_EVENTS`] context events and
//!   [`HIT_CHAIN_MAX`] widgets per chain.
//! * Exported in full by every export; a size-limited export trims raw events
//!   first, then the context windows, never the click records.
//! * Privacy: the same target description as the raw events (type, role,
//!   label = the control's name, truncated); never a value or typed text.
//! * No work at rest: it only runs on a pointer release that ends a click.
use super::json::{self, JsonWriter};
use super::{short_type_name, truncate_label, Store, TelemetryEvent};
use crate::core::accessibility::AccessibilityRole;
use crate::core::coords::LogicalPoint;
use crate::core::interaction::{InteractionManager, WidgetHitBox};
use crate::core::widget::{Widget, WidgetId};
use crate::layout::LayoutRect;
use crate::time::Duration;
use std::collections::{HashMap, VecDeque};

/// Entries kept (dead clicks and rage bursts together).
pub const EVIDENCE_CAPACITY: usize = 200;
/// Raw events before a click kept inline in its entry.
pub const EVIDENCE_CONTEXT_EVENTS: usize = 20;
/// Widgets under the pointer described per click (topmost first).
pub const HIT_CHAIN_MAX: usize = 6;

/// One widget under the pointer, from the host's hit boxes.
#[derive(Debug, Clone, PartialEq)]
pub struct TelemetryHit {
    /// Numeric id of the widget.
    pub id: u64,
    /// Short type name of the widget itself (not of an ancestor).
    pub type_name: &'static str,
    /// Its own accessibility role, when it exposes a node.
    pub role: Option<AccessibilityRole>,
    /// Its accessible name, truncated. Never the value.
    pub label: Option<String>,
    /// Takes keyboard focus (its hit box says so, or the widget does).
    pub focusable: bool,
    /// Hit-test layer (0 base, 5 splitters, 10 overlay, 20 MDI).
    pub z_layer: u32,
}

impl TelemetryHit {
    /// A control a person would expect to react: focusable or with an
    /// activatable role. Only the widget that `hit_test` returns receives the
    /// pointer event (events do not bubble), so a chain whose first item is
    /// not interactive explains most dead clicks.
    pub fn is_interactive(&self) -> bool {
        self.focusable || self.role.is_some_and(AccessibilityRole::is_activatable)
    }

    /// The widgets whose hit boxes contain `point`, topmost first (the first
    /// is the one the click was dispatched to), at most [`HIT_CHAIN_MAX`].
    /// One walk of the tree; call it for presses and releases only.
    pub fn chain(
        root: &dyn Widget,
        boxes: &[WidgetHitBox],
        box_map: &HashMap<WidgetId, LayoutRect>,
        point: LogicalPoint,
    ) -> Vec<Self> {
        let hits = InteractionManager::hits_at(boxes, point, HIT_CHAIN_MAX);
        if hits.is_empty() {
            return Vec::new();
        }
        let ids: Vec<WidgetId> = hits.iter().map(|h| h.id).collect();
        let mut found: Vec<Option<Self>> = vec![None; ids.len()];
        describe(root, &ids, &mut found, box_map);
        hits.iter()
            .zip(found)
            .map(|(hit, described)| {
                let mut entry = described.unwrap_or(Self {
                    id: hit.id.0,
                    type_name: "?",
                    role: None,
                    label: None,
                    focusable: false,
                    z_layer: 0,
                });
                entry.focusable |= hit.is_focusable;
                entry.z_layer = hit.z_layer;
                entry
            })
            .collect()
    }
}

fn describe(
    widget: &dyn Widget,
    ids: &[WidgetId],
    found: &mut [Option<TelemetryHit>],
    box_map: &HashMap<WidgetId, LayoutRect>,
) -> bool {
    if let Some(index) = ids.iter().position(|id| *id == widget.id()) {
        if let Some(slot) = found.get_mut(index).filter(|slot| slot.is_none()) {
            let rect = box_map.get(&widget.id()).copied().unwrap_or_default();
            let node = widget.accessible_node(rect);
            *slot = Some(TelemetryHit {
                id: widget.id().0,
                type_name: short_type_name(widget.widget_type_name()),
                role: node.as_ref().map(|n| n.role),
                // The node's value never leaves it: only its name.
                label: node
                    .as_ref()
                    .and_then(|n| n.label.as_deref())
                    .map(truncate_label),
                focusable: widget.is_focusable() || node.is_some_and(|n| n.is_focusable),
                z_layer: 0,
            });
        }
    }
    if found.iter().all(Option::is_some) {
        return true;
    }
    let mut done = false;
    widget.visit_semantic_children(&mut |child| {
        if describe(child, ids, found, box_map) {
            done = true;
            std::ops::ControlFlow::Break(())
        } else {
            std::ops::ControlFlow::Continue(())
        }
    });
    done
}

/// One whole click (press and release on the same target).
#[derive(Debug, Clone, PartialEq)]
pub struct ClickEvidence {
    /// Press event of the click.
    pub down: TelemetryEvent,
    /// Release event of the click.
    pub up: TelemetryEvent,
    /// Pointer position (dp) at the press and at the release.
    pub down_position: [f32; 2],
    /// Pointer position at the release.
    pub up_position: [f32; 2],
    /// Widgets under the pointer at the press.
    pub down_chain: Vec<TelemetryHit>,
    /// Widgets under the pointer at the release.
    pub up_chain: Vec<TelemetryHit>,
    /// Neither the press, nor the release, nor the click was handled.
    pub dead: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Kind of evidence.
pub enum EvidenceKind {
    /// A click that no widget handled.
    DeadClick,
    /// A burst of rapid clicks on the same target.
    RageBurst,
}
impl EvidenceKind {
    /// Stable name, used in the JSON export.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DeadClick => "dead_click",
            Self::RageBurst => "rage_burst",
        }
    }
}

/// A dead click (one click) or a rage burst (every click of the burst).
#[derive(Debug, Clone, PartialEq)]
pub struct EvidenceEntry {
    /// Kind of evidence.
    pub kind: EvidenceKind,
    /// Time of the release that completed it.
    pub at: Duration,
    /// Page index where the evidence happened, if known.
    pub page: Option<usize>,
    /// Clicks that make up the evidence.
    pub clicks: Vec<ClickEvidence>,
    /// Raw events just before the first press, oldest first.
    pub context: Vec<TelemetryEvent>,
}

impl EvidenceEntry {
    /// Types of the widgets under the first press, topmost first
    /// (`Md3Text > DockTabGroup > ...`), or `(background)` over no widget.
    pub fn chain_key(&self) -> String {
        chain_key(self.clicks.first().map_or(&[][..], |c| &c.down_chain[..]))
    }
}

/// `Md3Text > DockTabGroup` for a chain; `(background)` when empty.
pub fn chain_key(chain: &[TelemetryHit]) -> String {
    if chain.is_empty() {
        return "(background)".to_owned();
    }
    chain
        .iter()
        .map(|hit| hit.type_name)
        .collect::<Vec<_>>()
        .join(" > ")
}

/// The evidence kept by a recorder.
#[derive(Debug, Default)]
pub(crate) struct Evidence {
    pub(crate) entries: VecDeque<EvidenceEntry>,
    /// Entries ever created and entries that left the bounded list.
    pub(crate) recorded: u64,
    pub(crate) dropped: u64,
    /// Last primary clicks, for the burst that may end with the next one.
    recent: VecDeque<ClickEvidence>,
}

/// What `pointer_button` knows about a click when it ends.
pub(crate) struct ClickEnd {
    pub(crate) down: TelemetryEvent,
    pub(crate) up_seq: u64,
    pub(crate) down_position: [f32; 2],
    pub(crate) up_position: [f32; 2],
    pub(crate) down_chain: Vec<TelemetryHit>,
    pub(crate) up_chain: Vec<TelemetryHit>,
    pub(crate) dead: bool,
    pub(crate) rage: bool,
    pub(crate) disabled: bool,
    pub(crate) primary: bool,
    pub(crate) burst: usize,
}

impl Store {
    fn event_by_seq(&self, seq: u64) -> Option<&TelemetryEvent> {
        let first = self.events.front()?.seq;
        let offset = usize::try_from(seq.checked_sub(first)?).ok()?;
        self.events.get(offset).filter(|e| e.seq == seq)
    }

    /// A whole click ended: keeps it for a later burst and records an entry
    /// when it is dead or completes a rage burst.
    pub(crate) fn note_click(&mut self, end: ClickEnd) {
        let Some(up) = self.event_by_seq(end.up_seq).cloned() else {
            return;
        };
        let mut down = end.down;
        down.dead_click = end.dead;
        down.rage_click = end.rage;
        down.disabled_click = end.disabled;
        let click = ClickEvidence {
            down,
            up,
            down_position: end.down_position,
            up_position: end.up_position,
            down_chain: end.down_chain,
            up_chain: end.up_chain,
            dead: end.dead,
        };
        if end.dead {
            self.push_evidence(EvidenceKind::DeadClick, vec![click.clone()]);
        }
        if !end.primary {
            return;
        }
        self.evidence.recent.push_back(click);
        while self.evidence.recent.len() > end.burst {
            self.evidence.recent.pop_front();
        }
        if end.rage {
            let clicks: Vec<ClickEvidence> = self.evidence.recent.drain(..).collect();
            self.push_evidence(EvidenceKind::RageBurst, clicks);
        }
    }

    fn push_evidence(&mut self, kind: EvidenceKind, clicks: Vec<ClickEvidence>) {
        let Some(first) = clicks.first() else {
            return;
        };
        let first_seq = first.down.seq;
        let page = first.down.page;
        let at = clicks.last().map_or(first.up.at, |c| c.up.at);
        let mut context: Vec<TelemetryEvent> = self
            .events
            .iter()
            .rev()
            .filter(|e| e.seq < first_seq)
            .take(EVIDENCE_CONTEXT_EVENTS)
            .cloned()
            .collect();
        context.reverse();
        if self.evidence.entries.len() >= EVIDENCE_CAPACITY {
            self.evidence.entries.pop_front();
            self.evidence.dropped += 1;
        }
        self.evidence.recorded += 1;
        self.evidence.entries.push_back(EvidenceEntry {
            kind,
            at,
            page,
            clicks,
            context,
        });
    }

    /// The most common chain among `page`'s entries of `kind`, with its count.
    pub(crate) fn top_chain(&self, page: usize, kind: EvidenceKind) -> Option<(String, usize)> {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for entry in self
            .evidence
            .entries
            .iter()
            .filter(|e| e.kind == kind && e.page == Some(page))
        {
            let key = entry.chain_key();
            match counts.iter_mut().find(|(k, _)| *k == key) {
                Some((_, n)) => *n += 1,
                None => counts.push((key, 1)),
            }
        }
        // Highest count; ties keep the first seen.
        counts
            .into_iter()
            .fold(None, |best: Option<(String, usize)>, item| match best {
                Some(b) if b.1 >= item.1 => Some(b),
                _ => Some(item),
            })
    }
}

fn chain(w: &mut JsonWriter, key: &str, hits: &[TelemetryHit]) {
    w.key(key);
    w.begin_array();
    for hit in hits {
        w.begin_object();
        w.field_int("id", hit.id);
        w.field_str("type", hit.type_name);
        let role = hit.role.map(|r| r.short());
        w.field_opt_str("role", role);
        w.field_opt_str("label", hit.label.as_deref());
        w.field_bool("focusable", hit.focusable);
        w.field_bool("interactive", hit.is_interactive());
        w.field_int("z_layer", u64::from(hit.z_layer));
        w.end_object();
    }
    w.end_array();
}

fn position(w: &mut JsonWriter, key: &str, at: [f32; 2]) {
    w.key(key);
    w.begin_array();
    w.number(f64::from(at[0]));
    w.number(f64::from(at[1]));
    w.end_array();
}

/// The `evidence` section. Click records are always complete; `context_limit`
/// keeps only the newest context events of each entry (size-limited exports).
pub(crate) fn write(w: &mut JsonWriter, s: &Store, context_limit: usize) {
    w.key("evidence");
    w.begin_object();
    w.field_int("capacity", EVIDENCE_CAPACITY as u64);
    w.field_int("recorded", s.evidence.recorded);
    w.field_int("dropped", s.evidence.dropped);
    w.field_int(
        "context_events_max",
        context_limit.min(EVIDENCE_CONTEXT_EVENTS) as u64,
    );
    w.key("entries");
    w.begin_array();
    for entry in &s.evidence.entries {
        w.begin_object();
        w.field_str("kind", entry.kind.as_str());
        w.field_num("t_ms", entry.at.as_secs_f64() * 1000.0);
        w.field_opt_str(
            "page",
            entry
                .page
                .and_then(|p| s.pages.get(p))
                .map(|p| p.id.as_str()),
        );
        w.field_str("chain", &entry.chain_key());
        w.key("clicks");
        w.begin_array();
        for click in &entry.clicks {
            w.begin_object();
            w.field_bool("dead", click.dead);
            position(w, "down_dp", click.down_position);
            position(w, "up_dp", click.up_position);
            // The ring copy has the latest frame/latency when still stored.
            w.key("down");
            json::event(w, s, s.event_by_seq(click.down.seq).unwrap_or(&click.down));
            w.key("up");
            json::event(w, s, s.event_by_seq(click.up.seq).unwrap_or(&click.up));
            chain(w, "down_chain", &click.down_chain);
            chain(w, "up_chain", &click.up_chain);
            w.end_object();
        }
        w.end_array();
        let kept = entry.context.len().min(context_limit);
        w.field_int("context_trimmed", (entry.context.len() - kept) as u64);
        w.key("context");
        w.begin_array();
        for event in entry.context.iter().skip(entry.context.len() - kept) {
            json::event(w, s, event);
        }
        w.end_array();
        w.end_object();
    }
    w.end_array();
    w.end_object();
}
