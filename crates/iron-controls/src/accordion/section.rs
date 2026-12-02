//! Expansion engine of a section (`ExpansionSection`) and debugging.

use super::*;

/// The expansion engine: a header and a body whose height animates by
/// spring between 0 and the measured content height. Collapsed, the body is
/// neither laid out nor part of the semantic tree.
// Shared with iron-components.
#[doc(hidden)]
pub struct ExpansionSection {
    pub(super) id: WidgetId,
    pub(super) look: ExpansionLook,
    pub(super) header_id: WidgetId,
    pub(super) body_id: WidgetId,
    pub(super) title: String,
    pub(super) two_line: bool,
    pub(super) toggleable: bool,
    pub(super) disabled: bool,
    /// Owned by an accordion: toggles and arrow keys go to it.
    pub(super) grouped: bool,
    pub(super) divider: bool,
    pub(super) expanded: bool,
    pub(super) height: ExpressiveSpring,
    pub(super) chevron: ExpressiveSpring,
    pub(super) content_height: f32,
    pub(super) measured: bool,
    /// The last layout used the natural height (no animated clamp).
    pub(super) natural: bool,
    pub(super) pending: Option<HeaderAction>,
    pub(super) on_toggle: Option<Rc<dyn Fn(bool)>>,
    pub(super) expanded_bind: Option<Bind<bool>>,
    /// `[header, body]`; the body is hidden while collapsed.
    pub(super) children: Vec<Box<dyn Widget>>,
    pub(super) child_nodes: Vec<NodeId>,
    pub(super) retained: RetainedContainer,
}

impl std::fmt::Debug for ExpansionSection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExpansionSection")
            .field("id", &self.id)
            .field("look", &self.look)
            .field("title", &self.title)
            .field("expanded", &self.expanded)
            .field("disabled", &self.disabled)
            .field("content_height", &self.content_height)
            .finish_non_exhaustive()
    }
}
