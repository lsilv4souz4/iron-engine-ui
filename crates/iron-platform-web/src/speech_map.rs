//! How the browser's `SpeechRecognition` answers become
//! [`SpeechEvent`]s. Pure functions over plain data, compiled on every target
//! so the mapping is tested on the desktop.

use std::time::Duration;

use iron_platform::speech::SilenceWatch;
use iron_platform::{SpeechError, SpeechEvent};

/// Error of a `SpeechRecognitionErrorEvent.error` code; `None` for
/// `"aborted"`, which is our own `abort()` (cancel).
pub fn error_from_code(code: &str, message: &str) -> Option<SpeechError> {
    Some(match code {
        "aborted" => return None,
        "not-allowed" | "service-not-allowed" => SpeechError::PermissionDenied,
        "network" => SpeechError::Network,
        "no-speech" => SpeechError::NoMatch,
        "language-not-supported" => SpeechError::Unsupported,
        other => {
            let message = message.trim();
            SpeechError::Other(if message.is_empty() {
                other.to_owned()
            } else {
                format!("{other}: {message}")
            })
        }
    })
}

/// Events of one `result` event. `results` are the entries of
/// `event.results` from `event.resultIndex` on, as `(isFinal, transcript)`:
/// each final entry becomes a `Final`; the non-final ones, joined, become a
/// single `Partial` (the phrase still being spoken).
pub fn result_events(results: &[(bool, String)]) -> Vec<SpeechEvent> {
    let mut events = Vec::new();
    let mut interim = String::new();
    for (is_final, transcript) in results {
        let text = transcript.trim();
        if text.is_empty() {
            continue;
        }
        if *is_final {
            events.push(SpeechEvent::Final(text.to_owned()));
        } else {
            if !interim.is_empty() {
                interim.push(' ');
            }
            interim.push_str(text);
        }
    }
    if !interim.is_empty() {
        events.push(SpeechEvent::Partial(interim));
    }
    events
}

/// `no-speech` is silence, not a failure: the shared silence rule
/// ([`after_end`]) decides whether the session goes on.
pub fn is_silence(code: &str) -> bool {
    code == "no-speech"
}

/// What follows the browser's `end` event.
#[derive(Debug, Clone, PartialEq)]
pub enum EndAction {
    /// Start the same `SpeechRecognition` again: the session goes on.
    Restart,
    /// The session is over: send these events (`Ended` last).
    Finish(Vec<SpeechEvent>),
}

/// The browser ends a recognition by itself after a pause or a
/// network hiccup even with `continuous = true`. The session restarts it
/// until the user stopped, an error was reported, or the shared silence rule
/// expired (`watch` at `at`, time since the session started), so the
/// browser follows the same rule as Windows and Android.
pub fn after_end(stopping: bool, failed: bool, watch: &SilenceWatch, at: Duration) -> EndAction {
    if stopping || failed {
        return EndAction::Finish(vec![SpeechEvent::Ended]);
    }
    if watch.expired(at) {
        let mut events: Vec<SpeechEvent> = watch.finish_event().into_iter().collect();
        events.push(SpeechEvent::Ended);
        return EndAction::Finish(events);
    }
    EndAction::Restart
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_restarts_until_stop_error_or_silence() {
        let watch = SilenceWatch::new(Duration::from_secs(8));
        let at = Duration::from_secs;
        assert_eq!(after_end(false, false, &watch, at(3)), EndAction::Restart);
        assert_eq!(
            after_end(true, false, &watch, at(3)),
            EndAction::Finish(vec![SpeechEvent::Ended])
        );
        assert_eq!(
            after_end(false, true, &watch, at(3)),
            EndAction::Finish(vec![SpeechEvent::Ended])
        );
        assert_eq!(
            after_end(false, false, &watch, at(8)),
            EndAction::Finish(vec![
                SpeechEvent::Error(SpeechError::NoMatch),
                SpeechEvent::Ended
            ])
        );
        let mut heard = watch;
        heard.heard(at(5));
        assert_eq!(after_end(false, false, &heard, at(12)), EndAction::Restart);
        assert_eq!(
            after_end(false, false, &heard, at(13)),
            EndAction::Finish(vec![SpeechEvent::Ended]),
            "text was heard: no error"
        );
        assert!(is_silence("no-speech"));
        assert!(!is_silence("network"));
    }

    #[test]
    fn browser_error_codes_map_to_speech_errors() {
        assert_eq!(error_from_code("aborted", ""), None);
        assert_eq!(
            error_from_code("not-allowed", ""),
            Some(SpeechError::PermissionDenied)
        );
        assert_eq!(
            error_from_code("service-not-allowed", ""),
            Some(SpeechError::PermissionDenied)
        );
        assert_eq!(error_from_code("network", ""), Some(SpeechError::Network));
        assert_eq!(error_from_code("no-speech", ""), Some(SpeechError::NoMatch));
        assert_eq!(
            error_from_code("language-not-supported", ""),
            Some(SpeechError::Unsupported)
        );
        assert_eq!(
            error_from_code("audio-capture", " no microphone "),
            Some(SpeechError::Other("audio-capture: no microphone".into()))
        );
        assert_eq!(
            error_from_code("bad-grammar", ""),
            Some(SpeechError::Other("bad-grammar".into()))
        );
    }

    #[test]
    fn results_split_into_finals_and_one_partial() {
        let results = [
            (true, " hello ".to_owned()),
            (false, "wor".to_owned()),
            (false, "ld".to_owned()),
            (true, String::new()),
        ];
        assert_eq!(
            result_events(&results),
            [
                SpeechEvent::Final("hello".into()),
                SpeechEvent::Partial("wor ld".into())
            ]
        );
        assert!(result_events(&[]).is_empty());
    }
}
