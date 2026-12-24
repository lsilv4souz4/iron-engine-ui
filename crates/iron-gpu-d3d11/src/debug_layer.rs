//! The debug layer of Direct3D 11: the system checks every call and keeps what
//! it finds in a queue. Only [`Gpu::with_debug_layer`] asks for it.
#![allow(unsafe_code)]

use windows::core::{Interface, OutRef, Ref};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_NULL;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::DXGI_ERROR_SDK_COMPONENT_MISSING;

use crate::device::{create_device_function, open_card, Gpu};
use crate::{DebugMessage, DebugSeverity, Error};

/// Whether this system has the layer: a device that draws nothing is asked for
/// with it.
fn available() -> Result<bool, Error> {
    let create = create_device_function()?.ok_or("no D3D11CreateDevice")?;
    // SAFETY: the signature is the documented one; no level and no result is
    // asked for, which the call allows.
    let answer = unsafe {
        create(
            Ref::default(),
            D3D_DRIVER_TYPE_NULL,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_DEBUG.0,
            std::ptr::null(),
            0,
            D3D11_SDK_VERSION,
            OutRef::default(),
            std::ptr::null_mut(),
            OutRef::default(),
        )
    };
    if answer == DXGI_ERROR_SDK_COMPONENT_MISSING {
        return Ok(false);
    }
    answer.ok()?;
    Ok(true)
}

impl Gpu {
    /// Like [`new`](Self::new), with the debug layer of Direct3D 11 checking
    /// every call; [`take_debug_messages`](Self::take_debug_messages) gives
    /// what it finds. For tests and for looking into a defect: the checks
    /// take time. `None` when Windows has no layer: it comes with the
    /// optional feature "Graphics Tools".
    pub fn with_debug_layer() -> Result<Option<Self>, Error> {
        if !available()? {
            return Ok(None);
        }
        let opened = open_card(D3D11_CREATE_DEVICE_DEBUG)?;
        let queue: ID3D11InfoQueue = opened.0.cast()?;
        // SAFETY: COM calls on a live interface.
        unsafe {
            // Whatever the system's settings leave out or cut short.
            queue.SetMessageCountLimit(u64::MAX)?;
            queue.PushEmptyStorageFilter()?;
        }
        Self::on(opened).map(Some)
    }

    /// What the debug layer said since the last call, oldest first; always
    /// empty without the layer. What concerns the swapchains is not here: DXGI
    /// keeps it for the whole program, in its own `IDXGIInfoQueue`.
    pub fn take_debug_messages(&self) -> Result<Vec<DebugMessage>, Error> {
        let Ok(queue) = self.device.cast::<ID3D11InfoQueue>() else {
            return Ok(Vec::new());
        };
        // SAFETY: a COM call on a live interface.
        let count = unsafe { queue.GetNumStoredMessages() };
        let messages = (0..count).map(|index| message(&queue, index)).collect();
        // SAFETY: as above.
        unsafe { queue.ClearStoredMessages() };
        messages
    }
}

fn message(queue: &ID3D11InfoQueue, index: u64) -> Result<DebugMessage, Error> {
    let mut length = 0;
    // SAFETY: a COM call on a live interface; without a buffer it only says
    // how many bytes the message takes.
    unsafe { queue.GetMessage(index, None, &mut length)? };
    // Words of 8 bytes: the message starts with a struct that holds a pointer.
    let mut buffer = vec![0u64; length.div_ceil(8)];
    let place = buffer.as_mut_ptr().cast::<D3D11_MESSAGE>();
    // SAFETY: the buffer is aligned for the struct and has the length asked
    // for. After the call it starts with the struct, whose description points
    // to as many bytes as it says, inside the same buffer.
    let (head, text) = unsafe {
        queue.GetMessage(index, Some(place), &mut length)?;
        let head = place.read();
        let text = match head.pDescription.is_null() {
            true => &[][..],
            false => std::slice::from_raw_parts(head.pDescription, head.DescriptionByteLength),
        };
        (head, text)
    };
    let text = String::from_utf8_lossy(text);
    Ok(DebugMessage {
        severity: match head.Severity {
            D3D11_MESSAGE_SEVERITY_CORRUPTION => DebugSeverity::Corruption,
            D3D11_MESSAGE_SEVERITY_ERROR => DebugSeverity::Error,
            D3D11_MESSAGE_SEVERITY_WARNING => DebugSeverity::Warning,
            _ => DebugSeverity::Info,
        },
        id: head.ID.0,
        text: text.trim_end_matches('\0').to_owned(),
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::device::Surface;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R16G16B16A16_FLOAT;

    fn serious(gpu: &Gpu) -> Vec<(DebugSeverity, i32)> {
        let said = gpu.take_debug_messages().expect("the messages");
        said.into_iter()
            .filter(|m| m.severity > DebugSeverity::Info)
            .map(|m| (m.severity, m.id))
            .collect()
    }

    #[test]
    fn misuse_is_reported_once_and_only_with_the_layer() {
        let Some(gpu) = Gpu::with_debug_layer().expect("a device") else {
            println!("SKIPPED (no debug layer)");
            return;
        };
        assert_eq!(serious(&gpu), [], "making the pipelines");
        // The same texture read and drawn to.
        let format = DXGI_FORMAT_R16G16B16A16_FLOAT;
        let surface = Surface::new(&gpu.device, [8, 8], format).expect("a surface");
        gpu.set_textures(0, &[Some(surface.view())], false);
        gpu.bind(surface.output(), false);
        let said = serious(&gpu);
        let hazard = D3D11_MESSAGE_ID_DEVICE_OMSETRENDERTARGETS_HAZARD.0;
        assert!(said.contains(&(DebugSeverity::Warning, hazard)), "{said:?}");
        assert_eq!(serious(&gpu), [], "taken by the call before");
        // A buffer without a size.
        let mut buffer = None;
        let desc = D3D11_BUFFER_DESC::default();
        // SAFETY: COM call on a live interface; both pointers outlive it.
        let made = unsafe { gpu.device.CreateBuffer(&desc, None, Some(&mut buffer)) };
        assert!(made.is_err());
        let said = serious(&gpu);
        assert!(said.iter().any(|m| m.0 == DebugSeverity::Error), "{said:?}");

        let plain = Gpu::new().expect("a device");
        let surface = Surface::new(&plain.device, [8, 8], format).expect("a surface");
        plain.set_textures(0, &[Some(surface.view())], false);
        plain.bind(surface.output(), false);
        assert_eq!(plain.take_debug_messages(), Ok(Vec::new()));
    }
}
