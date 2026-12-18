//! The error of [`GpuCompletionService::submit`](crate::GpuCompletionService::submit).

/// Why [`GpuCompletionService::submit`](crate::GpuCompletionService::submit) failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GpuCompletionError {
    /// Native: the frame was submitted, but the completion worker is gone
    /// (the device failed), so nobody will report its completion. Never
    /// resubmit the encoder or treat its resources as completed.
    WorkerUnavailable,
    /// Browser: the service failed earlier and refused the frame; nothing was
    /// submitted.
    ServiceUnavailable,
}

impl std::fmt::Display for GpuCompletionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::WorkerUnavailable => "GPU completion worker unavailable",
            Self::ServiceUnavailable => "GPU completion service unavailable",
        })
    }
}

impl std::error::Error for GpuCompletionError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_errors_keep_their_text() {
        let err = GpuCompletionError::WorkerUnavailable;
        assert!(matches!(err, GpuCompletionError::WorkerUnavailable));
        assert_eq!(err.to_string(), "GPU completion worker unavailable");
        assert_eq!(
            GpuCompletionError::ServiceUnavailable.to_string(),
            "GPU completion service unavailable"
        );
    }
}
