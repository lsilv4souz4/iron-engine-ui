//! Building blocks shared by the Material Design 3 widgets of Iron Engine UI
//! (moved out of `iron-components`; a module of `iron-controls`). They are not finished widgets:
//! state layers and interaction flags, the overlay core (focus trap, scrim,
//! light dismiss), transparent anchor wrappers, popup state carried across
//! rebuilds, glass chrome, tab chrome, progress painting helpers, the
//! primitives (`Md3Surface`, `Md3Icon`, `Md3Divider`, `Md3Badge`), the scroll
//! view, the pagination model, the builder macros and the platform services
//! (clipboard, file dialogs, open URL).
//!
//! `iron-components` re-exports every module at its old path
//! (`iron_components::services`, `iron_components::widgets::scroll`, …), so
//! applications keep using those.
//!
/// Platform contracts and the choice of the system implementation, for the
/// services.
pub(crate) mod platform {
    pub use iron_platform::*;
    pub use iron_platform_detect::shared;
}

// Declared first: `macro_rules!` are visible only in modules after it.
#[macro_use]
mod builders;
mod prelude;

// Shared with iron-components.
#[doc(hidden)]
pub mod expressive_support;
// Shared with iron-components.
#[doc(hidden)]
pub mod glass_chrome;
// Shared with iron-components.
#[doc(hidden)]
pub mod overlay_core;
// Icon names typed by apps: one rule for toolbar, FAB menu and icon button.
pub mod icon_lookup;
// Icons around a label, one geometry for the button-like widgets.
pub mod label_icons;
pub mod pagination;
// Shared with iron-components.
#[doc(hidden)]
pub mod popup_carry;
// The look of the floating surfaces, applied the same way by all.
pub mod popup_surface;
pub mod primitives;
// Shared with iron-components.
#[doc(hidden)]
pub mod progress_support;
pub mod scroll;
pub mod services;
// Shared with iron-components.
#[doc(hidden)]
pub mod state_layer;
// Shared with iron-components.
#[doc(hidden)]
pub mod tab_chrome;
