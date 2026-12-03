//! Host diagnostics sink.
//!
//! The host used to write to `stdout`/`stderr` directly, which goes nowhere on
//! `wasm32-unknown-unknown`. Messages now go through [`emit`]: by default
//! `println!`/`eprintln!` on native targets (same output as before) and
//! nothing on wasm32, until the application or the web host installs a sink
//! with [`set_log_sink`] (the web host forwards to `console.log/warn`).
//! No third-party `log` facade is involved.
use std::fmt;
use std::sync::OnceLock;

/// Severity of a host message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LogLevel {
    /// Progress notes (window created, pipelines compiled).
    Info,
    /// Recoverable problems (a fallback was taken, an operation was refused).
    Warn,
}

/// Receiver of host messages.
pub type LogSink = fn(LogLevel, &str);

static SINK: OnceLock<LogSink> = OnceLock::new();

/// Run telemetry that also receives every warning (etapa 11). Set by
/// `WinitApp::with_telemetry`; the last recorder attached wins.
static TELEMETRY_TAP: std::sync::Mutex<
    Option<iron_engine_core::core::telemetry::TelemetryRecorder>,
> = std::sync::Mutex::new(None);

pub(crate) fn set_telemetry_tap(
    recorder: Option<iron_engine_core::core::telemetry::TelemetryRecorder>,
) {
    if let Ok(mut tap) = TELEMETRY_TAP.lock() {
        *tap = recorder;
    }
}

/// Installs the process-wide sink. Only the first call wins; the rejected sink
/// is returned.
pub fn set_log_sink(sink: LogSink) -> Result<(), LogSink> {
    SINK.set(sink)
}

#[doc(hidden)]
pub fn emit(level: LogLevel, args: fmt::Arguments<'_>) {
    let observer = iron_engine_runtime::observe::global();
    if observer.is_enabled() {
        let severity = match level {
            LogLevel::Info => iron_engine_runtime::observe::Severity::Info,
            LogLevel::Warn => iron_engine_runtime::observe::Severity::Warn,
        };
        observer.log(
            iron_engine_runtime::observe::now_ms(),
            severity,
            "host",
            args.to_string(),
        );
    }
    if level == LogLevel::Warn {
        if let Ok(tap) = TELEMETRY_TAP.lock() {
            if let Some(recorder) = tap.as_ref() {
                recorder.record_issue(
                    iron_engine_core::core::telemetry::Severity::Warn,
                    iron_engine_core::core::telemetry::Area::Stability,
                    "host_warning",
                    &args.to_string(),
                );
            }
        }
    }
    if let Some(sink) = SINK.get() {
        sink(level, &args.to_string());
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    match level {
        LogLevel::Info => println!("{args}"),
        LogLevel::Warn => eprintln!("{args}"),
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (level, args);
}

/// `println!` replacement: an [`LogLevel::Info`] message.
macro_rules! log_info {
    ($($arg:tt)*) => { $crate::log::emit($crate::log::LogLevel::Info, format_args!($($arg)*)) };
}
/// `eprintln!` replacement: a [`LogLevel::Warn`] message.
macro_rules! log_warn {
    ($($arg:tt)*) => { $crate::log::emit($crate::log::LogLevel::Warn, format_args!($($arg)*)) };
}
pub(crate) use {log_info, log_warn};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_without_a_sink_do_not_fail() {
        emit(LogLevel::Info, format_args!("info {}", 1));
        emit(LogLevel::Warn, format_args!("warn {}", 2));
    }
}
