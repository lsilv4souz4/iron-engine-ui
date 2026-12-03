//! Macros that delegate the widget of the single sections (disclosure).

/// Implements [`Widget`] for a public wrapper whose `section` field is an
/// [`ExpansionSection`], delegating everything (same id, same children).
// Shared with iron-components.
#[doc(hidden)]
#[macro_export]
macro_rules! delegate_section {
    ($ty:ty) => {
        // Every method goes to the section (`delegate_widget!`), including
        // `render_text`, `paints_self`, `paint_subtree_cacheable`,
        // `semantic_children`, `virtual_accessibility_nodes` and
        // `is_focusable`.
        impl iron_engine_core::core::widget::Widget for $ty {
            iron_engine_core::delegate_widget! {
                section;
                fn is_hit_testable(&self) -> bool {
                    false
                }
            }
        }
    };
}

/// Inherent methods shared by the single-section components.
// Shared with iron-components.
#[doc(hidden)]
#[macro_export]
macro_rules! section_methods {
    () => {
        /// Open (or animating to open).
        pub fn is_expanded(&self) -> bool {
            self.section.is_expanded()
        }
        /// Programmatic change: animates and updates a writable bound signal,
        /// without calling `on_toggle`.
        pub fn set_expanded(&mut self, expanded: bool) {
            self.section.set_expanded(expanded)
        }
        /// Id of the header (the button that toggles).
        pub fn header_id(&self) -> iron_engine_core::core::widget::WidgetId {
            self.section.header_id()
        }
        /// Id of the body (the `controls` target).
        pub fn body_id(&self) -> iron_engine_core::core::widget::WidgetId {
            self.section.body_id()
        }
        /// Body height measured at its natural size.
        pub fn content_height(&self) -> f32 {
            self.section.content_height()
        }
        /// The height or the chevron is still moving.
        pub fn is_animating(&self) -> bool {
            self.section.is_animating()
        }
    };
}
