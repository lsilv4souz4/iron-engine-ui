//! Logical UI metrics, independent of the monitor's physical DPI scale.
//! Density changes spacing/row allocation; it never shrinks the chosen text.
//!
//! ```
//! use iron_engine_core::core::metrics::{UiDensity, UiMetrics};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let metrics = UiMetrics::new(2.0, UiDensity::Comfortable)?;
//! let _ = metrics;
//! # Ok(())
//! # }
//! ```
//!
//! The windowed example (`WinitApp::with_ui_metrics`) is in `iron-engine-ui`.
//!
//! Density adjusts library row heights by -8/0/+8 dp: `padding()` applies half of it
//! (-4/0/+4 dp, never below 2 dp) on each side. It is not a transform:
//! explicit consumer dimensions, icons, strokes and effect radii stay in logical dp.
//! Text zoom accepts finite 0.5..=3.0; standard typography is preserved when toggling.
//! Custom widgets resolve their base type sizes through CssContext::ui_metrics during
//! layout, and reuse those resolved values for painting, input and accessible text.
//!
//! The types live in `md3-design`; they also carry the theme's
//! [`ComponentMetrics`](md3_design::ComponentMetrics).

pub use md3_design::metrics::{TypeRole, TypeStyle, UiDensity, UiMetrics, UiMetricsError};
