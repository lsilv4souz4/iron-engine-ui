//! Refactoring macros that generate the widgets' repeated builders
//! (`with_id`, `with_disabled`) with a signature, docs and body identical to the
//! hand-written ones. They only cover the forms whose body is exactly the same;
//! special cases (delegation to a child, cascade, `TICK`, `publish_member`…)
//! remain hand-written.
//!
//! Usage, inside an `impl Md3Foo { ... }` block:
//!
//! ```ignore
//! with_id_builder!();
//! with_disabled_builder!(
//!     /// Sets whether the button is disabled.
//!     field disabled
//! );
//! with_disabled_builder!(
//!     /// Disables (or enables) the entire drawer.
//!     field core.disabled, mark Dirty::PAINT
//! );
//! with_disabled_prop_builder!(
//!     /// Disables (or enables) the rating, with a fixed or reactive value.
//!     bind_mark Dirty::PAINT
//! );
//! ```

/// `pub fn with_id(mut self, id: WidgetId) -> Self` with the standard doc.
/// Requires an `id: WidgetId` field.
#[macro_export]
macro_rules! with_id_builder {
    () => {
        /// Fixes the widget id (for example `WidgetId::from_key("save")`),
        /// so a rebuilt tree keeps focus, capture and animations. Inside
        /// `iron_engine_core::core::widget::keyed` every id is stable already.
        pub fn with_id(mut self, id: ::iron_engine_core::core::widget::WidgetId) -> Self {
            self.id = id;
            self
        }
    };
}

/// `pub fn with_disabled(mut self, disabled: bool) -> Self` that writes
/// `self.<field>` and, with `mark FLAGS`, calls `self.retained.mark(FLAGS)`.
/// The doc comes from the caller (`/// ...` before `field`).
#[macro_export]
macro_rules! with_disabled_builder {
    ($(#[$meta:meta])* field $($field:ident).+ $(, mark $flags:expr)?) => {
        $(#[$meta])*
        pub fn with_disabled(mut self, disabled: bool) -> Self {
            self.$($field).+ = disabled;
            $(self.retained.mark($flags);)?
            self
        }
    };
}

/// `pub fn with_disabled(mut self, disabled: impl Into<Prop<bool>>) -> Self`
/// that writes `self.disabled`/`self.disabled_bind`. With `bind_mark FLAGS` the
/// bind marks `self.retained` with `FLAGS` when it changes; with `mark FLAGS` it marks
/// `self.retained` already at the call. The doc comes from the caller.
#[macro_export]
macro_rules! with_disabled_prop_builder {
    ($(#[$meta:meta])* plain) => {
        $(#[$meta])*
        pub fn with_disabled(
            mut self,
            disabled: impl Into<::iron_engine_core::core::prop::Prop<bool>>,
        ) -> Self {
            let (disabled, bind) = disabled.into().into_parts();
            self.disabled = disabled;
            self.disabled_bind = bind;
            self
        }
    };
    ($(#[$meta:meta])* bind_mark $bflags:expr $(, mark $flags:expr)?) => {
        $(#[$meta])*
        pub fn with_disabled(
            mut self,
            disabled: impl Into<::iron_engine_core::core::prop::Prop<bool>>,
        ) -> Self {
            let (disabled, bind) = disabled.into().into_parts();
            self.disabled = disabled;
            self.disabled_bind = bind.map(|b| b.marking(self.retained.handle(), $bflags));
            $(self.retained.mark($flags);)?
            self
        }
    };
}

/// `with_cursor` and `with_disabled_cursor` over an
/// `iron_engine_core::core::cursor::WidgetCursor` field (`field cursor`, or a path
/// such as `field look.cursor`). The doc of `with_cursor` names the widget's
/// default (`default "..."`).
#[macro_export]
macro_rules! with_cursor_builders {
    (field $($field:ident).+, default $default:literal) => {
        #[doc = concat!(
            "R31-32: the pointer cursor over the widget while it is enabled (default: ",
            $default,
            "). Descendants without a cursor of their own show it too."
        )]
        pub fn with_cursor(mut self, cursor: ::iron_engine_core::core::cursor::CursorIcon) -> Self {
            self.$($field).+.enabled = Some(cursor);
            self
        }

        /// Opt-in cursor while the widget is disabled (for example
        /// `CursorIcon::NotAllowed`). Without one a disabled widget shows its
        /// parent's cursor, as the native systems do.
        pub fn with_disabled_cursor(
            mut self,
            cursor: ::iron_engine_core::core::cursor::CursorIcon,
        ) -> Self {
            self.$($field).+.disabled = Some(cursor);
            self
        }
    };
}

/// `with_max_width(impl Into<MaxWidth>)` and `max_width()`, the same in
/// every component with a width limit. The doc of the builder comes from the
/// caller and names the default.
///
/// - `field a.b`: a [`MaxWidth`](iron_engine_core::css::MaxWidth) field holding
///   the limit (the constructor sets the default). `then method` calls
///   `self.method()` after a change, for a widget that keeps a built style.
/// - `themed field a.b, default |this| expr`: an `Option<MaxWidth>` field
///   that overrides a default read from the theme or from other state; also
///   generates `effective_max_width()`.
// Shared with the other component crates.
#[macro_export]
macro_rules! with_max_width_builder {
    ($(#[$meta:meta])* field $($field:ident).+ $(, then $after:ident)?) => {
        $(#[$meta])*
        pub fn with_max_width(mut self, max: impl Into<::iron_engine_core::css::MaxWidth>) -> Self {
            self.$($field).+ = max.into();
            $(self.$after();)?
            self
        }

        /// The widest the component gets, in dp; `None` when it has no limit.
        pub fn max_width(&self) -> Option<f32> {
            self.$($field).+.get()
        }
    };
    ($(#[$meta:meta])* themed field $($field:ident).+, default |$this:ident| $default:expr) => {
        $(#[$meta])*
        pub fn with_max_width(mut self, max: impl Into<::iron_engine_core::css::MaxWidth>) -> Self {
            self.$($field).+ = Some(max.into());
            self
        }

        /// The widest the component gets, in dp; `None` when it has no limit.
        pub fn max_width(&self) -> Option<f32> {
            self.effective_max_width().get()
        }

        /// The limit in force: the one given, or the default.
        pub(crate) fn effective_max_width(&self) -> ::iron_engine_core::css::MaxWidth {
            let $this = self;
            self.$($field).+
                .unwrap_or_else(|| ::iron_engine_core::css::MaxWidth::dp($default))
        }
    };
}

/// `style`, `with_style` and `set_style` for a component that keeps its
/// per-instance [`StyleOverride`](crate::widget_kit::style::StyleOverride) in
/// `self.style`. `set_style` marks `self.retained` for layout and paint when
/// the style changed.
#[macro_export]
macro_rules! style_override_builders {
    () => {
        $crate::style_override_builders!(retained);
    };
    ($retained:ident) => {
        /// Explicit changes over the theme's slot of this component
        /// (corner, fill, border, material, elevation).
        pub fn style(&self) -> &$crate::widget_kit::style::StyleOverride {
            &self.style
        }
        /// Per-instance style: what it sets replaces the theme's value for
        /// this component only; the rest follows the theme.
        #[must_use]
        pub fn with_style(mut self, style: $crate::widget_kit::style::StyleOverride) -> Self {
            self.style = style;
            self
        }
        /// Changes the per-instance style and repaints, only if it changed.
        pub fn set_style(&mut self, style: $crate::widget_kit::style::StyleOverride) {
            if self.style != style {
                self.style = style;
                self.$retained.mark(
                    ::iron_engine_core::core::dirty::Dirty::LAYOUT
                        | ::iron_engine_core::core::dirty::Dirty::PAINT,
                );
            }
        }
    };
    (method $mark:ident) => {
        /// Explicit changes over the theme's slot of this component
        /// (corner, fill, border, material, elevation).
        pub fn style(&self) -> &$crate::widget_kit::style::StyleOverride {
            &self.style
        }
        /// Per-instance style: what it sets replaces the theme's value for
        /// this component only; the rest follows the theme.
        #[must_use]
        pub fn with_style(mut self, style: $crate::widget_kit::style::StyleOverride) -> Self {
            self.style = style;
            self
        }
        /// Changes the per-instance style and repaints, only if it changed.
        pub fn set_style(&mut self, style: $crate::widget_kit::style::StyleOverride) {
            if self.style != style {
                self.style = style;
                self.$mark(
                    ::iron_engine_core::core::dirty::Dirty::LAYOUT
                        | ::iron_engine_core::core::dirty::Dirty::PAINT,
                );
            }
        }
    };
}
