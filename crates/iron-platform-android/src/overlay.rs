//! Pixels shown over the activity's window without taking it.
//!
//! The GPU error screen is drawn on the CPU. Locking the activity's
//! `ANativeWindow` for CPU drawing connects the window to the CPU for good:
//! the "Try again" that follows asks Vulkan for a surface on the same window
//! and gets `ERROR_NATIVE_WINDOW_IN_USE_KHR`, which wgpu turns into a panic
//! (on an emulator the app closed). So the pixels go into a child
//! `ASurfaceControl` of the window, with a hardware buffer of their own, and
//! the window stays free for the GPU; ending the screen removes the child.
//! The same idea as the child window on Windows.
//!
//! `ASurfaceControl` is API 29; the gallery builds for 26, so its functions
//! are looked up at run time (`dlsym`). Below 29 the screen is not shown
//! (the window stays black, as before), never at the cost of the
//! retry.

use crate::overlay_plan::{after_lock, after_transaction, Step};
use iron_platform::{PlatformError, PlatformResult};
use std::ffi::{c_char, c_int, c_void, CStr};
use std::sync::{Mutex, OnceLock};

type SurfaceControl = c_void;
type Transaction = c_void;

type CreateFromWindow = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut SurfaceControl;
type Release = unsafe extern "C" fn(*mut SurfaceControl);
type TransactionCreate = unsafe extern "C" fn() -> *mut Transaction;
type TransactionUse = unsafe extern "C" fn(*mut Transaction);
type SetBuffer = unsafe extern "C" fn(*mut Transaction, *mut SurfaceControl, *mut c_void, c_int);
type SetVisibility = unsafe extern "C" fn(*mut Transaction, *mut SurfaceControl, i8);
type Reparent = unsafe extern "C" fn(*mut Transaction, *mut SurfaceControl, *mut SurfaceControl);

/// `ASurfaceControl` and `ASurfaceTransaction` entry points (API 29).
struct Api {
    create_from_window: CreateFromWindow,
    release: Release,
    transaction_create: TransactionCreate,
    transaction_delete: TransactionUse,
    transaction_apply: TransactionUse,
    set_buffer: SetBuffer,
    set_visibility: SetVisibility,
    reparent: Reparent,
}

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}
const RTLD_NOW: c_int = 2;

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| {
        // SAFETY: dlopen/dlsym of the system library with NUL-terminated
        // names; each pointer is used only with the C signature the NDK
        // documents for that name.
        unsafe {
            let lib = dlopen(c"libandroid.so".as_ptr(), RTLD_NOW);
            if lib.is_null() {
                return None;
            }
            let get = |name: &CStr| {
                let symbol = dlsym(lib, name.as_ptr());
                (!symbol.is_null()).then_some(symbol)
            };
            Some(Api {
                create_from_window: std::mem::transmute::<*mut c_void, CreateFromWindow>(get(
                    c"ASurfaceControl_createFromWindow",
                )?),
                release: std::mem::transmute::<*mut c_void, Release>(get(
                    c"ASurfaceControl_release",
                )?),
                transaction_create: std::mem::transmute::<*mut c_void, TransactionCreate>(get(
                    c"ASurfaceTransaction_create",
                )?),
                transaction_delete: std::mem::transmute::<*mut c_void, TransactionUse>(get(
                    c"ASurfaceTransaction_delete",
                )?),
                transaction_apply: std::mem::transmute::<*mut c_void, TransactionUse>(get(
                    c"ASurfaceTransaction_apply",
                )?),
                set_buffer: std::mem::transmute::<*mut c_void, SetBuffer>(get(
                    c"ASurfaceTransaction_setBuffer",
                )?),
                set_visibility: std::mem::transmute::<*mut c_void, SetVisibility>(get(
                    c"ASurfaceTransaction_setVisibility",
                )?),
                reparent: std::mem::transmute::<*mut c_void, Reparent>(get(
                    c"ASurfaceTransaction_reparent",
                )?),
            })
        }
    })
    .as_ref()
}

/// The child surface and the buffer it shows.
struct Overlay {
    control: *mut SurfaceControl,
    buffer: *mut ndk_sys::AHardwareBuffer,
}
// SAFETY: the pointers are only used under the `OVERLAY` lock, and the NDK
// objects they name may be used from any thread.
unsafe impl Send for Overlay {}

static OVERLAY: Mutex<Option<Overlay>> = Mutex::new(None);

use android_activity::ndk_sys;

const FORMAT_R8G8B8A8_UNORM: u32 = 1;
const USAGE_CPU_WRITE_OFTEN: u64 = 0x30;
const USAGE_GPU_SAMPLED_IMAGE: u64 = 0x100;
const USAGE_COMPOSER_OVERLAY: u64 = 0x800;
const VISIBILITY_SHOW: i8 = 1;

/// Shows `rgba` (`width` x `height`, rows top to bottom) over the activity's
/// window, replacing what the overlay showed.
pub(crate) fn present(width: u32, height: u32, rgba: &[u8]) -> PlatformResult<()> {
    let api = api().ok_or_else(|| {
        PlatformError::unsupported(
            "present_pixels",
            "Android below API 29 (no ASurfaceControl)",
        )
    })?;
    let window = crate::native::current_native_window().ok_or_else(|| {
        PlatformError::Failed("present_pixels: the activity has no window".into())
    })?;
    let mut slot = OVERLAY
        .lock()
        .map_err(|_| PlatformError::Failed("present_pixels: overlay lock".into()))?;
    // SAFETY: NDK calls with the pointers they returned; the buffer is locked
    // for CPU writes only between lock and unlock, and written within the
    // stride and rows its description reports.
    unsafe {
        let control = match slot.as_ref() {
            Some(overlay) => overlay.control,
            None => {
                let control = (api.create_from_window)(
                    window.ptr().as_ptr().cast(),
                    c"iron-gpu-failure".as_ptr(),
                );
                if control.is_null() {
                    return Err(PlatformError::Failed(
                        "present_pixels: ASurfaceControl_createFromWindow".into(),
                    ));
                }
                control
            }
        };
        let desc = ndk_sys::AHardwareBuffer_Desc {
            width,
            height,
            layers: 1,
            format: FORMAT_R8G8B8A8_UNORM,
            usage: USAGE_CPU_WRITE_OFTEN | USAGE_GPU_SAMPLED_IMAGE | USAGE_COMPOSER_OVERLAY,
            stride: 0,
            rfu0: 0,
            rfu1: 0,
        };
        let mut buffer = std::ptr::null_mut();
        if ndk_sys::AHardwareBuffer_allocate(&desc, &mut buffer) != 0 || buffer.is_null() {
            if slot.is_none() {
                (api.release)(control);
            }
            return Err(PlatformError::Failed(
                "present_pixels: AHardwareBuffer_allocate".into(),
            ));
        }
        let mut described = desc;
        ndk_sys::AHardwareBuffer_describe(buffer, &mut described);
        let mut address: *mut c_void = std::ptr::null_mut();
        let locked = ndk_sys::AHardwareBuffer_lock(
            buffer,
            USAGE_CPU_WRITE_OFTEN,
            -1,
            std::ptr::null(),
            &mut address,
        );
        // A failed lock or a null address must never end in showing the buffer
        // (its contents are undefined): release what this call made and fail.
        let abort = |reason: &'static str, unlock: bool| {
            if unlock {
                ndk_sys::AHardwareBuffer_unlock(buffer, std::ptr::null_mut());
            }
            ndk_sys::AHardwareBuffer_release(buffer);
            if slot.is_none() {
                (api.release)(control);
            }
            Err(PlatformError::Failed(reason.into()))
        };
        if let Step::Abort { reason, unlock } = after_lock(locked, address.is_null()) {
            return abort(reason, unlock);
        }
        let stride = described.stride as usize;
        let rows = described.height as usize;
        let total = stride * rows * 4;
        let bytes = std::slice::from_raw_parts_mut(address.cast::<u8>(), total);
        crate::window::copy_rows(
            rgba,
            width as usize,
            described.width as usize,
            stride,
            rows,
            |offset, row| {
                if let Some(target) = bytes.get_mut(offset..offset + row.len()) {
                    target.copy_from_slice(row);
                }
            },
        );
        ndk_sys::AHardwareBuffer_unlock(buffer, std::ptr::null_mut());
        let transaction = (api.transaction_create)();
        if let Step::Abort { reason, unlock } = after_transaction(transaction.is_null()) {
            return abort(reason, unlock);
        }
        (api.set_buffer)(transaction, control, buffer.cast(), -1);
        (api.set_visibility)(transaction, control, VISIBILITY_SHOW);
        (api.transaction_apply)(transaction);
        (api.transaction_delete)(transaction);
        // The transaction holds its own reference to the buffer it shows.
        if let Some(old) = slot.take() {
            ndk_sys::AHardwareBuffer_release(old.buffer);
        }
        *slot = Some(Overlay { control, buffer });
    }
    Ok(())
}

/// Removes the overlay: the window shows what the GPU draws again.
pub(crate) fn end() -> PlatformResult<()> {
    let Some(api) = api() else {
        return Ok(());
    };
    let mut slot = OVERLAY
        .lock()
        .map_err(|_| PlatformError::Failed("end_present_pixels: overlay lock".into()))?;
    if let Some(overlay) = slot.take() {
        // SAFETY: the objects this module created; detached from the window
        // in one transaction, then released.
        unsafe {
            let transaction = (api.transaction_create)();
            (api.reparent)(transaction, overlay.control, std::ptr::null_mut());
            (api.transaction_apply)(transaction);
            (api.transaction_delete)(transaction);
            (api.release)(overlay.control);
            ndk_sys::AHardwareBuffer_release(overlay.buffer);
        }
    }
    Ok(())
}
