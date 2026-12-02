//! Opens URLs with `Intent.ACTION_VIEW`, for a URL the trait validated. The system
//! chooses the browser (or the email app, for `mailto:`); with no app
//! that can open it, `ActivityNotFoundException` becomes an error.

use crate::AndroidPlatform;
use iron_platform::{PlatformResult, UrlOpener};

impl UrlOpener for AndroidPlatform {
    fn open_validated(&self, url: &str) -> PlatformResult<()> {
        open_native(url)
    }
}

#[cfg(not(target_os = "android"))]
fn open_native(_url: &str) -> PlatformResult<()> {
    Err(crate::off_android("open URL"))
}

#[cfg(target_os = "android")]
fn open_native(url: &str) -> PlatformResult<()> {
    use jni::objects::JValue;

    /// `Intent.FLAG_ACTIVITY_NEW_TASK`: the browser opens in its own task.
    const FLAG_ACTIVITY_NEW_TASK: i32 = 0x1000_0000;

    crate::native::with_activity("open URL", |env, activity| {
        let text = env.new_string(url)?;
        let uri = env
            .call_static_method(
                "android/net/Uri",
                "parse",
                "(Ljava/lang/String;)Landroid/net/Uri;",
                &[JValue::Object(&text)],
            )?
            .l()?;
        let action = env
            .get_static_field(
                "android/content/Intent",
                "ACTION_VIEW",
                "Ljava/lang/String;",
            )?
            .l()?;
        let intent = env.new_object(
            "android/content/Intent",
            "(Ljava/lang/String;Landroid/net/Uri;)V",
            &[JValue::Object(&action), JValue::Object(&uri)],
        )?;
        env.call_method(
            &intent,
            "addFlags",
            "(I)Landroid/content/Intent;",
            &[JValue::Int(FLAG_ACTIVITY_NEW_TASK)],
        )?;
        env.call_method(
            activity,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&intent)],
        )?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejected_urls_never_reach_the_system() {
        // Validation comes before any call to the system.
        let result = AndroidPlatform.open_url("file:///sdcard/a.apk");
        assert!(matches!(
            result,
            Err(iron_platform::PlatformError::InvalidInput(_))
        ));
    }
}
