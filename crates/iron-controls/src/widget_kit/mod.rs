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

// Initial focus of a control, one request at its first layout.
pub mod autofocus;
// The event callbacks of a control (`with_on_change`, ...), one comparable type.
pub mod callback;
pub mod expressive_support;
// Which interface event asks for which haptic or sound, one table.
pub mod feedback;
pub mod field_notch;
// Error, required and supporting text, one model for every input.
pub mod field_status;
// The app's validators of a text field, synchronous and asynchronous, one runner.
pub mod entrance;
pub mod field_validation;
pub mod glass_chrome;
pub mod overlay_core;
// Icon names typed by apps: one rule for toolbar, FAB menu and icon button.
pub mod icon_lookup;
/// The handle that turns into a clear lens while it is held.
pub mod held_lens;
// The indices of a multiple selection, one check for every component.
pub mod index_selection;
// Hover, focus, press, long press, double click and repeat, one implementation.
pub mod interaction_events;
// Icons around a label, one geometry for the button-like widgets.
pub mod label_icons;
// Loading as a common state of the action controls.
pub mod loading;
// The tree of a menu another widget opens and the trigger's link to it, one rule.
pub mod menu_nodes;
pub mod pagination;
pub mod popup_carry;
pub mod primitives;
pub mod progress_support;
// The press ripple, one implementation for every pressable control.
pub mod ripple;
pub mod scroll;
pub mod services;
// The size scale shared by the button and the icon button.
pub mod size_scale;
// Animated style change between interaction states.
pub mod state_fade;
pub mod state_layer;
pub mod style;
pub mod tab_chrome;
// Keyboard, autofill and Enter-key traits of the text widgets, one set of builders.
pub mod text_input;
