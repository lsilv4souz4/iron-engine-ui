//! Public errors with `to_string_in(Locale)`.
//!
//! Each variant of each type must (a) have different text in en-US and pt-BR,
//! (b) keep `Display` equal to the text in the default locale (en-US,
//! `format!("{e}")` byte for byte) and (c) match the pt-BR literals in the
//! cases below.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

#[cfg(feature = "docking")]
use iron_components::docking::persistence::{PersistenceAction, PersistenceStatus};
#[cfg(feature = "docking")]
use iron_components::docking::RestoreLayoutError;
use iron_components::services::ServiceError;
use iron_components::widgets::command_palette::CommandError;
#[cfg(feature = "components-data")]
use iron_components::widgets::data_grid_model::{ColumnState, ColumnStateCodecError};
use iron_engine_core::core::keyboard::KeyChord;
#[cfg(feature = "docking")]
use iron_engine_core::docking::{InvariantError, PanelId};
use iron_engine_core::locale::Locale;

fn chord() -> Result<KeyChord, String> {
    KeyChord::parse("Ctrl+S").map_err(|e| format!("{e:?}"))
}

/// Checks the three properties for an error value.
fn check<E: std::fmt::Display + Localized>(error: &E) -> Result<(), String> {
    let pt = error.to_string_in_pt();
    let en = error.to_string_in_en();
    if en == pt {
        return Err(format!("en-US equals pt-BR: {pt}"));
    }
    assert_eq!(format!("{error}"), en);
    Ok(())
}

/// Adapter for types with an inherent `to_string_in` (no common trait).
trait Localized {
    fn to_string_in_pt(&self) -> String;
    fn to_string_in_en(&self) -> String;
}

macro_rules! localized {
    ($($ty:ty),*) => {$(
        impl Localized for $ty {
            fn to_string_in_pt(&self) -> String { self.to_string_in(Locale::PtBr) }
            fn to_string_in_en(&self) -> String { self.to_string_in(Locale::EnUs) }
        }
    )*};
}
localized!(ServiceError, CommandError);
#[cfg(feature = "components-data")]
localized!(ColumnStateCodecError);
#[cfg(feature = "docking")]
localized!(PersistenceStatus, RestoreLayoutError);

#[test]
fn service_error_variants() -> Result<(), String> {
    let io = std::io::Error::other("disk");
    let cases = [
        ServiceError::Clipboard("x".into()),
        ServiceError::FileDialog("x".into()),
        ServiceError::OpenUrl("x".into()),
        ServiceError::Unsupported("x".into()),
        ServiceError::Io(io),
    ];
    for case in &cases {
        check(case)?;
    }
    assert_eq!(
        ServiceError::Clipboard("x".into()).to_string_in(Locale::PtBr),
        "Falha ao acessar área de transferência: x"
    );
    assert_eq!(
        ServiceError::FileDialog("x".into()).to_string_in(Locale::PtBr),
        "Falha ao abrir diálogo de arquivo: x"
    );
    assert_eq!(
        ServiceError::OpenUrl("x".into()).to_string_in(Locale::PtBr),
        "Falha ao abrir URL ou arquivo externo: x"
    );
    assert_eq!(
        ServiceError::Unsupported("x".into()).to_string_in(Locale::PtBr),
        "Serviço não suportado na plataforma atual: x"
    );
    assert_eq!(
        ServiceError::Io(std::io::Error::other("disk")).to_string_in(Locale::PtBr),
        "Erro de I/O na plataforma: disk"
    );
    Ok(())
}

#[test]
#[cfg(feature = "components-data")]
fn codec_error_variants_and_decode() -> Result<(), String> {
    // Known messages (the twelve pt-BR keys of the codec).
    let messages = [
        "cabeçalho ou versão desconhecidos",
        "campo faltando",
        "escape inválido",
        "número inválido",
        "data inválida",
        "largura inválida",
        "fixação inválida",
        "oculta inválida",
        "direção inválida",
        "comparação inválida",
        "filtro desconhecido",
        "linha desconhecida",
    ];
    for message in messages {
        let error = ColumnStateCodecError {
            line: 2,
            message: message.to_string(),
        };
        check(&error)?;
        assert_eq!(
            error.to_string_in(Locale::PtBr),
            format!("linha 2: {message}")
        );
    }
    // An unknown message passes through unchanged.
    let custom = ColumnStateCodecError {
        line: 7,
        message: "user message".into(),
    };
    assert_eq!(custom.to_string_in(Locale::EnUs), "line 7: user message");
    assert_eq!(custom.to_string_in(Locale::PtBr), "linha 7: user message");

    // Real decode errors.
    let missing = match ColumnState::decode("iron-grid-columns 1\ncol") {
        Err(e) => e,
        Ok(_) => return Err("expected a missing-field error".into()),
    };
    assert_eq!(missing.line, 2);
    assert_eq!(
        missing.to_string_in(Locale::PtBr),
        "linha 2: campo faltando"
    );
    assert_eq!(missing.to_string_in(Locale::EnUs), "line 2: missing field");
    check(&missing)?;

    let header = match ColumnState::decode("other header") {
        Err(e) => e,
        Ok(_) => return Err("expected a header error".into()),
    };
    assert_eq!(
        header.to_string_in(Locale::PtBr),
        "linha 1: cabeçalho ou versão desconhecidos"
    );
    check(&header)?;
    Ok(())
}

#[test]
fn command_error_variants() -> Result<(), String> {
    let chord = chord()?;
    let duplicate = CommandError::DuplicateId("save".into());
    let conflict = CommandError::ShortcutConflict {
        chord,
        existing: "Save".into(),
    };
    check(&duplicate)?;
    check(&conflict)?;
    assert_eq!(
        duplicate.to_string_in(Locale::PtBr),
        "comando repetido: save"
    );
    assert_eq!(
        conflict.to_string_in(Locale::PtBr),
        format!("{chord} já executa Save")
    );
    Ok(())
}

#[test]
#[cfg(feature = "docking")]
fn persistence_status_variants() -> Result<(), String> {
    let cases = [
        PersistenceStatus::Idle,
        PersistenceStatus::Queued(PersistenceAction::Save),
        PersistenceStatus::Working(PersistenceAction::Save),
        PersistenceStatus::Working(PersistenceAction::Load),
        PersistenceStatus::Saved,
        PersistenceStatus::Restored,
        PersistenceStatus::Cancelled,
        PersistenceStatus::Error("disk full".into()),
    ];
    for case in &cases {
        check(case)?;
    }
    assert_eq!(
        PersistenceStatus::Idle.to_string_in(Locale::PtBr),
        "Persistência de layout pronta"
    );
    assert_eq!(
        PersistenceStatus::Working(PersistenceAction::Save).to_string_in(Locale::PtBr),
        "Salvando layout…"
    );
    assert_eq!(
        PersistenceStatus::Working(PersistenceAction::Load).to_string_in(Locale::PtBr),
        "Lendo layout…"
    );
    assert_eq!(
        PersistenceStatus::Restored.to_string_in(Locale::PtBr),
        "Layout restaurado; painéis vivos preservados"
    );
    assert_eq!(
        PersistenceStatus::Error("disk full".into()).to_string_in(Locale::PtBr),
        "Operação não concluída: disk full"
    );
    Ok(())
}

#[test]
#[cfg(feature = "docking")]
fn restore_layout_error_variants() -> Result<(), String> {
    let cases = [
        RestoreLayoutError::Factory("x".into()),
        RestoreLayoutError::RemovesLivePanel(PanelId::new("panel-a")),
        RestoreLayoutError::InteractionInProgress,
        RestoreLayoutError::InvalidModel(InvariantError::EmptyWorkspace),
        RestoreLayoutError::UnavailablePanel(PanelId::new("panel-b")),
    ];
    for case in &cases {
        check(case)?;
    }
    assert_eq!(
        RestoreLayoutError::Factory("x".into()).to_string_in(Locale::PtBr),
        "Restauração por factory: x"
    );
    assert_eq!(
        RestoreLayoutError::RemovesLivePanel(PanelId::new("panel-a")).to_string_in(Locale::PtBr),
        "Restauração removeria painel vivo: panel-a. Feche-o explicitamente antes de restaurar."
    );
    assert_eq!(
        RestoreLayoutError::InteractionInProgress.to_string_in(Locale::PtBr),
        "Finalize o arraste/undocking antes de restaurar o layout."
    );
    assert_eq!(
        RestoreLayoutError::InvalidModel(InvariantError::EmptyWorkspace).to_string_in(Locale::PtBr),
        "Layout inválido: EmptyWorkspace"
    );
    assert_eq!(
        RestoreLayoutError::UnavailablePanel(PanelId::new("panel-b")).to_string_in(Locale::PtBr),
        "Painel indisponível: panel-b. Reencaixe a janela nativa antes de restaurar."
    );
    Ok(())
}

#[test]
#[cfg(feature = "components-data")]
fn row_provider_errors_are_localized() {
    use iron_components::widgets::localize_provider_error;

    // Known provider messages, in the default locale (en-US), as returned.
    let read_only = "Read-only";
    let row_missing = "Row does not exist";
    let unknown = "Unknown column: Name";
    assert_eq!(localize_provider_error(read_only, Locale::EnUs), read_only);
    assert_eq!(
        localize_provider_error(read_only, Locale::PtBr),
        "Somente leitura"
    );
    assert_eq!(
        localize_provider_error(row_missing, Locale::PtBr),
        "Linha inexistente"
    );
    assert_eq!(localize_provider_error(unknown, Locale::EnUs), unknown);
    assert_eq!(
        localize_provider_error(unknown, Locale::PtBr),
        "Coluna desconhecida: Name"
    );
    // A user message passes through unchanged.
    assert_eq!(
        localize_provider_error("own error", Locale::PtBr),
        "own error"
    );
}
