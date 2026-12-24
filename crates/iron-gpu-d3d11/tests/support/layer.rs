//! What the debug layers of Direct3D say about the calls of the renderers.
//!
//! With `IRON_GRAPHICS_DEBUG=1` every device these tests open has the layer,
//! and a drawing fails on the first warning or error (run them with
//! `--test-threads=1`: the queues are shared). Without it only
//! `debug_layer.rs` asks for the layer.
//!
//! The layer of Direct3D 12 is read from its own queue, on the device under
//! wgpu: wgpu 30 does not hand its messages to `log`.
#![allow(unsafe_code)]

use iron_gpu_d3d11::{DebugSeverity, Gpu};
use windows::core::Interface;
use windows::Win32::Foundation::DBG_PRINTEXCEPTION_C;
use windows::Win32::Graphics::Direct3D12::{ID3D12InfoQueue, D3D12_MESSAGE};
use windows::Win32::Graphics::Dxgi::{
    DXGIGetDebugInterface1, IDXGIInfoQueue, DXGI_DEBUG_DXGI, DXGI_INFO_QUEUE_MESSAGE,
};
use windows::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
};

/// Whether every device of the tests has the layer.
pub fn asked() -> bool {
    std::env::var_os("IRON_GRAPHICS_DEBUG").is_some_and(|v| v != "0")
}

/// The warnings and errors of Direct3D 11 since the last call.
pub fn complaints(gpu: &Gpu) -> Vec<String> {
    let said = gpu.take_debug_messages().unwrap();
    said.into_iter()
        .filter(|m| m.severity >= DebugSeverity::Warning)
        .map(|m| m.to_string())
        .collect()
}

/// The warnings and errors since the last call about the swapchains of the whole
/// program: DXGI keeps them apart from those of the devices. `None` when
/// Windows has no layer.
pub fn of_swapchains() -> Option<Vec<String>> {
    // SAFETY: the interface returned is the one asked for.
    let queue: IDXGIInfoQueue = unsafe { DXGIGetDebugInterface1(0) }.ok()?;
    // SAFETY: a COM call on a live interface.
    let count = unsafe { queue.GetNumStoredMessages(DXGI_DEBUG_DXGI) };
    let said = (0..count).filter_map(|index| {
        let mut length = 0;
        // SAFETY: as in `Queue::message`.
        let (severity, id, text) = unsafe {
            let from = DXGI_DEBUG_DXGI;
            queue.GetMessage(from, index, None, &mut length).unwrap();
            let mut buffer = vec![0u64; length.div_ceil(8)];
            let place = buffer.as_mut_ptr().cast::<DXGI_INFO_QUEUE_MESSAGE>();
            queue
                .GetMessage(from, index, Some(place), &mut length)
                .unwrap();
            let head = place.read();
            let text = std::slice::from_raw_parts(head.pDescription, head.DescriptionByteLength);
            (
                head.Severity.0,
                head.ID,
                String::from_utf8_lossy(text).into_owned(),
            )
        };
        line("DXGI", severity, id, &text)
    });
    let said = said.collect();
    // SAFETY: a COM call on a live interface.
    unsafe { queue.ClearStoredMessages(DXGI_DEBUG_DXGI) };
    Some(said)
}

/// A warning or an error as a line. The three queues number the severities
/// alike.
fn line(api: &str, severity: i32, id: i32, text: &str) -> Option<String> {
    let severity = ["Corruption", "Error", "Warning"].get(severity as usize)?;
    let text = text.trim_end_matches('\0').trim();
    Some(format!("{api} {severity} #{id}: {text}"))
}

/// Warnings about what wgpu does inside and its API has no way to change, by
/// the number of the message (`D3D12_MESSAGE_ID`).
const OF_WGPU: [i32; 2] = [
    // A sampler that compares nothing says "always" in the field of the
    // comparison, which the system ignores. An app that sets the field gets a
    // sampler that compares.
    1361,
    // A texture is made without the color it will be cleared to, which would
    // only make the clear faster. wgpu keeps this one out of its log too.
    820,
];

/// Prints each error of Direct3D 12 as the layer finds it. The layer ends the
/// program at some of them (exit code 2173), before any test reads its queue.
pub fn print_errors() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: the handler lives as long as the program.
    ONCE.call_once(|| unsafe {
        // Before the one of wgpu, which keeps the messages for itself.
        AddVectoredExceptionHandler(1, Some(print_error));
    });
}

/// What a program writes for a debugger arrives as an exception.
unsafe extern "system" fn print_error(about: *mut EXCEPTION_POINTERS) -> i32 {
    // SAFETY: the system hands a valid record. One of this kind has the length
    // of the text, its final zero included, and where it is.
    let text = unsafe {
        let record = &*(*about).ExceptionRecord;
        if record.ExceptionCode != DBG_PRINTEXCEPTION_C || record.NumberParameters < 2 {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let [length, place, ..] = record.ExceptionInformation;
        std::slice::from_raw_parts(place as *const u8, length)
    };
    let text = String::from_utf8_lossy(text);
    if text.starts_with("D3D12 ERROR") || text.starts_with("D3D12 CORRUPTION") {
        eprintln!("{}", text.trim_end_matches(['\0', '\n']));
    }
    EXCEPTION_CONTINUE_SEARCH
}

/// Fails with what the layer said, a line for each.
pub fn none(complaints: &[String]) {
    assert!(
        complaints.is_empty(),
        "the debug layer found {}:\n{}",
        complaints.len(),
        complaints.join("\n")
    );
}

/// What the layer of Direct3D 12 says. The system has one device for each card
/// in a program, so this is about every wgpu device there: tests that need it
/// for themselves do not run at the same time.
pub struct Queue(ID3D12InfoQueue);

impl Queue {
    /// `None` when the device has no layer.
    pub fn of(device: &wgpu::Device) -> Option<Self> {
        // SAFETY: the device is only read, and outlives the borrow.
        let raw = unsafe { device.as_hal::<wgpu::hal::api::Dx12>() }.unwrap();
        let queue: ID3D12InfoQueue = raw.raw_device().cast().ok()?;
        // SAFETY: COM calls on a live interface.
        unsafe {
            // Whatever the system's settings leave out or cut short.
            queue.SetMessageCountLimit(u64::MAX).unwrap();
            queue.PushEmptyStorageFilter().unwrap();
        }
        Some(Self(queue))
    }

    /// The warnings and errors since the last call.
    pub fn complaints(&self) -> Vec<String> {
        // SAFETY: a COM call on a live interface.
        let count = unsafe { self.0.GetNumStoredMessages() };
        let said = (0..count).filter_map(|i| self.message(i)).collect();
        // SAFETY: as above.
        unsafe { self.0.ClearStoredMessages() };
        said
    }

    fn message(&self, index: u64) -> Option<String> {
        let mut length = 0;
        // SAFETY: without a buffer the call only says how many bytes the
        // message takes. The buffer is aligned for the struct and has that
        // length; after the second call it starts with the struct, whose
        // description points to as many bytes as it says, in the same buffer.
        let (severity, id, text) = unsafe {
            self.0.GetMessage(index, None, &mut length).unwrap();
            let mut buffer = vec![0u64; length.div_ceil(8)];
            let place = buffer.as_mut_ptr().cast::<D3D12_MESSAGE>();
            self.0.GetMessage(index, Some(place), &mut length).unwrap();
            let head = place.read();
            let text = std::slice::from_raw_parts(head.pDescription, head.DescriptionByteLength);
            let text = String::from_utf8_lossy(text).into_owned();
            (head.Severity.0, head.ID.0, text)
        };
        if OF_WGPU.contains(&id) {
            return None;
        }
        line("Direct3D 12", severity, id, &text)
    }
}
