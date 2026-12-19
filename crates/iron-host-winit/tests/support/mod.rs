//! Runs a test that opens real windows once with each graphics API.

use iron_host_winit::GraphicsApi;

const CHOICE: &str = "IRON_GRAPHICS_API";

// Declared here: only the per-platform crates may depend on a system one.
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> isize;
}

/// Without a choice, runs this program again with each API, and with an empty
/// choice (the host's own), at the same time; with one, `test`.
pub fn with_each_api(
    test: impl FnOnce() -> Result<(), Box<dyn std::error::Error>>,
) -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var_os(CHOICE).is_some() {
        return test();
    }
    let program = std::env::current_exe()?;
    let run = |api: &str| {
        std::process::Command::new(&program)
            .env(CHOICE, api)
            .spawn()
    };
    let mut runs = [
        ("wgpu", run("wgpu")?),
        ("d3d11", run("d3d11")?),
        ("the automatic choice", run("")?),
    ];
    let ended = runs.each_mut().map(|(api, run)| (*api, run.wait()));
    for (api, status) in ended {
        if !status?.success() {
            return Err(format!("failed with {api}").into());
        }
    }
    Ok(())
}

/// The API in use is the one asked for, and the libraries of the other one
/// were never loaded. With no choice, an app that declares nothing gets
/// Direct3D 11, and so does every choice in a build without wgpu.
pub fn only_the_chosen_is_loaded(used: GraphicsApi) -> Result<(), String> {
    let wanted = match std::env::var(CHOICE).as_deref() {
        Ok("wgpu") if cfg!(feature = "wgpu") => GraphicsApi::Wgpu,
        _ => GraphicsApi::Direct3d11,
    };
    let loaded = |name: &str| {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: a nul-terminated name that outlives the call.
        unsafe { GetModuleHandleW(name.as_ptr()) != 0 }
    };
    let other: &[&str] = match wanted {
        GraphicsApi::Direct3d11 => &[
            "d3d12.dll",
            "d3d12core.dll",
            "vulkan-1.dll",
            "opengl32.dll",
        ],
        GraphicsApi::Wgpu => &["d3d11.dll", "opengl32.dll"],
    };
    let extra: Vec<_> = other.iter().filter(|name| loaded(name)).collect();
    if used != wanted || !extra.is_empty() {
        return Err(format!(
            "{used:?} in use, {wanted:?} asked for; also loaded: {extra:?}"
        ));
    }
    if wanted == GraphicsApi::Direct3d11 && !loaded("d3d11.dll") {
        return Err("d3d11.dll is not loaded".to_owned());
    }
    Ok(())
}
