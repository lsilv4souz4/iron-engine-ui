//! Iron-layout against Taffy (a dev dependency only) on the same
//! trees. Run with `cargo bench -p iron-layout --bench vs_taffy`.
//!
//! The trees, the scenarios and the timing live in `common/`, shared with
//! the comparison that also includes Yoga (`vs_yoga/`, a standalone package:
//! Yoga is C++ and is built from its source).

mod common;

fn main() {
    common::report(&[common::iron(), common::taffy()]);
}
