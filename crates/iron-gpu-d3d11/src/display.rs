//! What the display of a window shows: whether Windows composes it in an
//! extended range, and how bright the white of an ordinary app is there.

use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
};

/// White of an ordinary app on the display of `window` (an `HWND`), as a
/// multiple of 80 nits, the unit of an extended-range swapchain. `None` when
/// the display is in standard range.
pub fn extended_white(window: isize) -> Option<f32> {
    let name = device_name(HWND(window as *mut _))?;
    // Asked of the system every time: DXGI answers with what it saw when its
    // factory was made.
    active_paths()?.iter().find_map(|path| {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
        source.header = header(
            DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            std::mem::size_of_val(&source),
            path.sourceInfo.adapterId,
            path.sourceInfo.id,
        );
        ask(&mut source.header)?;
        if source.viewGdiDeviceName != name {
            return None;
        }
        let target = path.targetInfo;
        let mut color = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
        color.header = header(
            DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
            std::mem::size_of_val(&color),
            target.adapterId,
            target.id,
        );
        ask(&mut color.header)?;
        // SAFETY: the two forms of the union have the same size and any bits
        // are valid in both. Bit 1 says that the extended range is on.
        if unsafe { color.Anonymous.value } & 2 == 0 {
            return None;
        }
        let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL::default();
        white.header = header(
            DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
            std::mem::size_of_val(&white),
            target.adapterId,
            target.id,
        );
        // In thousandths of 80 nits.
        let level = ask(&mut white.header).map_or(1.0, |()| white.SDRWhiteLevel as f32 / 1000.0);
        Some(level.clamp(1.0, 16.0))
    })
}

/// The name Windows gives the display that shows most of `window`.
fn device_name(window: HWND) -> Option<[u16; 32]> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of_val(&info) as u32;
    // SAFETY: the structure says its size, which is that of the longer form,
    // and outlives the call; an invalid window only gives a display anyway.
    unsafe {
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>())
            .as_bool()
            .then_some(info.szDevice)
    }
}

fn active_paths() -> Option<Vec<DISPLAYCONFIG_PATH_INFO>> {
    let (mut paths, mut modes) = (0, 0);
    // SAFETY: the counts and the buffers, as long as the counts say, outlive
    // the calls.
    unsafe {
        let asked = GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes);
        if asked != ERROR_SUCCESS {
            return None;
        }
        let mut found = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut unused = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        let asked = QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut paths,
            found.as_mut_ptr(),
            &mut modes,
            unused.as_mut_ptr(),
            None,
        );
        found.truncate(paths as usize);
        (asked == ERROR_SUCCESS).then_some(found)
    }
}

fn header(
    kind: DISPLAYCONFIG_DEVICE_INFO_TYPE,
    size: usize,
    adapter: windows::Win32::Foundation::LUID,
    id: u32,
) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: kind,
        size: size as u32,
        adapterId: adapter,
        id,
    }
}

/// Fills the structure that starts with `header`.
fn ask(header: &mut DISPLAYCONFIG_DEVICE_INFO_HEADER) -> Option<()> {
    // SAFETY: every caller passes the first field of the structure whose size
    // the header gives, and it outlives the call.
    let answer = unsafe { DisplayConfigGetDeviceInfo(header) };
    (answer == 0).then_some(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_display_answers_with_a_usable_white_or_none() {
        // Without a window, the nearest display is the main one.
        if let Some(white) = super::extended_white(0) {
            assert!((1.0..=16.0).contains(&white), "{white}");
        }
    }
}
