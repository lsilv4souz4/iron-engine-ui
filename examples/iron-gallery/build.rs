//! Embeds `assets/iron-gallery.ico` in the gallery executable on Windows (MSVC),
//! so Explorer, the desktop and taskbar pinning show the icon. No dependencies:
//! it uses the `rc.exe` resource compiler of the Windows SDK and passes the
//! `.res` to the linker for the binary only. Without the SDK, or on another
//! system, the build goes on without an embedded icon and warns once.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/iron-gallery.ico");
    println!("cargo:rerun-if-env-changed=IRON_RC");

    let system = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if system != "windows" || target_env != "msvc" {
        return;
    }
    // The main thread runs the event loop and every layout and paint. Windows
    // gives it 1 MB of stack, while Linux and macOS give 8 MB; the debug
    // build (larger frames, no inlining) overflowed 1 MB on startup. Reserve
    // the same 8 MB here.
    println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    let (Ok(manifest_dir), Ok(out_dir)) = (env::var("CARGO_MANIFEST_DIR"), env::var("OUT_DIR"))
    else {
        return;
    };
    let icon = Path::new(&manifest_dir)
        .join("assets")
        .join("iron-gallery.ico");
    if !icon.is_file() {
        println!("cargo:warning=icon not found: {}", icon.display());
        return;
    }
    let Some(rc) = find_rc() else {
        println!(
            "cargo:warning=rc.exe (Windows SDK) not found: the executable has no embedded icon. Set IRON_RC to the path of rc.exe to use another."
        );
        return;
    };

    let out = PathBuf::from(out_dir);
    let script = out.join("iron-gallery.rc");
    let resource = out.join("iron-gallery.res");
    // Forward slashes: rc.exe takes them and nothing needs escaping.
    let icon_path = icon.display().to_string().replace('\\', "/");
    if let Err(error) = std::fs::write(&script, format!("1 ICON \"{icon_path}\"\n")) {
        println!("cargo:warning=could not write the resource script: {error}");
        return;
    }
    let status = Command::new(&rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&resource)
        .arg(&script)
        .status();
    match status {
        Ok(status) if status.success() && resource.is_file() => {
            println!("cargo:rustc-link-arg-bins={}", resource.display());
        }
        Ok(status) => println!("cargo:warning=rc.exe failed ({status}); executable without icon"),
        Err(error) => {
            println!("cargo:warning=rc.exe did not run ({error}); executable without icon")
        }
    }
}

/// `IRON_RC`, then `rc.exe` on PATH, then the newest Windows SDK version.
fn find_rc() -> Option<PathBuf> {
    if let Some(path) = env::var_os("IRON_RC").map(PathBuf::from) {
        return path.is_file().then_some(path);
    }
    if let Some(path) = env::var_os("PATH")
        .into_iter()
        .flat_map(|paths| env::split_paths(&paths).collect::<Vec<_>>())
        .map(|dir| dir.join("rc.exe"))
        .find(|path| path.is_file())
    {
        return Some(path);
    }
    let arch = match env::var("CARGO_CFG_TARGET_ARCH")
        .unwrap_or_default()
        .as_str()
    {
        "x86" => "x86",
        "aarch64" => "arm64",
        _ => "x64",
    };
    let roots = [
        env::var_os("ProgramFiles(x86)").map(PathBuf::from),
        env::var_os("ProgramFiles").map(PathBuf::from),
    ];
    let mut candidates: Vec<PathBuf> = roots
        .into_iter()
        .flatten()
        .map(|root| root.join("Windows Kits").join("10").join("bin"))
        .filter_map(|bin| std::fs::read_dir(bin).ok())
        .flat_map(|entries| entries.flatten().map(|entry| entry.path()))
        .map(|version| version.join(arch).join("rc.exe"))
        .filter(|path| path.is_file())
        .collect();
    // Version folders like 10.0.26100.0: the largest in lexicographic order
    // by numeric component is the newest.
    candidates.sort_by_key(|path| {
        path.parent()
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .map(|name| {
                name.to_string_lossy()
                    .split('.')
                    .map(|part| part.parse::<u32>().unwrap_or(0))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    });
    candidates.pop()
}
