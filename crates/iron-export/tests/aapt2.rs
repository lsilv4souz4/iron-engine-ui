//! The App Bundle's base module, written in Rust, is read by the
//! Android SDK's aapt2 (bundletool is not required): the module
//! as a proto APK is converted to a binary APK with `aapt2 convert`, and
//! `aapt2 dump badging` must show the package, the version, the label, the
//! launchable `NativeActivity` and the native ABIs. When an emulator or
//! device is already attached (`adb devices`), the APK is also aligned,
//! signed with the debug key as tools/package-gallery-android.sh does,
//! installed and found with `pm path`; no emulator is ever started here.
//! Skipped (with a message) when the SDK tools are missing.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use iron_export::aab::{AabBuilder, AndroidAbi};
use iron_export::image::square_png;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Sdk {
    build_tools: PathBuf,
    adb: PathBuf,
}

fn sdk() -> Option<Sdk> {
    let root = std::env::var_os("ANDROID_HOME")
        .or_else(|| std::env::var_os("ANDROID_SDK_ROOT"))
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("Android").join("Sdk"))
        })?;
    let mut versions: Vec<PathBuf> = std::fs::read_dir(root.join("build-tools"))
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join(exe("aapt2")).is_file())
        .collect();
    versions.sort();
    Some(Sdk {
        build_tools: versions.pop()?,
        adb: root.join("platform-tools").join(exe("adb")),
    })
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    }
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

fn run(tool: &Path, args: &[&std::ffi::OsStr]) -> (bool, String) {
    let out = Command::new(tool).args(args).output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

/// Converts the proto APK and returns the binary APK path and the badging.
fn convert_and_badge(sdk: &Sdk, dir: &Path, proto_apk: &[u8]) -> (PathBuf, String) {
    let aapt2 = sdk.build_tools.join(exe("aapt2"));
    let proto = dir.join("proto.apk");
    std::fs::write(&proto, proto_apk).unwrap();
    let (ok, text) = run(
        &aapt2,
        &[
            "dump".as_ref(),
            "xmltree".as_ref(),
            "--file".as_ref(),
            "AndroidManifest.xml".as_ref(),
            proto.as_os_str(),
        ],
    );
    println!("--- aapt2 dump xmltree (proto manifest) ---\n{text}");
    assert!(ok, "{text}");
    let binary = dir.join("binary.apk");
    let (ok, text) = run(
        &aapt2,
        &[
            "convert".as_ref(),
            "--output-format".as_ref(),
            "binary".as_ref(),
            "-o".as_ref(),
            binary.as_os_str(),
            proto.as_os_str(),
        ],
    );
    println!("--- aapt2 convert --output-format binary ---\n{text}");
    assert!(ok, "aapt2 convert refused the module:\n{text}");
    let (ok, badging) = run(
        &aapt2,
        &["dump".as_ref(), "badging".as_ref(), binary.as_os_str()],
    );
    println!("--- aapt2 dump badging ---\n{badging}");
    assert!(ok, "{badging}");
    (binary, badging)
}

/// An ELF header is all aapt2 needs of a library (it lists `lib/` folders).
const FAKE_ELF: &[u8] = b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0";

#[test]
fn aapt2_converts_the_module_and_reads_its_badging() {
    let Some(sdk) = sdk() else {
        eprintln!("SKIPPED (no Android SDK build-tools): aapt2 was not found");
        return;
    };
    let icon =
        std::fs::read(workspace().join("examples/iron-gallery/assets/iron-gallery.png")).unwrap();
    let builder = AabBuilder::new("com.example.exporttest", 7, "1.2.3")
        .label("Export Test")
        .icon(square_png(&icon, 192).unwrap())
        .debuggable(true)
        .permission("android.permission.INTERNET")
        .native_library(AndroidAbi::Arm64V8a, "libexport_test.so", FAKE_ELF.to_vec())
        .native_library(AndroidAbi::X86_64, "libexport_test.so", FAKE_ELF.to_vec())
        .asset("scripts/a.json", b"{}".to_vec());
    let dir = scratch("aapt2");
    let (_, badging) = convert_and_badge(&sdk, &dir, &builder.build_proto_apk().unwrap());
    let _ = std::fs::remove_dir_all(&dir);
    for expected in [
        "package: name='com.example.exporttest' versionCode='7' versionName='1.2.3'",
        "minSdkVersion:'26'",
        "targetSdkVersion:'35'",
        "uses-permission: name='android.permission.INTERNET'",
        "application-label:'Export Test'",
        "application-debuggable",
        "launchable-activity: name='android.app.NativeActivity'",
        "native-code: 'arm64-v8a' 'x86_64'",
    ] {
        assert!(
            badging.contains(expected),
            "badging lacks {expected:?}:\n{badging}"
        );
    }
    assert!(
        badging.contains("icon='res/mipmap/ic_launcher.png'"),
        "{badging}"
    );
}

/// The gallery's Android library when it is built, and, with an attached
/// emulator, the install.
#[test]
fn aapt2_reads_the_gallery_module_and_an_attached_emulator_installs_it() {
    let Some(sdk) = sdk() else {
        eprintln!("SKIPPED (no Android SDK build-tools): aapt2 was not found");
        return;
    };
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| workspace().join("target"), PathBuf::from);
    let candidates = [
        ("aarch64-linux-android", AndroidAbi::Arm64V8a, "release"),
        ("x86_64-linux-android", AndroidAbi::X86_64, "release"),
        ("x86_64-linux-android", AndroidAbi::X86_64, "debug"),
    ];
    let mut builder = AabBuilder::new("com.ironengine.gallery", 1, "0.1.0")
        .label("Iron Gallery")
        .debuggable(true)
        .permission("android.permission.INTERNET");
    let mut found = Vec::new();
    for (triple, abi, profile) in candidates {
        let path = target
            .join(triple)
            .join(profile)
            .join("libiron_gallery_lib.so");
        if found.contains(&abi) {
            continue;
        }
        if let Ok(bytes) = std::fs::read(&path) {
            println!(
                "gallery library: {} ({} bytes)",
                path.display(),
                bytes.len()
            );
            builder = builder.native_library(abi, "libiron_gallery_lib.so", bytes);
            found.push(abi);
        }
    }
    if found.is_empty() {
        eprintln!(
            "SKIPPED (gallery not built): no libiron_gallery_lib.so under {}",
            target.display()
        );
        return;
    }
    let dir = scratch("gallery-aab");
    let aab = builder.build().unwrap();
    println!("gallery AAB: {} bytes", aab.len());
    let (binary, badging) = convert_and_badge(&sdk, &dir, &builder.build_proto_apk().unwrap());
    assert!(badging
        .contains("package: name='com.ironengine.gallery' versionCode='1' versionName='0.1.0'"));
    assert!(badging.contains("native-code:"), "{badging}");
    install_on_attached_emulator(&sdk, &dir, &binary, &found);
    let _ = std::fs::remove_dir_all(&dir);
}

fn install_on_attached_emulator(sdk: &Sdk, dir: &Path, binary: &Path, abis: &[AndroidAbi]) {
    let Ok(out) = Command::new(&sdk.adb).arg("devices").output() else {
        eprintln!("SKIPPED (no adb): the package was not installed");
        return;
    };
    let devices = String::from_utf8_lossy(&out.stdout).into_owned();
    let attached: Vec<&str> = devices
        .lines()
        .skip(1)
        .filter(|l| l.ends_with("\tdevice"))
        .collect();
    println!("--- adb devices ---\n{devices}");
    if attached.is_empty() {
        eprintln!("SKIPPED (no Android device): the package was not installed and this test starts no emulator");
        return;
    }
    if !abis.contains(&AndroidAbi::X86_64) {
        eprintln!(
            "SKIPPED (no x86_64 gallery library): the package was not installed on the emulator"
        );
        return;
    }
    let java = std::env::var_os("JAVA_HOME")
        .map(|j| PathBuf::from(j).join("bin").join(exe("java")))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| {
            PathBuf::from(r"C:\Program Files\Android\Android Studio\jbr\bin\java.exe")
        });
    let keystore = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(|h| PathBuf::from(h).join(".android").join("debug.keystore"));
    let (Some(keystore), true) = (keystore.filter(|k| k.is_file()), java.is_file()) else {
        eprintln!("SKIPPED (no debug keystore or JDK): the package was not signed or installed");
        return;
    };
    let aligned = dir.join("aligned.apk");
    let (ok, text) = run(
        &sdk.build_tools.join(exe("zipalign")),
        &[
            "-f".as_ref(),
            "-p".as_ref(),
            "4".as_ref(),
            binary.as_os_str(),
            aligned.as_os_str(),
        ],
    );
    assert!(ok, "zipalign: {text}");
    let signed = dir.join("signed.apk");
    let (ok, text) = run(
        &java,
        &[
            "-jar".as_ref(),
            sdk.build_tools
                .join("lib")
                .join("apksigner.jar")
                .as_os_str(),
            "sign".as_ref(),
            "--ks".as_ref(),
            keystore.as_os_str(),
            "--ks-key-alias".as_ref(),
            "androiddebugkey".as_ref(),
            "--ks-pass".as_ref(),
            "pass:android".as_ref(),
            "--key-pass".as_ref(),
            "pass:android".as_ref(),
            "--out".as_ref(),
            signed.as_os_str(),
            aligned.as_os_str(),
        ],
    );
    assert!(ok, "apksigner: {text}");
    let (ok, text) = run(
        &sdk.adb,
        &[
            "install".as_ref(),
            "-r".as_ref(),
            "-t".as_ref(),
            signed.as_os_str(),
        ],
    );
    println!("--- adb install ---\n{text}");
    assert!(ok, "{text}");
    let (ok, text) = run(
        &sdk.adb,
        &[
            "shell".as_ref(),
            "pm".as_ref(),
            "path".as_ref(),
            "com.ironengine.gallery".as_ref(),
        ],
    );
    println!("--- pm path ---\n{text}");
    assert!(ok && text.contains("package:"), "{text}");
}
