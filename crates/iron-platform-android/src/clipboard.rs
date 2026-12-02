//! Clipboard through `ClipboardManager`. Writes plain text and, with
//! `set_text_and_html`, also HTML (`ClipData.newHtmlText`). From Android 10
//! onwards only the foreground app can read: in the background the reading comes
//! back empty, as the system delivers it.

use crate::AndroidPlatform;
use iron_platform::{Clipboard, PlatformResult};

/// What a read of the primary clip means. Decided without JNI so the host can test it.
#[cfg(any(target_os = "android", test))]
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ClipState {
    /// No clip, or a clip with no items: nothing to paste.
    Empty,
    /// A clip with at least one item.
    HasItem,
}

/// A null clip reads as an empty clipboard. `getPrimaryClip()` returns null
/// both when the clipboard is empty and when the system hides it from an app
/// in the background, and the API gives no way to tell the two apart. Treating null as an
/// error ("app in the background") made paste fail with the app in the
/// foreground and an empty
/// clipboard, so null is empty.
#[cfg(any(target_os = "android", test))]
pub(crate) fn clip_state(clip_is_null: bool, item_count: i32) -> ClipState {
    if clip_is_null || item_count == 0 {
        ClipState::Empty
    } else {
        ClipState::HasItem
    }
}

#[cfg(test)]
mod tests {
    use super::{clip_state, ClipState};

    #[test]
    fn a_null_clip_reads_as_an_empty_clipboard() {
        assert_eq!(clip_state(true, 0), ClipState::Empty);
    }

    #[test]
    fn a_clip_without_items_is_empty() {
        assert_eq!(clip_state(false, 0), ClipState::Empty);
    }

    #[test]
    fn a_clip_with_an_item_has_text() {
        assert_eq!(clip_state(false, 1), ClipState::HasItem);
    }
}

impl Clipboard for AndroidPlatform {
    fn clipboard_platform(&self) -> &'static str {
        "android"
    }

    fn get_text(&self) -> PlatformResult<String> {
        native::get_text()
    }

    fn set_text(&self, text: &str) -> PlatformResult<()> {
        native::set_clip(text, None)
    }

    fn set_text_and_html(&self, text: &str, html: &str) -> PlatformResult<()> {
        native::set_clip(text, Some(html))
    }

    fn supports_html(&self) -> bool {
        cfg!(target_os = "android")
    }
}

#[cfg(not(target_os = "android"))]
mod native {
    use iron_platform::PlatformResult;

    pub(super) fn get_text() -> PlatformResult<String> {
        Err(crate::off_android("clipboard"))
    }

    pub(super) fn set_clip(_text: &str, _html: Option<&str>) -> PlatformResult<()> {
        Err(crate::off_android("clipboard"))
    }
}

#[cfg(target_os = "android")]
mod native {
    use iron_platform::PlatformResult;
    use jni::objects::{JObject, JValue};
    use jni::JNIEnv;

    fn manager<'local>(
        env: &mut JNIEnv<'local>,
        activity: &JObject,
    ) -> jni::errors::Result<JObject<'local>> {
        let name = env.new_string("clipboard")?;
        env.call_method(
            activity,
            "getSystemService",
            "(Ljava/lang/String;)Ljava/lang/Object;",
            &[JValue::Object(&name)],
        )?
        .l()
    }

    use super::{clip_state, ClipState};

    pub(super) fn get_text() -> PlatformResult<String> {
        let text = crate::native::with_activity(
            "clipboard",
            |env, activity| -> jni::errors::Result<Option<String>> {
                let manager = manager(env, activity)?;
                let clip = env
                    .call_method(
                        &manager,
                        "getPrimaryClip",
                        "()Landroid/content/ClipData;",
                        &[],
                    )?
                    .l()?;
                // Count the items only when there is a clip: a null clip has none to count.
                let count = if clip.is_null() {
                    0
                } else {
                    env.call_method(&clip, "getItemCount", "()I", &[])?.i()?
                };
                if clip_state(clip.is_null(), count) == ClipState::Empty {
                    return Ok(Some(String::new()));
                }
                let item = env
                    .call_method(
                        &clip,
                        "getItemAt",
                        "(I)Landroid/content/ClipData$Item;",
                        &[JValue::Int(0)],
                    )?
                    .l()?;
                let text = env
                    .call_method(
                        &item,
                        "coerceToText",
                        "(Landroid/content/Context;)Ljava/lang/CharSequence;",
                        &[JValue::Object(activity)],
                    )?
                    .l()?;
                if text.is_null() {
                    return Ok(Some(String::new()));
                }
                let text = env
                    .call_method(&text, "toString", "()Ljava/lang/String;", &[])?
                    .l()?;
                Ok(Some(env.get_string(&text.into())?.into()))
            },
        )?;
        Ok(text.unwrap_or_default())
    }

    pub(super) fn set_clip(text: &str, html: Option<&str>) -> PlatformResult<()> {
        crate::native::with_activity("clipboard", |env, activity| {
            let manager = manager(env, activity)?;
            let label = env.new_string("text")?;
            let plain = env.new_string(text)?;
            let clip = match html {
                Some(html) => {
                    let html = env.new_string(html)?;
                    env.call_static_method(
                        "android/content/ClipData",
                        "newHtmlText",
                        "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;Ljava/lang/String;)Landroid/content/ClipData;",
                        &[
                            JValue::Object(&label),
                            JValue::Object(&plain),
                            JValue::Object(&html),
                        ],
                    )?
                }
                None => env.call_static_method(
                    "android/content/ClipData",
                    "newPlainText",
                    "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;",
                    &[JValue::Object(&label), JValue::Object(&plain)],
                )?,
            }
            .l()?;
            env.call_method(
                &manager,
                "setPrimaryClip",
                "(Landroid/content/ClipData;)V",
                &[JValue::Object(&clip)],
            )?;
            Ok(())
        })
    }
}
