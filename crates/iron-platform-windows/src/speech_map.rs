//! How `Windows.Media.SpeechRecognition` answers become
//! [`SpeechEvent`]s and [`SpeechError`]s. Pure functions over the raw numbers,
//! compiled on every target so the mapping is tested without a microphone.

use iron_platform::{SpeechError, SpeechEvent};

/// `E_ACCESSDENIED`: the microphone privacy setting denies this app.
pub const E_ACCESSDENIED: i32 = 0x8007_0005_u32 as i32;
/// `SPERR_SPEECH_PRIVACY_POLICY_NOT_ACCEPTED`: "Online speech recognition"
/// is off in Settings > Privacy > Speech (dictation needs it).
pub const SPERR_PRIVACY_POLICY_NOT_ACCEPTED: i32 = 0x8004_5509_u32 as i32;
/// `REGDB_E_CLASSNOTREG`: the WinRT speech classes are absent (N editions,
/// Server Core).
pub const REGDB_E_CLASSNOTREG: i32 = 0x8004_0154_u32 as i32;
/// `WININET_E_NAME_NOT_RESOLVED`.
pub const WININET_E_NAME_NOT_RESOLVED: i32 = 0x8007_2EE7_u32 as i32;
/// `WININET_E_CANNOT_CONNECT`.
pub const WININET_E_CANNOT_CONNECT: i32 = 0x8007_2EFD_u32 as i32;
/// `WININET_E_TIMEOUT`.
pub const WININET_E_TIMEOUT: i32 = 0x8007_2EE2_u32 as i32;

/// `SpeechRecognitionResultStatus` values.
pub mod status {
    /// `Success`.
    pub const SUCCESS: i32 = 0;
    /// `TopicLanguageNotSupported`.
    pub const TOPIC_LANGUAGE_NOT_SUPPORTED: i32 = 1;
    /// `GrammarLanguageMismatch`.
    pub const GRAMMAR_LANGUAGE_MISMATCH: i32 = 2;
    /// `GrammarCompilationFailure`.
    pub const GRAMMAR_COMPILATION_FAILURE: i32 = 3;
    /// `AudioQualityFailure`.
    pub const AUDIO_QUALITY_FAILURE: i32 = 4;
    /// `UserCanceled`.
    pub const USER_CANCELED: i32 = 5;
    /// `Unknown`.
    pub const UNKNOWN: i32 = 6;
    /// `TimeoutExceeded`.
    pub const TIMEOUT_EXCEEDED: i32 = 7;
    /// `PauseLimitExceeded`.
    pub const PAUSE_LIMIT_EXCEEDED: i32 = 8;
    /// `NetworkFailure`.
    pub const NETWORK_FAILURE: i32 = 9;
    /// `MicrophoneUnavailable`.
    pub const MICROPHONE_UNAVAILABLE: i32 = 10;
}

/// `SpeechRecognitionConfidence::Rejected`.
pub const CONFIDENCE_REJECTED: i32 = 3;

/// Error of a failed WinRT call (`HRESULT` and its message).
pub fn error_from_hresult(code: i32, message: &str) -> SpeechError {
    match code {
        E_ACCESSDENIED | SPERR_PRIVACY_POLICY_NOT_ACCEPTED => SpeechError::PermissionDenied,
        REGDB_E_CLASSNOTREG => SpeechError::Unsupported,
        WININET_E_NAME_NOT_RESOLVED | WININET_E_CANNOT_CONNECT | WININET_E_TIMEOUT => {
            SpeechError::Network
        }
        _ => {
            let message = message.trim();
            SpeechError::Other(if message.is_empty() {
                format!("HRESULT 0x{:08X}", code as u32)
            } else {
                format!("HRESULT 0x{:08X}: {message}", code as u32)
            })
        }
    }
}

/// Error for a constraint compilation or session completion status; `None`
/// when the status is a normal end (success, user stop, silence timeout).
pub fn error_from_status(code: i32) -> Option<SpeechError> {
    match code {
        status::SUCCESS
        | status::USER_CANCELED
        | status::TIMEOUT_EXCEEDED
        | status::PAUSE_LIMIT_EXCEEDED => None,
        status::NETWORK_FAILURE => Some(SpeechError::Network),
        status::TOPIC_LANGUAGE_NOT_SUPPORTED => Some(SpeechError::Unsupported),
        status::AUDIO_QUALITY_FAILURE => Some(SpeechError::NoMatch),
        status::MICROPHONE_UNAVAILABLE => {
            Some(SpeechError::Other("microphone unavailable".to_owned()))
        }
        status::GRAMMAR_LANGUAGE_MISMATCH => {
            Some(SpeechError::Other("grammar language mismatch".to_owned()))
        }
        status::GRAMMAR_COMPILATION_FAILURE => {
            Some(SpeechError::Other("grammar compilation failure".to_owned()))
        }
        status::UNKNOWN => Some(SpeechError::Other("unknown recognition failure".to_owned())),
        other => Some(SpeechError::Other(format!("recognition status {other}"))),
    }
}

/// Event of a `ResultGenerated` (one finished phrase): `Final` for a
/// successful, non-empty, non-rejected result; nothing otherwise.
pub fn result_event(status: i32, confidence: i32, text: &str) -> Option<SpeechEvent> {
    let text = text.trim();
    (status == status::SUCCESS && confidence != CONFIDENCE_REJECTED && !text.is_empty())
        .then(|| SpeechEvent::Final(text.to_owned()))
}

/// Event of a `HypothesisGenerated` (the phrase so far).
pub fn hypothesis_event(text: &str) -> Option<SpeechEvent> {
    let text = text.trim();
    (!text.is_empty()).then(|| SpeechEvent::Partial(text.to_owned()))
}

/// The events that close a session that completed with `status`: an `Error`
/// when it failed, then `Ended`.
pub fn completion_events(status: i32) -> Vec<SpeechEvent> {
    let mut events: Vec<SpeechEvent> = error_from_status(status)
        .map(SpeechEvent::Error)
        .into_iter()
        .collect();
    events.push(SpeechEvent::Ended);
    events
}

/// Sample layout of the shared-mode capture buffer (the endpoint's
/// mix format), read by the microphone meter of a dictation session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureSamples {
    /// 32-bit IEEE float (the usual mix format).
    Float32,
    /// 16-bit signed PCM.
    Pcm16,
    /// 24-bit signed PCM, packed in 3 bytes.
    Pcm24,
    /// 32-bit signed PCM.
    Pcm32,
}

/// `WAVE_FORMAT_PCM`.
pub const WAVE_FORMAT_PCM: u16 = 1;
/// `WAVE_FORMAT_IEEE_FLOAT`.
pub const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
/// `WAVE_FORMAT_EXTENSIBLE`: the real tag is the first field of `SubFormat`.
pub const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

/// Layout of a mix format: `tag` is `wFormatTag`, or for
/// `WAVE_FORMAT_EXTENSIBLE` the first field of `SubFormat` (`data1`), and
/// `bits` is `wBitsPerSample`. `None` for layouts the meter does not read.
pub fn capture_samples(tag: u16, bits: u16) -> Option<CaptureSamples> {
    match (tag, bits) {
        (WAVE_FORMAT_IEEE_FLOAT, 32) => Some(CaptureSamples::Float32),
        (WAVE_FORMAT_PCM, 16) => Some(CaptureSamples::Pcm16),
        (WAVE_FORMAT_PCM, 24) => Some(CaptureSamples::Pcm24),
        (WAVE_FORMAT_PCM, 32) => Some(CaptureSamples::Pcm32),
        _ => None,
    }
}

/// Appends the samples of `bytes` (interleaved, little-endian) to `out` as
/// `-1.0..=1.0`. A trailing partial sample is ignored.
pub fn push_samples(bytes: &[u8], layout: CaptureSamples, out: &mut Vec<f32>) {
    match layout {
        CaptureSamples::Float32 => out.extend(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b)),
        ),
        CaptureSamples::Pcm16 => out.extend(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| f32::from(i16::from_le_bytes(*b)) / 32_768.0),
        ),
        CaptureSamples::Pcm24 => out.extend(bytes.as_chunks::<3>().0.iter().map(|&[a, b, c]| {
            // Sign-extend through the top byte of an i32.
            let v = i32::from_le_bytes([0, a, b, c]) >> 8;
            v as f32 / 8_388_608.0
        })),
        CaptureSamples::Pcm32 => out.extend(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| i32::from_le_bytes(*b) as f32 / 2_147_483_648.0),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_and_access_denied_map_to_permission_denied() {
        assert_eq!(
            error_from_hresult(E_ACCESSDENIED, "Access is denied."),
            SpeechError::PermissionDenied
        );
        assert_eq!(
            error_from_hresult(SPERR_PRIVACY_POLICY_NOT_ACCEPTED, ""),
            SpeechError::PermissionDenied
        );
        assert_eq!(
            error_from_hresult(REGDB_E_CLASSNOTREG, ""),
            SpeechError::Unsupported
        );
        assert_eq!(
            error_from_hresult(WININET_E_TIMEOUT, ""),
            SpeechError::Network
        );
        assert_eq!(
            error_from_hresult(0x8000_4005_u32 as i32, " Unspecified error "),
            SpeechError::Other("HRESULT 0x80004005: Unspecified error".into())
        );
        assert_eq!(
            error_from_hresult(0x8000_4005_u32 as i32, ""),
            SpeechError::Other("HRESULT 0x80004005".into())
        );
    }

    #[test]
    fn statuses_map_to_normal_ends_or_errors() {
        for normal in [
            status::SUCCESS,
            status::USER_CANCELED,
            status::TIMEOUT_EXCEEDED,
            status::PAUSE_LIMIT_EXCEEDED,
        ] {
            assert_eq!(error_from_status(normal), None, "{normal}");
            assert_eq!(completion_events(normal), [SpeechEvent::Ended]);
        }
        assert_eq!(
            error_from_status(status::NETWORK_FAILURE),
            Some(SpeechError::Network)
        );
        assert_eq!(
            error_from_status(status::TOPIC_LANGUAGE_NOT_SUPPORTED),
            Some(SpeechError::Unsupported)
        );
        assert_eq!(
            error_from_status(status::AUDIO_QUALITY_FAILURE),
            Some(SpeechError::NoMatch)
        );
        assert!(matches!(
            error_from_status(status::MICROPHONE_UNAVAILABLE),
            Some(SpeechError::Other(_))
        ));
        assert!(matches!(error_from_status(42), Some(SpeechError::Other(_))));
        assert_eq!(
            completion_events(status::NETWORK_FAILURE),
            [SpeechEvent::Error(SpeechError::Network), SpeechEvent::Ended]
        );
    }

    #[test]
    fn results_and_hypotheses_become_final_and_partial() {
        assert_eq!(
            result_event(status::SUCCESS, 0, " hello world "),
            Some(SpeechEvent::Final("hello world".into()))
        );
        assert_eq!(
            result_event(status::SUCCESS, CONFIDENCE_REJECTED, "x"),
            None
        );
        assert_eq!(result_event(status::SUCCESS, 1, "   "), None);
        assert_eq!(result_event(status::UNKNOWN, 0, "x"), None);
        assert_eq!(
            hypothesis_event("hel"),
            Some(SpeechEvent::Partial("hel".into()))
        );
        assert_eq!(hypothesis_event(""), None);
    }

    #[test]
    fn capture_layouts_and_samples() {
        assert_eq!(
            capture_samples(WAVE_FORMAT_IEEE_FLOAT, 32),
            Some(CaptureSamples::Float32)
        );
        assert_eq!(
            capture_samples(WAVE_FORMAT_PCM, 16),
            Some(CaptureSamples::Pcm16)
        );
        assert_eq!(capture_samples(WAVE_FORMAT_PCM, 8), None);
        assert_eq!(capture_samples(WAVE_FORMAT_EXTENSIBLE, 32), None);
        let mut out = Vec::new();
        push_samples(&0.5f32.to_le_bytes(), CaptureSamples::Float32, &mut out);
        push_samples(&i16::MIN.to_le_bytes(), CaptureSamples::Pcm16, &mut out);
        push_samples(&[0x00, 0x00, 0x40], CaptureSamples::Pcm24, &mut out);
        push_samples(&[0xFF, 0xFF, 0xFF], CaptureSamples::Pcm24, &mut out);
        push_samples(&i32::MAX.to_le_bytes(), CaptureSamples::Pcm32, &mut out);
        push_samples(&[1, 2, 3], CaptureSamples::Float32, &mut out);
        assert_eq!(out.len(), 5, "a partial sample is ignored");
        assert_eq!(out[0], 0.5);
        assert_eq!(out[1], -1.0);
        assert!((out[2] - 0.5).abs() < 1e-6);
        assert!(out[3] < 0.0 && out[3] > -1e-6);
        assert!((out[4] - 1.0).abs() < 1e-6);
    }
}
