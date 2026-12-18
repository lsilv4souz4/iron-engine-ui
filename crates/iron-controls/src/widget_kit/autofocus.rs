//! Initial focus of a control: `with_autofocus(true)` asks for keyboard
//! focus once, at the first layout after the control is mounted, through
//! the deferred focus request of the core
//! ([`request_focus_after_layout`](iron_engine_core::core::interaction::request_focus_after_layout)).
//! A focus trap that opens around the control (a modal dialog) reads
//! [`Widget::autofocus_target`](iron_engine_core::core::widget::Widget::autofocus_target)
//! and gives that target the initial focus instead of its first action.
//!
//! One implementation for every focusable leaf control, and for every
//! control that wraps one (a number field over a text field), through the
//! [`autofocus!`](crate::autofocus) macro.

use iron_engine_core::core::widget::WidgetId;

/// Whether a control asked for the initial focus, and whether it already
/// requested it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Autofocus {
    wanted: bool,
    requested: bool,
}

impl Autofocus {
    /// No initial focus.
    pub const NONE: Self = Self {
        wanted: false,
        requested: false,
    };

    /// Asks for the initial focus (or not). Turning it on again after the
    /// request was made asks once more, at the next layout.
    pub fn set(&mut self, wanted: bool) {
        self.wanted = wanted;
        self.requested = false;
    }

    /// Whether the control asked for the initial focus.
    pub fn wanted(&self) -> bool {
        self.wanted
    }

    /// Called at the start of every layout of the control `id`: the first
    /// layout with the control focusable requests the focus, once. A control
    /// disabled at its first layout gives the request up.
    pub fn on_layout(&mut self, id: WidgetId, focusable: bool) {
        if self.wanted && !self.requested {
            self.requested = true;
            if focusable {
                iron_engine_core::core::interaction::request_focus_after_layout(id);
            }
        }
    }
}

/// The initial-focus parts of a focusable leaf control, over an
/// [`Autofocus`] field, or of a control that wraps one.
///
/// - `builders field <name>` generates `with_autofocus(bool)`,
///   `set_autofocus(bool)` and `has_autofocus()` (inside the control's
///   `impl`).
/// - `widget field <name>` generates `autofocus_target` (inside its
///   `impl Widget`), the control's own id. A control whose focus goes to a
///   part names it: `widget field <name>, target |this| this.part_id`.
///
/// The control calls `self.<name>.on_layout(target, focusable)` at the start
/// of its `layout`, with the same target.
///
/// A control that wraps a focusable control and lays it out (a number field
/// over a text field) keeps no [`Autofocus`] of its own and forwards both
/// parts to the inner control, which requests the focus at its own layout:
///
/// - `builders delegate |this| this.inner` generates the same three
///   builders over the inner control's `set_autofocus` and `has_autofocus`.
///   When reading and writing take different expressions, give both
///   (`delegate |this| this.host.anchor(), mut this.host.anchor_mut()`).
/// - `widget delegate |this| this.inner` generates `autofocus_target`, the
///   inner control's, so a modal dialog around the wrapper gives the inner
///   control its initial focus.
#[macro_export]
macro_rules! autofocus {
    (builders field $field:ident) => {
        /// Takes keyboard focus when the control first appears: the first
        /// layout after it is mounted requests the focus, once. Inside a
        /// modal dialog the marked control gets the initial focus instead of
        /// the dialog's first action.
        #[must_use]
        pub fn with_autofocus(mut self, autofocus: bool) -> Self {
            self.$field.set(autofocus);
            self
        }

        /// [`with_autofocus`](Self::with_autofocus) on a control already
        /// built: turning it on again asks once more, at the next layout.
        pub fn set_autofocus(&mut self, autofocus: bool) {
            self.$field.set(autofocus);
        }

        /// Whether the control asked for the initial focus.
        pub fn has_autofocus(&self) -> bool {
            self.$field.wanted()
        }
    };
    (builders delegate |$this:ident| $inner:expr) => {
        $crate::autofocus!(builders delegate |$this| $inner, mut $inner);
    };
    (builders delegate |$this:ident| $inner:expr, mut $inner_mut:expr) => {
        /// Takes keyboard focus when the control first appears: the first
        /// layout after it is mounted requests the focus, once. Inside a
        /// modal dialog the marked control gets the initial focus instead of
        /// the dialog's first action.
        #[must_use]
        pub fn with_autofocus(mut self, autofocus: bool) -> Self {
            self.set_autofocus(autofocus);
            self
        }

        /// [`with_autofocus`](Self::with_autofocus) on a control already
        /// built: turning it on again asks once more, at the next layout.
        pub fn set_autofocus(&mut self, autofocus: bool) {
            let $this = self;
            $inner_mut.set_autofocus(autofocus);
        }

        /// Whether the control asked for the initial focus.
        pub fn has_autofocus(&self) -> bool {
            let $this = self;
            $inner.has_autofocus()
        }
    };
    (widget delegate |$this:ident| $inner:expr) => {
        fn autofocus_target(&self) -> Option<::iron_engine_core::core::widget::WidgetId> {
            use ::iron_engine_core::core::widget::Widget as _;
            let $this = self;
            $inner.autofocus_target()
        }
    };
    (widget field $field:ident) => {
        $crate::autofocus!(widget field $field, target |this| this.id());
    };
    (widget field $field:ident, target |$this:ident| $target:expr) => {
        fn autofocus_target(&self) -> Option<::iron_engine_core::core::widget::WidgetId> {
            let $this = self;
            $this.$field.wanted().then(|| $target)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::core::interaction::{pending_focus_request, take_deferred_focus_request};

    #[test]
    fn requests_once_and_only_when_wanted() {
        let _ = take_deferred_focus_request();
        let id = WidgetId::next();
        let mut none = Autofocus::NONE;
        none.on_layout(id, true);
        assert_eq!(pending_focus_request(), None);

        let mut focus = Autofocus::default();
        focus.set(true);
        focus.on_layout(id, true);
        assert_eq!(take_deferred_focus_request(), Some(id));
        focus.on_layout(id, true);
        assert_eq!(pending_focus_request(), None, "only the first layout");

        let mut disabled = Autofocus::default();
        disabled.set(true);
        disabled.on_layout(id, false);
        disabled.on_layout(id, true);
        assert_eq!(pending_focus_request(), None, "given up while disabled");
    }
}
