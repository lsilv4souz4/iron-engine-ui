//! Layout restore errors (`RestoreLayoutError`) and panel move errors
//! (`DockMoveError`).

use super::*;

/// A layout can only be restored when its panel instances are still owned here.
#[derive(Debug)]
#[non_exhaustive]
pub enum RestoreLayoutError {
    /// The workspace model violated an invariant.
    InvalidModel(iron_engine_core::docking::InvariantError),
    /// The panel is not available in the registry.
    UnavailablePanel(iron_engine_core::docking::PanelId),
    /// The operation would remove an active panel.
    RemovesLivePanel(iron_engine_core::docking::PanelId),
    /// An interaction is in progress.
    InteractionInProgress,
    /// A panel factory failed.
    Factory(crate::docking_ui::PanelFactoryError),
}
impl RestoreLayoutError {
    /// Message in the requested language (`restore_*` keys of `UiStrings`).
    pub fn to_string_in(&self, locale: Locale) -> String {
        let strings = UiStrings::of(locale);
        match self {
            Self::Factory(e) => fill(
                strings.restore_factory_template,
                &[e.to_string_in(locale).as_str()],
            ),
            Self::RemovesLivePanel(id) => fill(
                strings.restore_removes_live_template,
                &[id.to_string().as_str()],
            ),
            Self::InteractionInProgress => strings.restore_interaction.to_string(),
            Self::InvalidModel(e) => fill(
                strings.restore_invalid_template,
                &[format!("{e:?}").as_str()],
            ),
            Self::UnavailablePanel(id) => fill(
                strings.restore_unavailable_template,
                &[id.to_string().as_str()],
            ),
        }
    }
}

impl std::fmt::Display for RestoreLayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}
impl std::error::Error for RestoreLayoutError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidModel(e) => Some(e),
            Self::Factory(e) => Some(e),
            _ => None,
        }
    }
}

/// Why a panel could not move to another workspace
/// ([`DockWorkspaceView::transfer_panel_to`],
/// [`apply_dock_move`](crate::docking_ui::host::apply_dock_move)). Both models are
/// validated before anything moves: on any of these, nothing moved.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DockMoveError {
    /// No workspace with this id in the tree given.
    WorkspaceMissing(WidgetId),
    /// The target workspace is inside the panels of the source.
    TargetInsideSource,
    /// The target workspace already has the panel (or is the source).
    AlreadyInTarget(iron_engine_core::docking::PanelId),
    /// The source registry has no metadata for the panel.
    MetadataMissing(iron_engine_core::docking::PanelId),
    /// The source holds no live widget for the panel.
    NotInSource(iron_engine_core::docking::PanelId),
    /// The source model refused to close the panel
    /// (`DockCommand::ClosePanel`).
    Source(iron_engine_core::docking::InvariantError),
    /// The target model refused to dock the panel
    /// (`DockCommand::DockPanel`).
    Destination(iron_engine_core::docking::InvariantError),
}

impl DockMoveError {
    /// Message in the requested language (`dock_move_*` keys of
    /// `UiStrings`).
    pub fn to_string_in(&self, locale: Locale) -> String {
        let strings = UiStrings::of(locale);
        let panel = |template: &str, panel: &iron_engine_core::docking::PanelId| {
            fill(template, &[panel.to_string().as_str()])
        };
        match self {
            Self::WorkspaceMissing(id) => fill(
                strings.dock_move_workspace_missing_template,
                &[format!("{id:?}").as_str()],
            ),
            Self::TargetInsideSource => strings.dock_move_target_inside_source.to_string(),
            Self::AlreadyInTarget(id) => panel(strings.dock_move_already_in_target_template, id),
            Self::MetadataMissing(id) => panel(strings.dock_move_metadata_missing_template, id),
            Self::NotInSource(id) => panel(strings.dock_move_not_in_source_template, id),
            Self::Source(e) => fill(strings.dock_move_source_template, &[e.to_string().as_str()]),
            Self::Destination(e) => fill(
                strings.dock_move_destination_template,
                &[e.to_string().as_str()],
            ),
        }
    }
}

impl std::fmt::Display for DockMoveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}

impl std::error::Error for DockMoveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Source(e) | Self::Destination(e) => Some(e),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::docking::{InvariantError, PanelId};
    use std::error::Error as _;

    #[test]
    fn dock_move_error_variants_and_text() {
        let panel = PanelId::new("p");
        let closed = DockMoveError::Source(InvariantError::PanelNotFound(panel.clone()));
        assert!(matches!(closed, DockMoveError::Source(_)));
        assert_eq!(
            closed.to_string(),
            format!("Origin: {}", InvariantError::PanelNotFound(panel.clone()))
        );
        assert!(closed.source().is_some());
        let docked = DockMoveError::Destination(InvariantError::TargetGroupRequired);
        assert!(docked.to_string().starts_with("Destination: "));
        assert!(docked.source().is_some());
        assert_eq!(
            DockMoveError::TargetInsideSource.to_string(),
            "Target is inside the source"
        );
        assert_eq!(
            DockMoveError::AlreadyInTarget(panel.clone()).to_string(),
            "Target already has the panel: p"
        );
        assert_eq!(
            DockMoveError::MetadataMissing(panel.clone()).to_string(),
            "Panel metadata missing: p"
        );
        assert_eq!(
            DockMoveError::NotInSource(panel).to_string(),
            "Content does not belong to the origin: p"
        );
        assert!(DockMoveError::TargetInsideSource.source().is_none());
    }

    const LOCALES: [Locale; 6] = [
        Locale::PtBr,
        Locale::EnUs,
        Locale::EsEs,
        Locale::DeDe,
        Locale::FrFr,
        Locale::JaJp,
    ];

    /// Every docking error reads in the language asked for: no fixed
    /// English text, and `Display` is the default locale's text.
    #[test]
    fn docking_errors_are_translated_in_every_locale() {
        use crate::docking_ui::{DockHistoryError, DockPersistenceError, PanelFactoryError};
        let panel = PanelId::new("editor");
        let pt = UiStrings::of(Locale::PtBr);
        type TextIn = Box<dyn Fn(Locale) -> String>;
        let cases: Vec<(TextIn, String)> = vec![
            (
                Box::new(|l| DockMoveError::TargetInsideSource.to_string_in(l)),
                DockMoveError::TargetInsideSource.to_string(),
            ),
            (
                Box::new(|l| DockMoveError::NotInSource(PanelId::new("editor")).to_string_in(l)),
                DockMoveError::NotInSource(panel.clone()).to_string(),
            ),
            (
                Box::new(|l| DockHistoryError::ControllerInUse.to_string_in(l)),
                DockHistoryError::ControllerInUse.to_string(),
            ),
            (
                Box::new(|l| DockPersistenceError::WorkerShuttingDown.to_string_in(l)),
                DockPersistenceError::WorkerShuttingDown.to_string(),
            ),
            (
                Box::new(|l| {
                    PanelFactoryError::FactoryMissing(PanelId::new("editor")).to_string_in(l)
                }),
                PanelFactoryError::FactoryMissing(panel.clone()).to_string(),
            ),
        ];
        for (text_in, display) in &cases {
            assert_eq!(*display, text_in(Locale::default()));
            let texts: Vec<String> = LOCALES.iter().map(|l| text_in(*l)).collect();
            for (i, a) in texts.iter().enumerate() {
                for b in &texts[i + 1..] {
                    assert_ne!(a, b, "two locales share a text: {texts:?}");
                }
            }
        }
        assert_eq!(
            DockMoveError::NotInSource(panel.clone()).to_string_in(Locale::PtBr),
            fill(pt.dock_move_not_in_source_template, &["editor"])
        );
        let refused = PanelFactoryError::Refused {
            panel,
            message: "app text".into(),
        };
        assert!(LOCALES
            .iter()
            .all(|l| refused.to_string_in(*l) == "app text"));
    }

    /// The nested factory error is translated with the outer one: a pt-BR
    /// restore failure has no English half.
    #[test]
    fn restore_factory_error_is_whole_in_the_locale() {
        use crate::docking_ui::PanelFactoryError;
        let missing = PanelFactoryError::FactoryMissing(PanelId::new("editor"));
        let restore = RestoreLayoutError::Factory(missing.clone());
        for locale in LOCALES {
            let strings = UiStrings::of(locale);
            let inner = fill(strings.panel_factory_missing_template, &["editor"]);
            assert_eq!(
                restore.to_string_in(locale),
                fill(strings.restore_factory_template, &[inner.as_str()])
            );
        }
        let pt = restore.to_string_in(Locale::PtBr);
        assert!(!pt.contains(&missing.to_string_in(Locale::EnUs)), "{pt}");
        assert!(restore.source().is_some());
    }
}
