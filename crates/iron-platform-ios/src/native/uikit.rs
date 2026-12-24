//! Calls to UIKit through the Objective-C runtime (`msg_send!` on
//! dynamic classes, without objc2-ui-kit).

use block2::Block;
use iron_platform::{NativeWindowHandle, PlatformError, PlatformResult};
use objc2::encode::{Encode, Encoding};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{class, msg_send, MainThreadMarker};
use objc2_foundation::{NSDictionary, NSString, NSURL};

#[link(name = "UIKit", kind = "framework")]
extern "C" {
    fn UIAccessibilityIsReduceMotionEnabled() -> Bool;
    fn UIAccessibilityIsReduceTransparencyEnabled() -> Bool;
    // `UIAccessibilityNotifications` is a `uint32_t`; the argument is an `id` (nil here).
    static UIAccessibilityScreenChangedNotification: u32;
    fn UIAccessibilityPostNotification(notification: u32, argument: *mut AnyObject);
}

/// `UIEdgeInsets` (CGFloat is `double` on 64-bit iOS).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct UIEdgeInsets {
    top: f64,
    left: f64,
    bottom: f64,
    right: f64,
}

// SAFETY: the `repr(C)` layout with four `double`s is that of `UIEdgeInsets`.
unsafe impl Encode for UIEdgeInsets {
    const ENCODING: Encoding = Encoding::Struct(
        "UIEdgeInsets",
        &[f64::ENCODING, f64::ENCODING, f64::ENCODING, f64::ENCODING],
    );
}

fn main_thread(feature: &str) -> PlatformResult<MainThreadMarker> {
    MainThreadMarker::new()
        .ok_or_else(|| PlatformError::Failed(format!("{feature}: not on the main thread")))
}

/// The handle's `UIView`. The caller guarantees the handle is the view of a
/// live window (the host registers the winit view and clears it on close).
fn view<'a>(_mtm: MainThreadMarker, handle: NativeWindowHandle) -> &'a AnyObject {
    // SAFETY: see the module convention: the handle is a live `UIView`, used
    // only during the call, on the main thread.
    unsafe { &*(handle as *const AnyObject) }
}

/// What the preferences read from the trait collection.
#[derive(Debug)]
pub(crate) struct Traits {
    pub style: isize,
    pub contrast: isize,
    pub category: Option<String>,
    pub reduce_motion: bool,
    pub reduce_transparency: bool,
}

/// Traits of the main window's view or, without one, of the screen.
pub(crate) fn traits(window: Option<NativeWindowHandle>) -> PlatformResult<Traits> {
    let mtm = main_thread("preferences")?;
    // SAFETY: documented UIKit messages, on the main thread; the
    // returns are objects retained by `objc2`.
    let collection: Option<Retained<AnyObject>> = unsafe {
        match window {
            Some(handle) => msg_send![view(mtm, handle), traitCollection],
            None => {
                let screen: Option<Retained<AnyObject>> = msg_send![class!(UIScreen), mainScreen];
                match screen {
                    Some(screen) => msg_send![&screen, traitCollection],
                    None => None,
                }
            }
        }
    };
    let collection = collection
        .ok_or_else(|| PlatformError::Failed("preferences: no traitCollection".to_owned()))?;
    // SAFETY: `NSInteger` and `NSString` properties of `UITraitCollection`.
    let (style, contrast, category) = unsafe {
        let style: isize = msg_send![&collection, userInterfaceStyle];
        let contrast: isize = msg_send![&collection, accessibilityContrast];
        let category: Option<Retained<NSString>> =
            msg_send![&collection, preferredContentSizeCategory];
        (style, contrast, category)
    };
    // SAFETY: UIKit C functions with no arguments, safe on any thread.
    let (reduce_motion, reduce_transparency) = unsafe {
        (
            UIAccessibilityIsReduceMotionEnabled().as_bool(),
            UIAccessibilityIsReduceTransparencyEnabled().as_bool(),
        )
    };
    Ok(Traits {
        style,
        contrast,
        category: category.map(|c| c.to_string()),
        reduce_motion,
        reduce_transparency,
    })
}

/// Safe areas of the view in points `[top, right, bottom, left]` and the
/// content scale factor.
pub(crate) fn safe_area(handle: NativeWindowHandle) -> PlatformResult<([f64; 4], f64)> {
    let mtm = main_thread("safe_area")?;
    let view = view(mtm, handle);
    // SAFETY: documented `UIView` properties, on the main thread.
    let (window, insets, scale) = unsafe {
        let window: Option<Retained<AnyObject>> = msg_send![view, window];
        let insets: UIEdgeInsets = msg_send![view, safeAreaInsets];
        let scale: f64 = msg_send![view, contentScaleFactor];
        (window, insets, scale)
    };
    if window.is_none() {
        // Before the view enters a window the strips are zero: the host tries again.
        return Err(PlatformError::Failed(
            "safe_area: the view is not in a window yet".to_owned(),
        ));
    }
    Ok((
        [insets.top, insets.right, insets.bottom, insets.left],
        scale,
    ))
}

/// Whether the handle's view is in a window now. A full-screen
/// modal (the photo picker) takes the presenting view out of its window
/// until it is dismissed; drawing then waits on `nextDrawable` in vain.
pub(crate) fn view_in_window(handle: NativeWindowHandle) -> PlatformResult<bool> {
    let mtm = main_thread("view_in_window")?;
    let view = view(mtm, handle);
    // SAFETY: documented `UIView` property, on the main thread.
    let window: Option<Retained<AnyObject>> = unsafe { msg_send![view, window] };
    Ok(window.is_some())
}

/// Raw `UIApplication.applicationState` and, when `view` is
/// in a window with a scene, that scene's raw `activationState`.
pub(crate) fn app_activity(
    window_view: Option<NativeWindowHandle>,
) -> PlatformResult<(isize, Option<isize>)> {
    let mtm = main_thread("app_activity")?;
    // SAFETY: `sharedApplication` and documented (NSInteger) properties of
    // `UIApplication`, `UIView`, `UIWindow` and `UIScene`, on the main
    // thread; the objects stay retained by `objc2` during the call.
    unsafe {
        let app: Option<Retained<AnyObject>> = msg_send![class!(UIApplication), sharedApplication];
        let app = app.ok_or_else(|| {
            PlatformError::Failed("app_activity: no shared application".to_owned())
        })?;
        let application: isize = msg_send![&app, applicationState];
        let mut scene_state = None;
        if let Some(handle) = window_view {
            let window: Option<Retained<AnyObject>> = msg_send![view(mtm, handle), window];
            if let Some(window) = window {
                let scene: Option<Retained<AnyObject>> = msg_send![&window, windowScene];
                if let Some(scene) = scene {
                    let state: isize = msg_send![&scene, activationState];
                    scene_state = Some(state);
                }
            }
        }
        Ok((application, scene_state))
    }
}

/// `UIAccessibilityPostNotification(ScreenChanged, nil)`, so
/// VoiceOver and XCTest read the whole tree again.
pub(crate) fn post_screen_changed() -> PlatformResult<()> {
    let _mtm = main_thread("post_screen_changed")?;
    // SAFETY: documented UIKit function and constant, on the main thread;
    // the notification accepts a nil argument.
    unsafe {
        UIAccessibilityPostNotification(
            UIAccessibilityScreenChangedNotification,
            std::ptr::null_mut(),
        );
    }
    Ok(())
}

fn general_pasteboard() -> Option<Retained<AnyObject>> {
    // SAFETY: `UIPasteboard` can be used from any thread.
    unsafe { msg_send![class!(UIPasteboard), generalPasteboard] }
}

/// Text of the general pasteboard; `None` when there is no text.
pub(crate) fn pasteboard_text() -> Option<String> {
    let board = general_pasteboard()?;
    // SAFETY: nullable `string` property of `UIPasteboard`.
    let text: Option<Retained<NSString>> = unsafe { msg_send![&board, string] };
    text.map(|t| t.to_string())
}

/// Replaces the contents of the general pasteboard with `text`.
pub(crate) fn set_pasteboard_text(text: &str) {
    if let Some(board) = general_pasteboard() {
        let text = NSString::from_str(text);
        // SAFETY: `UIPasteboard`'s `setString:` with a live `NSString`.
        unsafe {
            let _: () = msg_send![&board, setString: &*text];
        }
    }
}

/// Opens `url` (already validated) through the system.
///
/// `Ok(())` means the request was handed to UIKit, not that an app opened
/// it: UIKit reports the outcome later, to a completion handler, and the
/// contract is synchronous. A refusal by the system is not seen here.
pub(crate) fn open_url(url: &str) -> PlatformResult<()> {
    let _mtm = main_thread("open URL")?;
    let url = NSURL::URLWithString(&NSString::from_str(url))
        .ok_or_else(|| PlatformError::InvalidInput(format!("URL rejected by NSURL: {url}")))?;
    let options = NSDictionary::<NSString, AnyObject>::new();
    let completion: Option<&Block<dyn Fn(Bool)>> = None;
    // SAFETY: `UIApplication` on the main thread; arguments alive during
    // the call; no completion block.
    unsafe {
        let app: Option<Retained<AnyObject>> = msg_send![class!(UIApplication), sharedApplication];
        let app =
            app.ok_or_else(|| PlatformError::Failed("open URL: no UIApplication".to_owned()))?;
        let _: () = msg_send![
            &app,
            openURL: &*url,
            options: &*options,
            completionHandler: completion
        ];
    }
    Ok(())
}

/// Plays one UIKit feedback generator. The generator is created for the
/// call: UIKit keeps the Taptic Engine awake only around `prepare`, which a
/// one-shot does not need.
pub(crate) fn haptic(generator: crate::feedback::Generator) -> PlatformResult<()> {
    use crate::feedback::Generator;
    let _mtm = main_thread("haptics")?;
    // SAFETY: documented UIKit classes and messages (iOS 10), on the main
    // thread; the arguments are the `NSInteger` raw values of the UIKit
    // enums; each generator is retained by `objc2` until the end of its arm.
    unsafe {
        match generator {
            Generator::Selection => {
                let made: Retained<AnyObject> =
                    msg_send![class!(UISelectionFeedbackGenerator), new];
                let _: () = msg_send![&made, selectionChanged];
            }
            Generator::Impact(style) => {
                let made: Retained<AnyObject> = msg_send![
                    msg_send![class!(UIImpactFeedbackGenerator), alloc],
                    initWithStyle: style
                ];
                let _: () = msg_send![&made, impactOccurred];
            }
            Generator::Notification(kind) => {
                let made: Retained<AnyObject> =
                    msg_send![class!(UINotificationFeedbackGenerator), new];
                let _: () = msg_send![&made, notificationOccurred: kind];
            }
        }
    }
    Ok(())
}

/// Writes the `UITextInputTraits` values of the handle's view and, with
/// `reload`, has UIKit read them again for the keyboard on screen.
/// `Unsupported` when the view does not store them (it
/// does not answer the setters).
pub(crate) fn set_keyboard_traits(
    handle: NativeWindowHandle,
    traits: crate::text_input::KeyboardTraits,
    reload: bool,
) -> PlatformResult<()> {
    let mtm = main_thread("text_input_hints")?;
    let view = view(mtm, handle);
    let content_type = traits.content_type.map(NSString::from_str);
    // SAFETY: documented `NSObject`, `UITextInputTraits` and `UIResponder`
    // messages, on the main thread, sent only after the view says it answers
    // the setters; the arguments are the `NSInteger` raw values of the UIKit
    // enums, a `BOOL` and an `NSString` (or nil) retained for the call.
    unsafe {
        let stores: bool = msg_send![view, respondsToSelector: objc2::sel!(setKeyboardType:)];
        let stores_all: bool =
            msg_send![view, respondsToSelector: objc2::sel!(setTextContentType:)];
        if !(stores && stores_all) {
            return Err(PlatformError::unsupported(
                "text_input_hints",
                iron_platform::OsFamily::Ios.name(),
            ));
        }
        let _: () = msg_send![view, setKeyboardType: traits.keyboard];
        let _: () = msg_send![view, setReturnKeyType: traits.return_key];
        let _: () = msg_send![view, setAutocapitalizationType: traits.autocapitalization];
        let _: () = msg_send![view, setAutocorrectionType: traits.autocorrection];
        let _: () = msg_send![view, setSpellCheckingType: traits.spell_checking];
        let _: () = msg_send![view, setSecureTextEntry: traits.secure];
        let _: () = msg_send![view, setTextContentType: content_type.as_deref()];
        if reload {
            // The keyboard on screen takes the new values.
            let _: () = msg_send![view, reloadInputViews];
        }
    }
    Ok(())
}
