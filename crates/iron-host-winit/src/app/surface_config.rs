//! Every surface configure of the host goes through [`configure_surface`].
//!
//! wgpu-core waits for the queue to go idle before it configures a surface,
//! and gives up with a validation error (`GpuWaitTimeout`) when the queue is
//! not empty after the wait. That only happens when another thread submits
//! at the same time: an app rendering on the shared device from a worker
//! (the Movie Maker preview compositor) while the window goes fullscreen.
//! Uncaptured, that error reached the device's error handler and discarded
//! the whole GPU generation, for a configure that only had to be tried again.
//!
//! So the configure runs inside a validation error scope. Scopes are per
//! thread in wgpu, so only the host's own configure errors are caught; a
//! validation error of the app's thread still reaches GPU recovery. A failed
//! configure is tried again a few times; when it still fails, the surface
//! keeps its previous configuration, and the frame refuses an image that
//! does not match the configuration ([`surface_matches`]) and configures it
//! again before drawing, so a frame is never drawn at a size or usage the
//! surface image does not have.

use super::*;

/// Configure attempts in a row: the race with another thread's submission
/// is short, a second attempt finds the queue idle.
const ATTEMPTS: u32 = 3;

/// Configures `surface` with `config`, catching the configure's own
/// validation errors (see the module docs). `Err` holds the last message,
/// already logged; the surface then keeps its previous configuration.
pub(super) fn configure_surface(
    device: &wgpu::Device,
    surface: &wgpu::Surface<'_>,
    config: &wgpu::SurfaceConfiguration,
) -> Result<(), String> {
    let result = retry_scoped(device, ATTEMPTS, || surface.configure(device, config));
    if let Err(message) = &result {
        log_warn!(
            "[iron-engine-ui] Surface configure {}x{} failed {ATTEMPTS} times: {message}",
            config.width,
            config.height
        );
    }
    result
}

/// Runs `op` inside a validation error scope of this thread, up to
/// `attempts` times, until it raises no validation error.
fn retry_scoped(device: &wgpu::Device, attempts: u32, mut op: impl FnMut()) -> Result<(), String> {
    let mut last = String::from("no attempt");
    for _ in 0..attempts.max(1) {
        match validation_error_of(device, &mut op) {
            None => return Ok(()),
            Some(message) => last = message,
        }
    }
    Err(last)
}

/// The validation error `op` raised on this thread, if any. wgpu-core
/// validates synchronously, so the scope resolves on the first poll; a
/// still-pending scope (browser WebGPU) counts as no error.
fn validation_error_of(device: &wgpu::Device, op: &mut impl FnMut()) -> Option<String> {
    use std::future::Future;
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    op();
    let mut future = Box::pin(scope.pop());
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match future.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(Some(error)) => Some(error.to_string()),
        _ => None,
    }
}

/// The acquired surface image is what `config` describes: its size, format
/// and every usage the frame relies on (copies of partial repaint, frame
/// capture). False after a configure that failed, or one that happened
/// between taking the image and drawing it.
pub(super) fn surface_matches(
    texture: &wgpu::Texture,
    config: &wgpu::SurfaceConfiguration,
) -> bool {
    texture.width() == config.width
        && texture.height() == config.height
        && texture.format() == config.format
        && texture.usage().contains(config.usage)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn device() -> Result<wgpu::Device, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter =
            iron_engine_runtime::conductor::block_on(instance.request_adapter(&Default::default()))
                .map_err(|e| e.to_string())?;
        let (device, _queue) =
            iron_engine_runtime::conductor::block_on(adapter.request_device(&Default::default()))
                .map_err(|e| e.to_string())?;
        Ok(device)
    }

    /// Every error that reached the device's handler (GPU recovery's door).
    fn uncaptured(device: &wgpu::Device) -> Arc<Mutex<Vec<String>>> {
        let errors = Arc::new(Mutex::new(Vec::new()));
        let sink = errors.clone();
        device.on_uncaptured_error(Arc::new(move |e| {
            sink.lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(e.to_string());
        }));
        errors
    }

    fn texture(device: &wgpu::Device, size: [u32; 2], usage: wgpu::TextureUsages) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("surface stand-in"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage,
            view_formats: &[],
        })
    }

    /// A validation error, as `GpuWaitTimeout` is: a zero-sized texture.
    fn invalid(device: &wgpu::Device) {
        let _ = texture(device, [0, 4], wgpu::TextureUsages::RENDER_ATTACHMENT);
    }

    fn count(errors: &Mutex<Vec<String>>) -> usize {
        errors.lock().unwrap_or_else(|p| p.into_inner()).len()
    }

    /// A configure that fails once (the race with another thread's
    /// submission) is tried again and succeeds: nothing reaches GPU
    /// recovery, so the generation lives on.
    #[test]
    fn a_passing_configure_error_is_retried_and_never_reaches_recovery() -> Result<(), String> {
        let device = device()?;
        let errors = uncaptured(&device);
        let mut calls = 0;
        retry_scoped(&device, ATTEMPTS, || {
            calls += 1;
            if calls == 1 {
                invalid(&device);
            }
        })?;
        assert_eq!(calls, 2);
        assert_eq!(count(&errors), 0, "{:?}", errors.lock());
        Ok(())
    }

    /// One that keeps failing stops after the bounded attempts with the
    /// message, still without discarding the generation.
    #[test]
    fn a_configure_that_keeps_failing_stops_with_its_message() -> Result<(), String> {
        let device = device()?;
        let errors = uncaptured(&device);
        let mut calls = 0;
        let result = retry_scoped(&device, ATTEMPTS, || {
            calls += 1;
            invalid(&device);
        });
        assert_eq!(calls, ATTEMPTS);
        let message = result.err().ok_or("must fail")?;
        assert!(!message.is_empty());
        assert_eq!(count(&errors), 0);
        Ok(())
    }

    /// The scope is the host thread's own: a validation error raised by the
    /// app on another thread during the configure still reaches recovery.
    #[test]
    fn an_error_of_another_thread_is_not_hidden() -> Result<(), String> {
        let device = device()?;
        let errors = uncaptured(&device);
        retry_scoped(&device, ATTEMPTS, || {
            let app = device.clone();
            let _ = std::thread::spawn(move || invalid(&app)).join();
        })?;
        assert_eq!(count(&errors), 1, "{:?}", errors.lock());
        Ok(())
    }

    /// The frame draws only on an image the configuration describes.
    #[test]
    fn an_image_that_does_not_match_the_configuration_is_refused() -> Result<(), String> {
        let device = device()?;
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let image = texture(&device, [800, 600], usage);
        let mut config = wgpu::SurfaceConfiguration {
            usage,
            format: wgpu::TextureFormat::Bgra8Unorm,
            width: 800,
            height: 600,
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        assert!(surface_matches(&image, &config));
        config.width = 1920;
        config.height = 1080;
        assert!(!surface_matches(&image, &config), "fullscreen size");
        config.width = 800;
        config.height = 600;
        config.usage |= wgpu::TextureUsages::COPY_DST;
        assert!(!surface_matches(&image, &config), "partial repaint copies");
        config.usage = usage;
        config.format = wgpu::TextureFormat::Rgba16Float;
        assert!(!surface_matches(&image, &config), "format");
        Ok(())
    }

    /// No configure of the host bypasses [`configure_surface`]: the class
    /// (a configure error discarding the GPU generation) cannot come back
    /// through a new call site.
    #[test]
    fn every_host_configure_goes_through_configure_surface() -> Result<(), String> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![root];
        let mut offenders = Vec::new();
        let mut scanned = 0;
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
                let path = entry.map_err(|e| e.to_string())?.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().is_none_or(|e| e != "rs")
                    || path.file_name().is_some_and(|n| n == "surface_config.rs")
                {
                    continue;
                }
                scanned += 1;
                let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                for (n, line) in text.lines().enumerate() {
                    let code = line.split("//").next().unwrap_or("");
                    if code.contains("surface.configure(") {
                        offenders.push(format!("{}:{}", path.display(), n + 1));
                    }
                }
            }
        }
        assert!(scanned > 20, "the scan must see the host sources");
        assert!(
            offenders.is_empty(),
            "configure outside configure_surface: {offenders:?}"
        );
        Ok(())
    }
}
