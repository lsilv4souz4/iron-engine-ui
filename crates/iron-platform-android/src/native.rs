//! Access to the JVM and the activity. Four modules hold `unsafe`: this one,
//! `a11y/android.rs`, `overlay.rs` and `sensor.rs`. The pointers come from `ndk-context`,
//! which `android-activity` fills in when starting the `NativeActivity` and
//! which stay valid for as long as the process exists.

use iron_platform::{PlatformError, PlatformResult};
use jni::objects::JObject;
use jni::{JNIEnv, JavaVM};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Local references per call; all disappear on leaving the frame.
const LOCAL_FRAME: i32 = 32;

static ANDROID_APP: Mutex<Option<android_activity::AndroidApp>> = Mutex::new(None);

/// Stores `value` in `slot`. Returns `true` when the lock was poisoned by an earlier panic.
/// A poisoned lock still guards a plain `Option`, which no panic can leave half-written,
/// so the value is stored anyway.
fn store_slot<T>(slot: &Mutex<Option<T>>, value: T) -> bool {
    let (mut guard, poisoned) = match slot.lock() {
        Ok(guard) => (guard, false),
        Err(poisoned) => (poisoned.into_inner(), true),
    };
    *guard = Some(value);
    poisoned
}

/// The slot, read even when its lock was poisoned (see [`store_slot`]).
fn app_slot() -> MutexGuard<'static, Option<android_activity::AndroidApp>> {
    ANDROID_APP.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Stores the process's `AndroidApp`. `ndk-context` publishes the
/// Application, which has no `getWindow`; whoever needs the window
/// (`with_window_activity`) gets the current activity from here.
pub fn set_android_app(app: android_activity::AndroidApp) {
    if store_slot(&ANDROID_APP, app) {
        eprintln!(
            "iron-platform-android: the AndroidApp lock was poisoned by an earlier panic \
             in another thread; the app is stored anyway"
        );
    }
}

/// The activity's current `ANativeWindow` (`None` before
/// [`set_android_app`] or while the activity has no window).
pub(crate) fn current_native_window() -> Option<android_activity::ndk::native_window::NativeWindow>
{
    app_slot().as_ref().and_then(|a| a.native_window())
}

/// Like [`with_activity`], with the current **Activity** (not the Application):
/// for window methods. Fails if [`set_android_app`] was not called.
pub(crate) fn with_window_activity<R>(
    what: &str,
    f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<R>,
) -> PlatformResult<R> {
    let raw = app_slot()
        .as_ref()
        .map(|a| a.activity_as_ptr())
        .filter(|p| !p.is_null())
        .ok_or_else(|| PlatformError::Failed(format!("{what}: no AndroidApp (set_android_app)")))?;
    with_activity(what, |env, _application| {
        // SAFETY: `activity_as_ptr` is the global reference to the current activity,
        // owned by android-activity; `JObject` does not release it.
        let activity = unsafe { JObject::from_raw(raw.cast()) };
        f(env, &activity)
    })
}

/// Runs `f` with the current thread's `JNIEnv` (attached to the VM if needed) and the
/// activity. Java exceptions become `PlatformError::Failed` and are cleared.
pub(crate) fn with_activity<R>(
    what: &str,
    f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<R>,
) -> PlatformResult<R> {
    let context = ndk_context::android_context();
    if context.vm().is_null() || context.context().is_null() {
        return Err(PlatformError::Failed(format!(
            "{what}: the activity has not been published yet"
        )));
    }
    // SAFETY: `vm()` is the process's `JavaVM*`, published by android-activity.
    let vm = unsafe { JavaVM::from_raw(context.vm().cast()) }.map_err(|e| failed(what, &e))?;
    let mut env = vm.attach_current_thread().map_err(|e| failed(what, &e))?;
    // SAFETY: global reference to the activity, owned by android-activity;
    // `JObject` does not release it when it leaves scope.
    let activity = unsafe { JObject::from_raw(context.context().cast()) };
    let result = env.with_local_frame(LOCAL_FRAME, |env| f(env, &activity));
    result.map_err(|error| match java_exception(&mut env) {
        Some(java) => PlatformError::Failed(format!("{what}: {error}: {java}")),
        None => failed(what, &error),
    })
}

/// Clears a pending Java exception and returns its `toString()`, so the
/// error says which exception it was (logcat does not always show the
/// describe output).
pub(crate) fn java_exception(env: &mut JNIEnv) -> Option<String> {
    if !env.exception_check().unwrap_or(false) {
        return None;
    }
    let throwable = env.exception_occurred().ok();
    let _ = env.exception_describe();
    let _ = env.exception_clear();
    let throwable = throwable?;
    let text = env
        .call_method(&throwable, "toString", "()Ljava/lang/String;", &[])
        .and_then(|v| v.l())
        .ok()?;
    let text = jni::objects::JString::from(text);
    let message = env.get_string(&text).ok().map(String::from);
    let _ = env.exception_clear();
    message
}

fn failed(what: &str, error: &jni::errors::Error) -> PlatformError {
    PlatformError::Failed(format!("{what}: {error}"))
}

/// `Build.VERSION.SDK_INT`.
pub(crate) fn sdk_int(env: &mut JNIEnv) -> jni::errors::Result<i32> {
    env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?
        .i()
}

#[cfg(test)]
mod tests {
    use super::store_slot;
    use std::sync::{Mutex, PoisonError};
    // Tests of this module run only on Android builds (native is an Android-only module).

    /// A slot whose lock was poisoned by a panic while it was held.
    fn poisoned_slot() -> Mutex<Option<u8>> {
        let slot = Mutex::new(None);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = slot.lock();
            std::panic::resume_unwind(Box::new("earlier panic"));
        }));
        slot
    }

    #[test]
    fn a_poisoned_slot_still_receives_the_value() {
        let slot = poisoned_slot();
        assert!(store_slot(&slot, 7), "the poisoning must be reported");
        let stored = slot.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(*stored, Some(7));
    }

    #[test]
    fn a_healthy_slot_is_not_reported_as_poisoned() {
        let slot = Mutex::new(None);
        assert!(!store_slot(&slot, 7));
        let stored = slot.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(*stored, Some(7));
    }
}
