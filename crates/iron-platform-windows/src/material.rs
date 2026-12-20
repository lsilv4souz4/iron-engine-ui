//! The system materials behind a window (Windows 11 22H2 and later).

use iron_platform::{NativeWindowHandle, PlatformError, PlatformResult, WindowMaterial};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TABBEDWINDOW,
    DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
};

fn set(window: HWND, attribute: i32, value: i32) -> PlatformResult<()> {
    // SAFETY: both attributes take four bytes, read during the call; a handle
    // that is not a window is an error.
    let result = unsafe {
        DwmSetWindowAttribute(
            window,
            attribute as u32,
            (&raw const value).cast(),
            std::mem::size_of::<i32>() as u32,
        )
    };
    if result < 0 {
        return Err(PlatformError::Failed(format!(
            "DwmSetWindowAttribute({attribute}): {result:#010x}"
        )));
    }
    Ok(())
}

pub(crate) fn set_window_material(
    window: NativeWindowHandle,
    material: WindowMaterial,
    dark: bool,
) -> PlatformResult<()> {
    let backdrop = match material {
        WindowMaterial::Solid => DWMSBT_NONE,
        WindowMaterial::Wallpaper => DWMSBT_MAINWINDOW,
        WindowMaterial::WallpaperStrong => DWMSBT_TABBEDWINDOW,
        WindowMaterial::Blurred => DWMSBT_TRANSIENTWINDOW,
        _ => return Err(PlatformError::unsupported("window_material", "windows")),
    };
    let window = window as HWND;
    set(window, DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(dark))?;
    set(window, DWMWA_SYSTEMBACKDROP_TYPE, backdrop)
}
