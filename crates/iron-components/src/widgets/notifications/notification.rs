//! Notification (`Notification`) and its action buttons.

use super::*;

/// Action button of a notification.
#[derive(Clone)]
pub struct NotificationAction {
    /// Label of the action button.
    pub label: String,
    pub(super) callback: Option<NotificationCallback>,
}

impl std::fmt::Debug for NotificationAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotificationAction")
            .field("label", &self.label)
            .field("callback", &self.callback.is_some())
            .finish()
    }
}

/// What to show.
#[derive(Debug, Clone)]
pub struct Notification {
    /// Deduplication key: another `show` with the same key adds to the counter.
    pub key: Option<String>,
    /// Severity (defines colors and default deadline).
    pub severity: Severity,
    /// Optional title.
    pub title: Option<String>,
    /// Message text.
    pub message: String,
    /// Optional action button.
    pub action: Option<NotificationAction>,
    /// Requested deadline.
    pub duration: NotificationDuration,
    /// Shows the close button (default `true`).
    pub dismissible: bool,
}

impl Notification {
    /// Creates an informational notification with the given message.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            key: None,
            severity: Severity::Info,
            title: None,
            message: message.into(),
            action: None,
            duration: NotificationDuration::Auto,
            dismissible: true,
        }
    }
    /// Creates an informational notification.
    pub fn info(message: impl Into<String>) -> Self {
        Self::new(message)
    }
    /// Creates a success notification.
    pub fn success(message: impl Into<String>) -> Self {
        Self::new(message).with_severity(Severity::Success)
    }
    /// Creates a warning notification.
    pub fn warning(message: impl Into<String>) -> Self {
        Self::new(message).with_severity(Severity::Warning)
    }
    /// Creates an error notification (no deadline).
    pub fn error(message: impl Into<String>) -> Self {
        Self::new(message).with_severity(Severity::Error)
    }
    /// Sets the severity.
    pub fn with_severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }
    /// Sets the deduplication key.
    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }
    /// Sets the title.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }
    /// Action with a callback (`Send + Sync`: the notification may come from a worker).
    pub fn with_action(
        mut self,
        label: impl Into<String>,
        callback: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        self.action = Some(NotificationAction {
            label: label.into(),
            callback: Some(Arc::new(callback)),
        });
        self
    }
    /// Action without a callback (the result arrives through `set_on_result`).
    pub fn with_action_label(mut self, label: impl Into<String>) -> Self {
        self.action = Some(NotificationAction {
            label: label.into(),
            callback: None,
        });
        self
    }
    /// Sets the requested deadline.
    pub fn with_duration(mut self, duration: NotificationDuration) -> Self {
        self.duration = duration;
        self
    }
    /// Sets whether the notification shows the close button.
    pub fn with_dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }

    /// Effective deadline; an error never has a deadline.
    pub fn resolved_duration(&self) -> Option<Duration> {
        if self.severity == Severity::Error {
            return None;
        }
        match self.duration {
            NotificationDuration::Auto => self.severity.default_duration(),
            NotificationDuration::Indefinite => None,
            NotificationDuration::After(d) => (!d.is_zero()).then_some(d),
        }
    }
}
