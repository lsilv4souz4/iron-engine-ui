//! # iron-components-navigation
//!
//! Material Design 3 navigation components of Iron Engine UI, moved out of
//! `iron-components`: the top app bar and the adaptive scaffold, the
//! navigation bar, rail and drawer, the breadcrumb and the tabs.
//!
//! `iron-components` re-exports every module at its old path
//! (`crate::widgets::navigation`, `crate::widgets::tabs`,
//! …) and every item (`crate::widgets::Md3NavigationBar`, …), so
//! applications keep using those.
//!
//! **Depends on:** `iron-controls` (badges, menus, popup host,
//! status bar), `iron-engine-core` (widget trait, layout, scene, events, locale),
//! `md3-design` (component metrics, window size classes, colors and
//! springs), `md3-icons` (symbols).

pub mod breadcrumb;
pub mod navigation;
pub mod navigation_bar;
pub mod navigation_drawer;
pub mod navigation_rail;
mod navigation_support;
pub mod tabs;

pub use navigation_support::NavDestination;
