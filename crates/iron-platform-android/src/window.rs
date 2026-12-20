//! Window queries on Android. Only the system areas have an
//! answer: global pointer, window under a point and mouse capture do not
//! exist in a full-screen app, and touch metrics stay with the host.
//!
//! The strips come from `View.getRootWindowInsets()` of the activity's window:
//! system bars and camera cutout (`WindowInsets.Type`, Android 11+);
//! before that, `getSystemWindowInset*` together with the `DisplayCutout` (Android 9+).
//! The on-screen keyboard is not included: it is not a safe area, and whoever needs it
//! reads the window size.

use crate::AndroidPlatform;
use iron_platform::{
    NativeWindowHandle, NativeWindowQueries, PlatformError, PlatformResult, PointerMetrics,
    SafeAreaInsets, WindowCapabilities,
};

/// The largest strip of each edge between two readings (bars and cutout).
pub(crate) fn widest(a: SafeAreaInsets, b: SafeAreaInsets) -> SafeAreaInsets {
    SafeAreaInsets {
        top: a.top.max(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
        left: a.left.max(b.left),
    }
}

/// Strips in whole Android pixels (top, right, bottom, left);
/// negatives do not exist and become zero.
pub(crate) fn insets_from_px(top: i32, right: i32, bottom: i32, left: i32) -> SafeAreaInsets {
    let px = |value: i32| value.max(0) as f32;
    SafeAreaInsets {
        top: px(top),
        right: px(right),
        bottom: px(bottom),
        left: px(left),
    }
}

impl NativeWindowQueries for AndroidPlatform {
    fn window_platform(&self) -> &'static str {
        "android"
    }

    fn capabilities(&self) -> WindowCapabilities {
        WindowCapabilities {
            safe_area: cfg!(target_os = "android"),
            ..WindowCapabilities::default()
        }
    }

    fn pointer_screen(&self) -> Option<[i32; 2]> {
        None
    }

    fn top_window_at(&self, _point: [i32; 2]) -> Option<NativeWindowHandle> {
        None
    }

    fn captured_window(&self) -> Option<NativeWindowHandle> {
        None
    }

    fn pointer_metrics(&self) -> PlatformResult<PointerMetrics> {
        Err(PlatformError::unsupported(
            "pointer metrics",
            iron_platform::OsFamily::Android.name(),
        ))
    }

    /// The activity has a single window: `window` is ignored.
    fn safe_area(&self, _window: NativeWindowHandle) -> PlatformResult<SafeAreaInsets> {
        read_safe_area()
    }

    /// The IME insets of the decor view (API 30+; older versions fold
    /// the keyboard into the bars of `safe_area` already).
    fn keyboard_inset(&self, _window: NativeWindowHandle) -> PlatformResult<f32> {
        read_keyboard_inset()
    }

    /// `WindowInsetsController` (API 30+): dark icons over a light app.
    fn set_system_bars_over(&self, _window: NativeWindowHandle, dark: bool) -> PlatformResult<()> {
        set_bars_appearance(!dark)
    }

    /// The activity's requested orientation (the window cannot be
    /// resized on Android; the screen turns).
    fn request_screen_orientation(
        &self,
        _window: NativeWindowHandle,
        orientation: iron_platform::ScreenOrientation,
    ) -> PlatformResult<()> {
        set_requested_orientation(orientation)
    }

    /// CPU pixels on the activity's window (`ANativeWindow_lock`).
    /// The activity has a single window: `window` is ignored.
    fn present_pixels(
        &self,
        _window: NativeWindowHandle,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> PlatformResult<()> {
        present_rgba(width, height, rgba)
    }
    fn end_present_pixels(&self, _window: NativeWindowHandle) -> PlatformResult<()> {
        #[cfg(target_os = "android")]
        return crate::overlay::end();
        #[cfg(not(target_os = "android"))]
        Ok(())
    }
}

/// Copies `rgba` (`width` pixels per row, rows top to bottom) into a buffer
/// of `rows` lines of `stride` pixels, of which the first `visible` show, 4
/// bytes per pixel: `write(offset, row)` per line. The buffer may be smaller
/// or larger than the frame (a rotation in between): what does not overlap
/// is left alone.
pub(crate) fn copy_rows(
    rgba: &[u8],
    width: usize,
    visible: usize,
    stride: usize,
    rows: usize,
    mut write: impl FnMut(usize, &[u8]),
) {
    let row_bytes = width * 4;
    let shown = row_bytes.min(visible.min(stride) * 4);
    if row_bytes == 0 {
        return;
    }
    for (index, row) in rgba.chunks_exact(row_bytes).take(rows).enumerate() {
        if let Some(part) = row.get(..shown) {
            write(index * stride * 4, part);
        }
    }
}

#[cfg(not(target_os = "android"))]
fn present_rgba(_width: u32, _height: u32, _rgba: &[u8]) -> PlatformResult<()> {
    Err(crate::off_android("present_pixels"))
}

/// Through a child surface of the window (`overlay`), so the window
/// stays free for the GPU surface of a retry.
#[cfg(target_os = "android")]
fn present_rgba(width: u32, height: u32, rgba: &[u8]) -> PlatformResult<()> {
    if width == 0 || height == 0 || rgba.len() != width as usize * height as usize * 4 {
        return Err(PlatformError::InvalidInput(
            "present_pixels: pixels do not match the size".into(),
        ));
    }
    crate::overlay::present(width, height, rgba)
}

/// `ActivityInfo.SCREEN_ORIENTATION_*` of `orientation`.
pub(crate) fn activity_orientation(orientation: iron_platform::ScreenOrientation) -> i32 {
    use iron_platform::ScreenOrientation as O;
    match orientation {
        O::Unspecified => -1,
        O::Landscape => 0,
        O::Portrait => 1,
        O::ReverseLandscape => 8,
        O::ReversePortrait => 9,
    }
}

#[cfg(not(target_os = "android"))]
fn set_requested_orientation(_orientation: iron_platform::ScreenOrientation) -> PlatformResult<()> {
    Err(crate::off_android("request_screen_orientation"))
}

#[cfg(target_os = "android")]
fn set_requested_orientation(orientation: iron_platform::ScreenOrientation) -> PlatformResult<()> {
    use jni::objects::JValue;
    let value = activity_orientation(orientation);
    crate::native::with_window_activity("request_screen_orientation", |env, activity| {
        env.call_method(
            activity,
            "setRequestedOrientation",
            "(I)V",
            &[JValue::Int(value)],
        )?;
        Ok(())
    })
}

#[cfg(not(target_os = "android"))]
fn set_bars_appearance(_light: bool) -> PlatformResult<()> {
    Err(crate::off_android("set_system_bars_over"))
}

#[cfg(target_os = "android")]
fn set_bars_appearance(light: bool) -> PlatformResult<()> {
    use jni::objects::JValue;
    /// `APPEARANCE_LIGHT_STATUS_BARS | APPEARANCE_LIGHT_NAVIGATION_BARS`.
    const LIGHT: i32 = 8 | 16;
    crate::native::with_window_activity("set_system_bars_over", |env, activity| {
        if crate::native::sdk_int(env)? < 30 {
            return Ok(());
        }
        let window = env
            .call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?
            .l()?;
        let controller = env
            .call_method(
                &window,
                "getInsetsController",
                "()Landroid/view/WindowInsetsController;",
                &[],
            )?
            .l()?;
        // Null until the window is attached to the screen.
        if !controller.is_null() {
            env.call_method(
                &controller,
                "setSystemBarsAppearance",
                "(II)V",
                &[
                    JValue::Int(if light { LIGHT } else { 0 }),
                    JValue::Int(LIGHT),
                ],
            )?;
        }
        Ok(())
    })
}

#[cfg(not(target_os = "android"))]
fn read_safe_area() -> PlatformResult<SafeAreaInsets> {
    Err(crate::off_android("safe_area"))
}

#[cfg(target_os = "android")]
fn read_safe_area() -> PlatformResult<SafeAreaInsets> {
    use jni::objects::{JObject, JValue};
    use jni::JNIEnv;

    fn sides(
        env: &mut JNIEnv,
        object: &JObject,
        getters: [&str; 4],
    ) -> jni::errors::Result<SafeAreaInsets> {
        let mut values = [0; 4];
        for (value, getter) in values.iter_mut().zip(getters) {
            *value = env.call_method(object, getter, "()I", &[])?.i()?;
        }
        let [top, right, bottom, left] = values;
        Ok(insets_from_px(top, right, bottom, left))
    }

    /// API 30+: system bars and cutout in one `getInsets` query.
    fn modern_insets(env: &mut JNIEnv, insets: &JObject) -> jni::errors::Result<SafeAreaInsets> {
        let bars = env
            .call_static_method("android/view/WindowInsets$Type", "systemBars", "()I", &[])?
            .i()?;
        let cutout = env
            .call_static_method(
                "android/view/WindowInsets$Type",
                "displayCutout",
                "()I",
                &[],
            )?
            .i()?;
        let edges = env
            .call_method(
                insets,
                "getInsets",
                "(I)Landroid/graphics/Insets;",
                &[JValue::Int(bars | cutout)],
            )?
            .l()?;
        let mut values = [0; 4];
        for (value, field) in values.iter_mut().zip(["top", "right", "bottom", "left"]) {
            *value = env.get_field(&edges, field, "I")?.i()?;
        }
        let [top, right, bottom, left] = values;
        Ok(insets_from_px(top, right, bottom, left))
    }

    let found = crate::native::with_window_activity("safe_area", |env, activity| {
        let window = env
            .call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?
            .l()?;
        let decor = env
            .call_method(&window, "getDecorView", "()Landroid/view/View;", &[])?
            .l()?;
        let insets = env
            .call_method(
                &decor,
                "getRootWindowInsets",
                "()Landroid/view/WindowInsets;",
                &[],
            )?
            .l()?;
        // Null until the window is attached to the screen.
        if insets.is_null() {
            return Ok(None);
        }
        let sdk = crate::native::sdk_int(env)?;
        // API 30+: one query for bars and cutout. If it throws on some
        // device, the deprecated per-side getters below still work.
        let modern = if sdk >= 30 {
            match modern_insets(env, &insets) {
                Ok(found) => Some(found),
                Err(_) => {
                    let _ = crate::native::java_exception(env);
                    None
                }
            }
        } else {
            None
        };
        if let Some(found) = modern {
            return Ok(Some(found));
        }
        let bars = sides(
            env,
            &insets,
            [
                "getSystemWindowInsetTop",
                "getSystemWindowInsetRight",
                "getSystemWindowInsetBottom",
                "getSystemWindowInsetLeft",
            ],
        )?;
        if sdk < 28 {
            return Ok(Some(bars));
        }
        let cutout = env
            .call_method(
                &insets,
                "getDisplayCutout",
                "()Landroid/view/DisplayCutout;",
                &[],
            )?
            .l()?;
        if cutout.is_null() {
            return Ok(Some(bars));
        }
        let cutout = sides(
            env,
            &cutout,
            [
                "getSafeInsetTop",
                "getSafeInsetRight",
                "getSafeInsetBottom",
                "getSafeInsetLeft",
            ],
        )?;
        Ok(Some(widest(bars, cutout)))
    })?;
    found.ok_or_else(|| PlatformError::Failed("safe_area: the window is not on screen yet".into()))
}

#[cfg(not(target_os = "android"))]
fn read_keyboard_inset() -> PlatformResult<f32> {
    Err(crate::off_android("keyboard_inset"))
}

#[cfg(target_os = "android")]
fn read_keyboard_inset() -> PlatformResult<f32> {
    use jni::objects::JValue;

    let found = crate::native::with_window_activity("keyboard_inset", |env, activity| {
        if crate::native::sdk_int(env)? < 30 {
            return Ok(Some(None));
        }
        let window = env
            .call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?
            .l()?;
        let decor = env
            .call_method(&window, "getDecorView", "()Landroid/view/View;", &[])?
            .l()?;
        let insets = env
            .call_method(
                &decor,
                "getRootWindowInsets",
                "()Landroid/view/WindowInsets;",
                &[],
            )?
            .l()?;
        // Null until the window is attached to the screen.
        if insets.is_null() {
            return Ok(None);
        }
        let ime = env
            .call_static_method("android/view/WindowInsets$Type", "ime", "()I", &[])?
            .i()?;
        let edges = env
            .call_method(
                &insets,
                "getInsets",
                "(I)Landroid/graphics/Insets;",
                &[JValue::Int(ime)],
            )?
            .l()?;
        Ok(Some(Some(env.get_field(&edges, "bottom", "I")?.i()?)))
    })?;
    match found {
        Some(Some(px)) => Ok(px.max(0) as f32),
        Some(None) => Err(PlatformError::unsupported(
            "keyboard_inset",
            "Android before API 30",
        )),
        None => Err(PlatformError::Failed(
            "keyboard_inset: the window is not on screen yet".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Android constants of each orientation; `Unspecified`
    /// (-1) gives the screen back to the sensor.
    #[test]
    fn orientations_map_to_the_activity_constants() {
        use iron_platform::ScreenOrientation as O;
        assert_eq!(activity_orientation(O::Unspecified), -1);
        assert_eq!(activity_orientation(O::Landscape), 0);
        assert_eq!(activity_orientation(O::Portrait), 1);
        assert_eq!(activity_orientation(O::ReverseLandscape), 8);
        assert_eq!(activity_orientation(O::ReversePortrait), 9);
    }

    /// Rows land at the buffer's stride; columns and lines past the
    /// buffer are dropped.
    #[test]
    fn rows_are_copied_at_the_buffer_stride() {
        let frame: Vec<u8> = (0..24).collect(); // 3 x 2 pixels
        let mut buffer = [0u8; 4 * 4 * 2];
        copy_rows(&frame, 3, 3, 4, 2, |offset, row| {
            buffer[offset..offset + row.len()].copy_from_slice(row);
        });
        assert_eq!(&buffer[0..12], &frame[0..12]);
        assert_eq!(&buffer[12..16], &[0; 4], "stride padding untouched");
        assert_eq!(&buffer[16..28], &frame[12..24]);
        let mut lines = Vec::new();
        copy_rows(&frame, 3, 2, 2, 1, |offset, row| {
            lines.push((offset, row.len()))
        });
        assert_eq!(lines, [(0, 8)], "a narrower, shorter buffer");
    }

    #[test]
    fn bars_and_cutout_combine_by_the_widest_side() {
        let bars = insets_from_px(63, 0, 48, 0);
        let cutout = insets_from_px(80, 0, 0, -5);
        assert_eq!(
            widest(bars, cutout),
            SafeAreaInsets {
                top: 80.0,
                right: 0.0,
                bottom: 48.0,
                left: 0.0
            }
        );
        // 2.625 px per dp (420 dpi): 63 px of status bar = 24 dp.
        assert!((bars.to_logical(2.625).top - 24.0).abs() < 1e-4);
        assert_eq!(bars.to_logical(0.0), bars);
    }
}
