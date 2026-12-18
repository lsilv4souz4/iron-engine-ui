//! The adapter over the activity's View. Three modules hold `unsafe`: this one,
//! `native.rs` and `overlay.rs`. The JVM and activity pointers come from `ndk-context`, which
//! `android-activity` fills in at startup and which stay valid as long as the process
//! exists.

use accesskit::{ActionHandler, ActivationHandler, TreeUpdate};
use accesskit_android::InjectingAdapter;
use jni::objects::{JObject, JValue};
use jni::{JNIEnv, JavaVM};

/// `android.R.id.content`: the container of the window content.
const CONTENT_ID: i32 = 0x0102_0002;

/// Why the adapter was not created.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AccessibilityAdapterError {
    /// The activity has not been published in `ndk-context` yet.
    NoActivity,
    /// The View already has an `AccessibilityDelegate` (from another adapter).
    DelegateInUse,
    /// JNI failure, with the message.
    Jni(String),
}

impl std::fmt::Display for AccessibilityAdapterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoActivity => write!(f, "the activity has not been published yet"),
            Self::DelegateInUse => write!(f, "the View already has an accessibility delegate"),
            Self::Jni(why) => write!(f, "JNI: {why}"),
        }
    }
}

impl std::error::Error for AccessibilityAdapterError {}

impl From<jni::errors::Error> for AccessibilityAdapterError {
    fn from(error: jni::errors::Error) -> Self {
        Self::Jni(error.to_string())
    }
}

/// The AccessKit tree exposed to TalkBack and to UI tests.
#[derive(Debug)]
pub struct AndroidAccessibility {
    adapter: InjectingAdapter,
}

impl AndroidAccessibility {
    /// Injects the adapter into the activity's content View. `activation`
    /// answers when a screen reader asks for the tree (as on the desktop:
    /// with no tree ready, return `None` and wake the host); `action` receives the
    /// reader's requests (tap, focus, scroll). It can be called from any
    /// thread: the installation goes to the UI thread.
    pub fn new(
        activation: impl ActivationHandler + Send + 'static,
        action: impl ActionHandler + Send + 'static,
    ) -> Result<Self, AccessibilityAdapterError> {
        let context = ndk_context::android_context();
        if context.vm().is_null() || context.context().is_null() {
            return Err(AccessibilityAdapterError::NoActivity);
        }
        // SAFETY: `vm()` is the process's `JavaVM*`, published by android-activity.
        let vm = unsafe { JavaVM::from_raw(context.vm().cast()) }?;
        let mut env = vm.attach_current_thread()?;
        // SAFETY: a global reference to the activity, owned by android-activity;
        // `JObject` does not release it when it leaves scope.
        let activity = unsafe { JObject::from_raw(context.context().cast()) };
        let result = env.with_local_frame(16, |env| -> Result<Self, AccessibilityAdapterError> {
            let host = host_view(env, &activity)?;
            let delegate = env
                .call_method(
                    &host,
                    "getAccessibilityDelegate",
                    "()Landroid/view/View$AccessibilityDelegate;",
                    &[],
                )?
                .l()?;
            // `InjectingAdapter` panics on the UI thread if one is already set.
            if !delegate.is_null() {
                return Err(AccessibilityAdapterError::DelegateInUse);
            }
            Ok(Self {
                adapter: InjectingAdapter::new(env, &host, activation, action),
            })
        });
        if result.is_err() && env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        result
    }

    /// Applies the tree that `update` builds, only if some screen reader or
    /// test has already asked for the tree (otherwise `update` is not even called). The first
    /// update after a `request_initial_tree` that returned `None`
    /// must be the whole tree.
    pub fn update_if_active(&mut self, update: impl FnOnce() -> TreeUpdate) {
        self.adapter.update_if_active(update);
    }
}

/// The View that receives the delegate: the `NativeContentView` inside
/// `android.R.id.content` when it exists, otherwise the container, otherwise the decor.
fn host_view<'local>(
    env: &mut JNIEnv<'local>,
    activity: &JObject,
) -> Result<JObject<'local>, AccessibilityAdapterError> {
    let window = env
        .call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?
        .l()?;
    let decor = env
        .call_method(&window, "getDecorView", "()Landroid/view/View;", &[])?
        .l()?;
    let content = env
        .call_method(
            &decor,
            "findViewById",
            "(I)Landroid/view/View;",
            &[JValue::Int(CONTENT_ID)],
        )?
        .l()?;
    if content.is_null() {
        return Ok(decor);
    }
    if env.is_instance_of(&content, "android/view/ViewGroup")?
        && env
            .call_method(&content, "getChildCount", "()I", &[])?
            .i()?
            > 0
    {
        let child = env
            .call_method(
                &content,
                "getChildAt",
                "(I)Landroid/view/View;",
                &[JValue::Int(0)],
            )?
            .l()?;
        if !child.is_null() {
            return Ok(child);
        }
    }
    Ok(content)
}
