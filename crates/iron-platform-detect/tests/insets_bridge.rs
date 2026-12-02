//! An app with its own insets listener says so by calling
//! `notify_insets_changed`; from then on the host stops checking a keyboard
//! that is up now and then.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

#[test]
fn the_first_inset_notice_marks_the_app_as_having_a_bridge() {
    assert!(!iron_platform_detect::has_insets_bridge(), "no bridge yet");
    iron_platform_detect::notify_system_changed();
    assert!(
        !iron_platform_detect::has_insets_bridge(),
        "the host's own system notices are not a bridge"
    );
    assert!(
        !iron_platform_detect::take_insets_notice(),
        "the host's own notices leave no mark (no reread loop)"
    );
    iron_platform_detect::notify_insets_changed();
    assert!(iron_platform_detect::has_insets_bridge());
    assert!(
        iron_platform_detect::take_insets_notice(),
        "the app's notice is seen"
    );
    assert!(!iron_platform_detect::take_insets_notice(), "once");
}
