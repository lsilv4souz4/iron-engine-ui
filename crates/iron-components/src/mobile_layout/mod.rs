//! Layout pieces of a mobile shell, also reachable as
//! `iron_engine_ui::mobile_layout`.
//!
//! Taken from what an Android app shell already uses, so that other apps do
//! not redo the math:
//!
//! * `arrange`: stacked portrait, phone on its side in columns or tablet with a
//!   side panel, by window width and height in dp;
//! * `Grow`: dividing free space by weights along the row or column
//!   (`grow_along`) or in a row, stretching the height (`grow_across`);
//! * `safe_area`: inner margin of the root from the system areas
//!   ([`SafeAreaInsets`](iron_platform::SafeAreaInsets)) and the size
//!   left over for the page;
//! * `sheet`: partial detent per sheet size and explicit height of the
//!   scrollable content of a bottom sheet.
//!
//! Everything is a pure function over numbers or styles: testable without a window.
//!
//! | Module | What it offers |
//! |---|---|
//! | `arrange` | `arrange(width, height)` in dp gives `Phone`, `Landscape` or `Tablet`. Width under 600 is a phone; height under 480 is a phone on its side; width of 840 or more is a tablet. `uses_bottom_sheets()` is `false` only on the tablet |
//! | `grow` | Trait `Grow` for `FlexContainer`: `grow_along(weight)` zeroes the base height and the minimums (column); `grow_across(weight)` zeroes the base width and the minimums and lets the height stretch (row) |
//! | `safe_area` | `apply_safe_area(&mut root, &mut applied, insets)` adds the system areas to the root's own padding, and takes off the ones applied last time (no areas, the root's own padding). `visible_size(window, insets)` is the size left over, never negative |
//! | `sheet` | `partial_fraction(size, height)` is the fraction of the partial detent (higher in a short window). `body_height(...)` is the height of the scrollable content: panel minus handle, header and navigation bar, at least 120 dp |
//!
//! Sheet sizes: `SheetSize::Large`, `Medium` and `Small`. `SheetChrome::default()`
//! uses a 56 dp handle, a 56 dp header and a 120 dp minimum.
//!
//! ```
//! use iron_components::mobile_layout::{arrange, Arrangement};
//! assert_eq!(arrange(411.0, 914.0), Arrangement::Phone);
//! assert_eq!(arrange(914.0, 411.0), Arrangement::Landscape);
//! ```

pub mod arrange;
pub mod grow;
pub mod safe_area;
pub mod sheet;

pub use arrange::{arrange, Arrangement};
pub use grow::Grow;
pub use safe_area::{apply_safe_area, visible_size};
pub use sheet::{body_height, partial_fraction, SheetChrome, SheetSize};
