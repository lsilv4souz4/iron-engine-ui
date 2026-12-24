//! The MSIX written in Rust is read by the Windows SDK's own
//! packaging tool, without installing anything. `makeappx unpack` checks
//! the ZIP, the content types and every block hash of the block map;
//! `makeappx pack` of the unpacked folder checks the manifest against the
//! schema. Skipped (with a message) when the SDK is not installed.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use iron_export::msix::{Capability, MsixBuilder, MsixLogos};
use std::path::{Path, PathBuf};
use std::process::Command;

fn makeappx() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("IRON_MAKEAPPX") {
        return Some(PathBuf::from(p));
    }
    let bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(bin)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join("x64").join("makeappx.exe").is_file())
        .collect();
    versions.sort();
    versions.pop().map(|v| v.join("x64").join("makeappx.exe"))
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("iron-export-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs makeappx; `(success, output)`.
fn run(tool: &Path, args: &[&std::ffi::OsStr]) -> (bool, String) {
    let out = Command::new(tool).args(args).output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

fn unpack(tool: &Path, msix: &Path, out: &Path) -> (bool, String) {
    run(
        tool,
        &[
            "unpack".as_ref(),
            "/p".as_ref(),
            msix.as_os_str(),
            "/d".as_ref(),
            out.as_os_str(),
            "/o".as_ref(),
            "/v".as_ref(),
        ],
    )
}

/// Unpacks, compares every payload file, then re-packs the folder (which
/// validates the manifest schema).
fn check(tool: &Path, name: &str, package: &[u8], payload: &[(&str, &[u8])]) {
    let dir = scratch(name);
    let msix = dir.join(format!("{name}.msix"));
    std::fs::write(&msix, package).unwrap();
    let out = dir.join("unpacked");
    let (ok, text) = unpack(tool, &msix, &out);
    println!("--- makeappx unpack {name}.msix ---\n{text}");
    assert!(ok, "makeappx unpack refused the package:\n{text}");
    assert!(text.contains("Package extraction succeeded."), "{text}");
    for (path, bytes) in payload {
        let got = std::fs::read(out.join(path)).unwrap();
        assert!(got == *bytes, "{path} differs after unpacking");
    }
    for footprint in ["AppxBlockMap.xml", "[Content_Types].xml"] {
        let _ = std::fs::remove_file(out.join(footprint));
    }
    let repacked = dir.join("repacked.msix");
    let (ok, text) = run(
        tool,
        &[
            "pack".as_ref(),
            "/d".as_ref(),
            out.as_os_str(),
            "/p".as_ref(),
            repacked.as_os_str(),
            "/o".as_ref(),
        ],
    );
    println!("--- makeappx pack (manifest schema) ---\n{text}");
    assert!(ok && text.contains("Package creation succeeded."), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

fn logos() -> MsixLogos {
    let icon =
        std::fs::read(workspace().join("examples/iron-gallery/assets/iron-gallery.png")).unwrap();
    MsixLogos::from_icon(&icon).unwrap()
}

/// Pseudo-random bytes that do not compress (stored blocks).
fn noise(n: usize) -> Vec<u8> {
    let mut x = 0x2545_f491_4f6c_dd1du64;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

fn synthetic() -> (MsixBuilder, Vec<(&'static str, Vec<u8>)>) {
    let exe: Vec<u8> = (0..300_000u32)
        .flat_map(|i| (i % 251).to_le_bytes())
        .collect();
    let payload = vec![
        ("bin/app.exe", exe),
        ("data/noise.bin", noise(200_000)),
        ("data/empty.txt", Vec::new()),
        ("LICENSE", b"MIT OR Apache-2.0".to_vec()),
        ("data/exact.bin", vec![7u8; 65_536]),
    ];
    let mut b = MsixBuilder::new(
        "IronEngineUI.ExportTest",
        "CN=Iron Engine UI Test, O=Iron, C=BR",
        "1.2.3.0",
    )
    .display_name("Export test")
    .publisher_display_name("Iron Engine UI")
    .description("test package")
    .executable("bin/app.exe")
    .background_color("#102030")
    .capability(Capability::InternetClient)
    .logos(logos());
    for (path, bytes) in &payload {
        b = b.file(*path, bytes.clone());
    }
    (b, payload)
}

#[test]
fn makeappx_unpacks_and_repacks_a_synthetic_package() {
    let Some(tool) = makeappx() else {
        eprintln!("SKIPPED (no Windows SDK): makeappx.exe was not found");
        return;
    };
    let (builder, payload) = synthetic();
    let package = builder.build().unwrap();
    let files: Vec<(&str, &[u8])> = payload.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    check(&tool, "synthetic", &package, &files);
}

/// The check is real: one changed byte of a stored payload file makes
/// makeappx refuse the package, on the block hash.
#[test]
fn makeappx_refuses_a_package_with_one_changed_byte() {
    let Some(tool) = makeappx() else {
        eprintln!("SKIPPED (no Windows SDK): makeappx.exe was not found");
        return;
    };
    let (builder, _) = synthetic();
    let mut package = builder.build().unwrap();
    // Stored noise: find a run of it in the archive and flip one byte.
    let needle = &noise(200_000)[100_000..100_064];
    let at = package
        .windows(needle.len())
        .position(|w| w == needle)
        .expect("noise is stored as is");
    package[at + 10] ^= 0x01;
    let dir = scratch("tampered");
    let msix = dir.join("tampered.msix");
    std::fs::write(&msix, &package).unwrap();
    let (ok, text) = unpack(&tool, &msix, &dir.join("out"));
    println!("--- makeappx unpack tampered.msix ---\n{text}");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!ok, "a changed byte must be refused:\n{text}");
    assert!(
        text.contains("hash value of the block doesn't match"),
        "refused by the block map check:\n{text}"
    );
}

/// The gallery's release build, when it is there (`cargo build --release
/// -p iron-gallery`).
#[test]
fn makeappx_unpacks_the_gallery_package() {
    let Some(tool) = makeappx() else {
        eprintln!("SKIPPED (no Windows SDK): makeappx.exe was not found");
        return;
    };
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| workspace().join("target"), PathBuf::from);
    let exe_path = target.join("release").join("iron-gallery.exe");
    let Ok(exe) = std::fs::read(&exe_path) else {
        eprintln!(
            "SKIPPED (gallery not built): {} does not exist",
            exe_path.display()
        );
        return;
    };
    let package = MsixBuilder::new(
        "IronEngineUI.IronGallery",
        "CN=Iron Engine UI Test",
        "0.1.0.0",
    )
    .display_name("Iron Gallery")
    .publisher_display_name("Iron Engine UI")
    .description("Iron Engine UI component gallery")
    .executable("iron-gallery.exe")
    .file("iron-gallery.exe", exe.clone())
    .logos(logos())
    .build()
    .unwrap();
    println!(
        "gallery MSIX: {} bytes from a {} byte exe",
        package.len(),
        exe.len()
    );
    check(&tool, "gallery", &package, &[("iron-gallery.exe", &exe)]);
}
