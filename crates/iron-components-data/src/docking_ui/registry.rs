//! # Docking Panel Registry and Lifecycle (Task 11)
//!
//! Decouples the stable identifiers (`PanelId`) from the widgets' lifecycle,
//! managing metadata (title, icon, dirty indicator, closability and minimum sizes).

use iron_engine_core::core::widget::Widget;
use iron_engine_core::docking::PanelId;
use iron_engine_core::locale::{fill, Locale, UiStrings};
use std::collections::HashMap;
use std::rc::Rc;

/// Hook that decides whether a panel can be closed, receiving the panel id.
pub type CanCloseHook = Rc<dyn Fn(&PanelId) -> bool>;

#[derive(Clone)]
/// Descriptive metadata of a panel.
pub struct PanelMetadata {
    /// Panel identifier.
    pub id: PanelId,
    /// Title shown in the tab.
    pub title: String,
    /// Optional icon of the panel.
    pub icon: Option<String>,
    /// Whether the panel can be closed by the user.
    pub closable: bool,
    /// Whether the panel has unsaved changes.
    pub is_dirty: bool,
    /// Minimum width of the panel.
    pub min_width: f32,
    /// Minimum height of the panel.
    pub min_height: f32,
    /// Optional close-confirmation hook.
    pub can_close: Option<CanCloseHook>,
}

impl std::fmt::Debug for PanelMetadata {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PanelMetadata")
            .field("id", &self.id)
            .field("title", &self.title)
            .field("icon", &self.icon)
            .field("closable", &self.closable)
            .field("is_dirty", &self.is_dirty)
            .field("min_width", &self.min_width)
            .field("min_height", &self.min_height)
            .field("has_can_close", &self.can_close.is_some())
            .finish()
    }
}

impl PanelMetadata {
    /// Creates the metadata of a panel with an id and a title.
    pub fn new(id: impl Into<PanelId>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon: None,
            closable: true,
            is_dirty: false,
            min_width: 120.0,
            min_height: 80.0,
            can_close: None,
        }
    }

    /// Sets the panel's icon.
    pub fn with_icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Sets whether the panel can be closed.
    pub fn with_closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    /// Sets whether the panel has unsaved changes.
    pub fn with_dirty(mut self, dirty: bool) -> Self {
        self.is_dirty = dirty;
        self
    }

    /// Sets the panel's minimum size.
    pub fn with_min_size(mut self, min_w: f32, min_h: f32) -> Self {
        self.min_width = min_w;
        self.min_height = min_h;
        self
    }

    /// Sets the hook that decides whether the panel can be closed.
    pub fn with_can_close<F>(mut self, hook: F) -> Self
    where
        F: Fn(&PanelId) -> bool + 'static,
    {
        self.can_close = Some(Rc::new(hook));
        self
    }
}

/// Factory that creates the widget of a panel.
pub type PanelFactory =
    std::sync::Arc<dyn Fn(&PanelId) -> (PanelMetadata, Box<dyn Widget>) + Send + Sync>;
/// Panel factory that receives the previously serialized state.
pub type StatefulPanelFactory = std::sync::Arc<
    dyn Fn(&PanelId, Option<&str>) -> Result<(PanelMetadata, Box<dyn Widget>), String>
        + Send
        + Sync,
>;

/// Why [`PanelRegistry::create_missing_panel`] could not recreate a panel.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PanelFactoryError {
    /// The panel is already registered, or its widget is borrowed.
    AlreadyRegistered(PanelId),
    /// No factory matches the id and there is no default factory.
    FactoryMissing(PanelId),
    /// A stateful factory refused; the message is the factory's.
    Refused {
        /// The panel requested.
        panel: PanelId,
        /// What the factory answered.
        message: String,
    },
    /// The factory returned metadata for another panel.
    IdentityMismatch {
        /// The panel requested.
        requested: PanelId,
        /// The id the factory returned.
        returned: PanelId,
    },
}

impl PanelFactoryError {
    /// Message in the requested language (`panel_factory_*` keys of
    /// `UiStrings`). [`Refused`](Self::Refused) shows the factory's own
    /// message as written: it is the app's text.
    pub fn to_string_in(&self, locale: Locale) -> String {
        let strings = UiStrings::of(locale);
        match self {
            Self::AlreadyRegistered(id) => fill(
                strings.panel_factory_registered_template,
                &[id.to_string().as_str()],
            ),
            Self::FactoryMissing(id) => fill(
                strings.panel_factory_missing_template,
                &[id.to_string().as_str()],
            ),
            Self::Refused { message, .. } => message.clone(),
            Self::IdentityMismatch {
                requested,
                returned,
            } => fill(
                strings.panel_factory_identity_template,
                &[
                    requested.to_string().as_str(),
                    returned.to_string().as_str(),
                ],
            ),
        }
    }
}

impl std::fmt::Display for PanelFactoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}

impl std::error::Error for PanelFactoryError {}

/// Central registry and repository of panel instances.
pub struct PanelRegistry {
    panels: HashMap<PanelId, Box<dyn Widget>>,
    metadata: HashMap<PanelId, PanelMetadata>,
    factories: HashMap<String, PanelFactory>,
    default_factory: Option<PanelFactory>,
    panel_states: HashMap<PanelId, String>,
    stateful_factories: HashMap<String, StatefulPanelFactory>,
    close_reach: HashMap<PanelId, iron_engine_core::core::close::CloseReach>,
    failure_boundaries: bool,
}

impl std::fmt::Debug for PanelRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PanelRegistry")
            .field("metadata", &self.metadata)
            .field("registered_panels_count", &self.panels.len())
            .field("factories_count", &self.factories.len())
            .field("panel_states_count", &self.panel_states.len())
            .finish()
    }
}

impl PanelRegistry {
    /// Creates an empty panel registry.
    pub fn new() -> Self {
        Self {
            panels: HashMap::new(),
            metadata: HashMap::new(),
            factories: HashMap::new(),
            default_factory: None,
            panel_states: HashMap::new(),
            stateful_factories: HashMap::new(),
            close_reach: HashMap::new(),
            failure_boundaries: false,
        }
    }

    /// Stores or updates the serialized state of a panel.
    pub fn set_state(&mut self, id: PanelId, state: impl Into<String>) {
        self.panel_states.insert(id, state.into());
    }

    /// Returns the saved serialized state of a panel, if any.
    pub fn get_state(&self, id: &PanelId) -> Option<&str> {
        self.panel_states.get(id).map(|s| s.as_str())
    }

    /// Returns a reference to all registered panel states.
    pub fn states(&self) -> &HashMap<PanelId, String> {
        &self.panel_states
    }

    /// Returns a mutable reference to all registered panel states.
    pub fn states_mut(&mut self) -> &mut HashMap<PanelId, String> {
        &mut self.panel_states
    }

    /// Registers a factory able to dynamically rebuild a panel type when restoring the workspace.
    pub fn register_factory<F>(&mut self, prefix_or_id: impl Into<String>, factory: F)
    where
        F: Fn(&PanelId) -> (PanelMetadata, Box<dyn Widget>) + Send + Sync + 'static,
    {
        self.factories
            .insert(prefix_or_id.into(), std::sync::Arc::new(factory));
    }
    /// Factories run on the UI thread and must not block on I/O. Exact IDs win,
    /// otherwise the longest matching prefix wins deterministically.
    pub fn register_stateful_factory<F>(&mut self, prefix: impl Into<String>, factory: F)
    where
        F: Fn(&PanelId, Option<&str>) -> Result<(PanelMetadata, Box<dyn Widget>), String>
            + Send
            + Sync
            + 'static,
    {
        self.stateful_factories
            .insert(prefix.into(), std::sync::Arc::new(factory));
    }
    /// Recreates a missing panel from the registered factory.
    pub fn create_missing_panel(
        &self,
        id: &PanelId,
    ) -> Result<(PanelMetadata, Box<dyn Widget>), PanelFactoryError> {
        if self.metadata.contains_key(id) || self.panels.contains_key(id) {
            return Err(PanelFactoryError::AlreadyRegistered(id.clone()));
        }
        let stateful = self
            .stateful_factories
            .iter()
            .filter(|(key, _)| id.as_str().starts_with(key.as_str()))
            .max_by_key(|(key, _)| key.len());
        let regular = self
            .factories
            .iter()
            .filter(|(key, _)| id.as_str().starts_with(key.as_str()))
            .max_by_key(|(key, _)| key.len());
        let refused = |message| PanelFactoryError::Refused {
            panel: id.clone(),
            message,
        };
        let result = match (stateful, regular) {
            (Some((key, f)), Some((other, _))) if key.len() >= other.len() => {
                f(id, self.get_state(id)).map_err(refused)
            }
            (Some((_, f)), None) => f(id, self.get_state(id)).map_err(refused),
            (_, Some((_, f))) => Ok(f(id)),
            _ => self
                .default_factory
                .as_ref()
                .map(|f| f(id))
                .ok_or_else(|| PanelFactoryError::FactoryMissing(id.clone())),
        }?;
        if result.0.id != *id {
            return Err(PanelFactoryError::IdentityMismatch {
                requested: id.clone(),
                returned: result.0.id.clone(),
            });
        }
        let (meta, widget) = result;
        let widget = self.guarded(&meta, widget);
        Ok((meta, widget))
    }

    /// Sets a default factory in case no specific factory is found.
    pub fn set_default_factory<F>(&mut self, factory: F)
    where
        F: Fn(&PanelId) -> (PanelMetadata, Box<dyn Widget>) + Send + Sync + 'static,
    {
        self.default_factory = Some(std::sync::Arc::new(factory));
    }

    /// Registers a panel with its widget and metadata.
    pub fn register(&mut self, meta: PanelMetadata, widget: Box<dyn Widget>) {
        let id = meta.id.clone();
        let widget = self.guarded(&meta, widget);
        self.metadata.insert(id.clone(), meta);
        self.panels.insert(id, widget);
    }

    /// Updates or stores a panel's widget, preserving already existing metadata.
    pub fn set_widget(&mut self, id: PanelId, widget: Box<dyn Widget>) {
        self.panels.insert(id, widget);
    }

    /// Takes the widget out to be inserted into the visual tree.
    /// If the widget is not in memory, tries to instantiate it on demand through the registered factories.
    pub fn pop_widget(&mut self, id: &PanelId) -> Option<Box<dyn Widget>> {
        if let Some(w) = self.panels.remove(id) {
            return Some(w);
        }
        if self.metadata.contains_key(id) {
            return None;
        }

        let (meta, widget) = self.create_missing_panel(id).ok()?;
        self.metadata.insert(id.clone(), meta);
        Some(widget)
    }
    /// Sets who hears that this panel closed (default: every ancestor up to
    /// the dock). See [`iron_engine_core::core::close`].
    pub fn set_close_reach(
        &mut self,
        id: PanelId,
        reach: iron_engine_core::core::close::CloseReach,
    ) {
        self.close_reach.insert(id, reach);
    }

    /// Who hears that this panel closed.
    pub fn close_reach(&self, id: &PanelId) -> iron_engine_core::core::close::CloseReach {
        self.close_reach.get(id).copied().unwrap_or_default()
    }

    /// Checks whether a panel can be closed according to its rules and the application's veto.
    pub fn can_close(&self, id: &PanelId) -> bool {
        if let Some(meta) = self.metadata.get(id) {
            if !meta.closable {
                return false;
            }
            if let Some(hook) = &meta.can_close {
                return hook(id);
            }
        }
        true
    }

    /// Gets a reference to the panel's widget.
    pub fn get(&self, id: &PanelId) -> Option<&dyn Widget> {
        self.panels.get(id).map(|w| w.as_ref())
    }

    /// Gets a mutable reference to the panel's widget.
    pub fn get_mut(&mut self, id: &PanelId) -> Option<&mut Box<dyn Widget>> {
        self.panels.get_mut(id)
    }

    /// Gets the panel's metadata.
    pub fn get_meta(&self, id: &PanelId) -> Option<&PanelMetadata> {
        self.metadata.get(id)
    }

    /// Gets a mutable reference to the panel's metadata.
    pub fn get_meta_mut(&mut self, id: &PanelId) -> Option<&mut PanelMetadata> {
        self.metadata.get_mut(id)
    }
    /// Release a detached reservation after an explicit transfer to another owner.
    pub(crate) fn release_detached(&mut self, id: &PanelId) {
        if !self.panels.contains_key(id) {
            self.metadata.remove(id);
            self.panel_states.remove(id);
        }
    }

    /// Completely removes a panel and its metadata from the registry.
    pub fn remove(&mut self, id: &PanelId) -> Option<(PanelMetadata, Box<dyn Widget>)> {
        // A live workspace may have borrowed the widget while retaining its
        // metadata here. A failed removal must preserve that reservation/state.
        if !self.panels.contains_key(id) || !self.metadata.contains_key(id) {
            return None;
        }
        let meta = self.metadata.remove(id)?;
        let widget = self.panels.remove(id)?;
        self.panel_states.remove(id);
        Some((meta, widget))
    }

    /// Returns all registered IDs.
    pub fn registered_ids(&self) -> Vec<PanelId> {
        self.metadata.keys().cloned().collect()
    }
}

impl Default for PanelRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl PanelRegistry {
    /// Wraps every panel registered or created from now on in a
    /// [`iron_controls::failure_boundary::Md3FailureBoundary`]: a panel that fails is replaced
    /// by an error card (with Reload when a factory can rebuild it), its
    /// resources are released by the guardian, and the dock hears a close
    /// notice with [`iron_engine_core::core::close::CloseReason::Failure`]. Off by
    /// default.
    pub fn set_failure_boundaries(&mut self, enabled: bool) {
        self.failure_boundaries = enabled;
    }

    /// Builder form of [`PanelRegistry::set_failure_boundaries`].
    pub fn with_failure_boundaries(mut self, enabled: bool) -> Self {
        self.failure_boundaries = enabled;
        self
    }

    fn guarded(&self, meta: &PanelMetadata, widget: Box<dyn Widget>) -> Box<dyn Widget> {
        if !self.failure_boundaries
            || widget.is::<iron_controls::failure_boundary::Md3FailureBoundary>()
        {
            return widget;
        }
        let id = meta.id.clone();
        let factory = self
            .factories
            .iter()
            .filter(|(key, _)| id.as_str().starts_with(key.as_str()))
            .max_by_key(|(key, _)| key.len())
            .map(|(_, f)| f.clone())
            .or_else(|| self.default_factory.clone());
        let mut boundary = iron_controls::failure_boundary::Md3FailureBoundary::boxed(widget)
            .with_label(meta.title.clone());
        if let Some(factory) = factory {
            boundary = boundary.with_reload(move || factory(&id).1);
        }
        Box::new(boundary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_factory_error_variants_and_text() {
        let registry = PanelRegistry::new();
        let id = PanelId::new("orphan");
        let missing = registry.create_missing_panel(&id).err();
        assert_eq!(missing, Some(PanelFactoryError::FactoryMissing(id.clone())));
        assert_eq!(
            PanelFactoryError::FactoryMissing(id.clone()).to_string(),
            "Factory missing: orphan"
        );
        assert_eq!(
            PanelFactoryError::AlreadyRegistered(id.clone()).to_string(),
            "Panel already registered or borrowed: orphan"
        );
        assert_eq!(
            PanelFactoryError::Refused {
                panel: id.clone(),
                message: "bad state".to_owned(),
            }
            .to_string(),
            "bad state"
        );
        assert_eq!(
            PanelFactoryError::IdentityMismatch {
                requested: id,
                returned: PanelId::new("other"),
            }
            .to_string(),
            "Factory returned an identity different from orphan: other"
        );
    }
}
