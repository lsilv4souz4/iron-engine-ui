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

/// Floating-point surface with extended linear sRGB (EDR) when requested and
/// offered; otherwise, the usual preferred format. The UI shaders already write linear
/// light, so the UI does not change, and the app's Rgba16Float textures keep values above 1.0.
/// Comes from the earlier iOS port.
pub(super) fn choose_surface_format(
    cap: &wgpu::SurfaceCapabilities,
    requested: bool,
) -> (wgpu::TextureFormat, wgpu::SurfaceColorSpace) {
    let edr = requested
        && cap.format_capabilities.iter().any(|f| {
            f.format == wgpu::TextureFormat::Rgba16Float
                && f.color_spaces
                    .contains(wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR)
        });
    if edr {
        (
            wgpu::TextureFormat::Rgba16Float,
            wgpu::SurfaceColorSpace::ExtendedSrgbLinear,
        )
    } else {
        (
            cap.formats
                .first()
                .copied()
                .unwrap_or(wgpu::TextureFormat::Bgra8UnormSrgb),
            wgpu::SurfaceColorSpace::Auto,
        )
    }
}

/// The surface extent for a window of `width` x `height` pixels on
/// a device whose largest 2D texture is `max` pixels a side. A window larger
/// than that (4200 CSS px at a device pixel ratio of 2 is 8400 px against the
/// 8192 that WebGPU guarantees) made `configure` fail validation, which the
/// host takes as a GPU failure. Both sides are scaled by the same factor, so
/// the aspect ratio stays; the system stretches the smaller surface over the
/// window. Never below 1 px; a window that fits is returned as it is.
pub(super) fn fit_surface_extent(width: u32, height: u32, max: u32) -> (u32, u32) {
    let (width, height, max) = (width.max(1), height.max(1), max.max(1));
    if width <= max && height <= max {
        return (width, height);
    }
    let scale = f64::from(max) / f64::from(width.max(height));
    let side = |side: u32| ((f64::from(side) * scale).floor() as u32).clamp(1, max);
    (side(width), side(height))
}

/// Set once the process has warned about a window over the texture limit.
static SURFACE_CLAMP_WARNED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// [`fit_surface_extent`] for `device`'s limit; warns once when it clamps.
pub(super) fn surface_extent_for(device: &wgpu::Device, width: u32, height: u32) -> (u32, u32) {
    let max = device.limits().max_texture_dimension_2d;
    let fitted = fit_surface_extent(width, height, max);
    if fitted != (width.max(1), height.max(1))
        && !SURFACE_CLAMP_WARNED.swap(true, std::sync::atomic::Ordering::Relaxed)
    {
        log_warn!(
            "[iron-engine-ui] Window of {width}x{height} px is over the device's texture limit ({max} px a side); drawing at {}x{} and letting the system stretch it",
            fitted.0,
            fitted.1
        );
    }
    fitted
}

/// The window surface can be configured to take copies (`COPY_DST`).
/// In the browser, wgpu 30 reports only `RENDER_ATTACHMENT` for the canvas
/// ("statically set ... for now", `backend/webgpu.rs`), but WebGPU lets a
/// canvas be configured with any texture usage and wgpu hands the requested
/// usage to the browser as it is, so it is asked for there.
pub(super) fn takes_copies(caps: &wgpu::SurfaceCapabilities) -> bool {
    caps.usages.contains(wgpu::TextureUsages::COPY_DST) || cfg!(target_arch = "wasm32")
}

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
    use std::sync::Mutex;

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

/// Pure choices: these run on the web too.
#[cfg(test)]
mod choice_tests {
    use super::*;

    #[test]
    fn a_window_over_the_texture_limit_is_fitted_keeping_its_shape() {
        // 4200 CSS px at a ratio of 2, against the 8192 of WebGPU.
        assert_eq!(fit_surface_extent(8400, 240, 8192), (8192, 234));
        assert_eq!(fit_surface_extent(8400, 4200, 8192), (8192, 4096));
        assert_eq!(fit_surface_extent(240, 9000, 8192), (218, 8192));
        // A window that fits is untouched, even exactly at the limit.
        assert_eq!(fit_surface_extent(1920, 1080, 8192), (1920, 1080));
        assert_eq!(fit_surface_extent(8192, 8192, 8192), (8192, 8192));
        // Never an empty surface, and never over the limit.
        assert_eq!(fit_surface_extent(0, 0, 8192), (1, 1));
        assert_eq!(fit_surface_extent(100_000, 1, 8192), (8192, 1));
        for (w, h) in [(8193, 8193), (u32::MAX, u32::MAX), (16_384, 3)] {
            let (fw, fh) = fit_surface_extent(w, h, 8192);
            assert!((1..=8192).contains(&fw) && (1..=8192).contains(&fh));
        }
    }

    fn capabilities(
        format: wgpu::TextureFormat,
        spaces: wgpu::SurfaceColorSpaces,
    ) -> wgpu::SurfaceCapabilities {
        wgpu::SurfaceCapabilities {
            formats: vec![wgpu::TextureFormat::Bgra8UnormSrgb],
            format_capabilities: vec![wgpu::SurfaceFormatCapabilities {
                format,
                color_spaces: spaces,
            }],
            present_modes: vec![],
            alpha_modes: vec![wgpu::CompositeAlphaMode::Opaque],
            usages: wgpu::TextureUsages::RENDER_ATTACHMENT,
        }
    }

    #[test]
    fn edr_off_keeps_the_preferred_sdr_format() {
        let cap = capabilities(
            wgpu::TextureFormat::Rgba16Float,
            wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR,
        );
        assert_eq!(
            choose_surface_format(&cap, false),
            (
                wgpu::TextureFormat::Bgra8UnormSrgb,
                wgpu::SurfaceColorSpace::Auto
            )
        );
    }

    #[test]
    fn edr_on_picks_the_float_extended_linear_surface() {
        let cap = capabilities(
            wgpu::TextureFormat::Rgba16Float,
            wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR,
        );
        assert_eq!(
            choose_surface_format(&cap, true),
            (
                wgpu::TextureFormat::Rgba16Float,
                wgpu::SurfaceColorSpace::ExtendedSrgbLinear
            )
        );
    }

    #[test]
    fn edr_on_falls_back_without_float_or_the_color_space() {
        for cap in [
            capabilities(
                wgpu::TextureFormat::Rgba16Float,
                wgpu::SurfaceColorSpaces::empty(),
            ),
            capabilities(
                wgpu::TextureFormat::Bgra8UnormSrgb,
                wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR,
            ),
        ] {
            assert_eq!(
                choose_surface_format(&cap, true),
                (
                    wgpu::TextureFormat::Bgra8UnormSrgb,
                    wgpu::SurfaceColorSpace::Auto
                )
            );
        }
    }
}
