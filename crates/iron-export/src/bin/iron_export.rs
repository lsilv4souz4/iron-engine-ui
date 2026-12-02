//! `iron-export`: store packages from the command line, with defaults for
//! the gallery (examples/iron-gallery). Nothing is signed, installed or
//! uploaded.
//!
//! ```text
//! cargo build --release -p iron-gallery
//! cargo run -p iron-export -- msix --exe target/release/iron-gallery.exe
//!
//! cargo build --release -p iron-gallery --lib --target aarch64-linux-android   (NDK linker set)
//! cargo run -p iron-export -- aab --lib target/aarch64-linux-android/release/libiron_gallery_lib.so
//! ```

use iron_export::aab::{AabBuilder, AndroidAbi};
use iron_export::image::square_png;
use iron_export::msix::{Architecture, Capability, MsixBuilder, MsixLogos};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage:
  iron-export msix --exe <app.exe> [--out <file.msix>] [--name <Identity.Name>]
      [--publisher \"CN=...\"] [--version 1.0.0.0] [--display-name <text>]
      [--publisher-display-name <text>] [--description <text>] [--icon <png>]
      [--background #RRGGBB|transparent] [--arch x64|arm64|x86|neutral]
      [--internet] [--file <source>=<package/path>]...
  iron-export aab --lib <libapp.so> [--abi arm64-v8a|armeabi-v7a|x86|x86_64]
      [--lib-for <abi>=<libapp.so>]... [--out <file.aab>] [--proto-apk <file.apk>]
      [--package com.example.app] [--version-code N] [--version-name <text>]
      [--label <text>] [--icon <png>] [--assets <dir>] [--min-sdk N] [--target-sdk N]
      [--debuggable] [--permission <name>]...

Defaults package the gallery (examples/iron-gallery): its name, icon and the
test publisher CN=Iron Engine UI Test. The packages are unsigned: for a
local check, not for a store.";

/// The gallery's icon, relative to the workspace root.
const GALLERY_ICON: &str = "examples/iron-gallery/assets/iron-gallery.png";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("msix") => msix(args.get(1..).unwrap_or_default()),
        Some("aab") => aab(args.get(1..).unwrap_or_default()),
        Some("-h" | "--help" | "help") => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("iron-export: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Options as `(name, value)`; flags have an empty value.
struct Options {
    pairs: Vec<(String, String)>,
}

impl Options {
    fn parse(args: &[String], flags: &[&str]) -> Result<Self, String> {
        let mut pairs = Vec::new();
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            let Some(name) = arg.strip_prefix("--") else {
                return Err(format!("unexpected argument {arg:?}\n{USAGE}"));
            };
            if flags.contains(&name) {
                pairs.push((name.to_owned(), String::new()));
            } else {
                let value = it.next().ok_or_else(|| format!("--{name} needs a value"))?;
                pairs.push((name.to_owned(), value.clone()));
            }
        }
        Ok(Self { pairs })
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.pairs
            .iter()
            .rev()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.pairs
            .iter()
            .filter(move |(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    fn has(&self, name: &str) -> bool {
        self.pairs.iter().any(|(n, _)| n == name)
    }

    fn check(&self, known: &[&str]) -> Result<(), String> {
        match self
            .pairs
            .iter()
            .find(|(n, _)| !known.contains(&n.as_str()))
        {
            Some((n, _)) => Err(format!("unknown option --{n}\n{USAGE}")),
            None => Ok(()),
        }
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn file_name(path: &Path) -> Result<String, String> {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned)
        .ok_or_else(|| format!("{}: no file name", path.display()))
}

fn icon(options: &Options) -> Result<Vec<u8>, String> {
    let path = options
        .get("icon")
        .map_or_else(|| PathBuf::from(GALLERY_ICON), PathBuf::from);
    read(&path)
}

fn msix(args: &[String]) -> Result<(), String> {
    let options = Options::parse(args, &["internet"])?;
    options.check(&[
        "exe",
        "out",
        "name",
        "publisher",
        "version",
        "display-name",
        "publisher-display-name",
        "description",
        "icon",
        "background",
        "arch",
        "internet",
        "file",
    ])?;
    let exe = PathBuf::from(options.get("exe").ok_or("msix needs --exe <app.exe>")?);
    let exe_name = file_name(&exe)?;
    let arch = match options.get("arch") {
        Some(a) => Architecture::parse(a).ok_or_else(|| format!("unknown --arch {a}"))?,
        None => Architecture::X64,
    };
    let mut builder = MsixBuilder::new(
        options.get("name").unwrap_or("IronEngineUI.IronGallery"),
        options.get("publisher").unwrap_or("CN=Iron Engine UI Test"),
        options.get("version").unwrap_or("0.1.0.0"),
    )
    .display_name(options.get("display-name").unwrap_or("Iron Gallery"))
    .publisher_display_name(
        options
            .get("publisher-display-name")
            .unwrap_or("Iron Engine UI"),
    )
    .description(
        options
            .get("description")
            .unwrap_or("Iron Engine UI component gallery"),
    )
    .architecture(arch)
    .background_color(options.get("background").unwrap_or("transparent"))
    .executable(exe_name.clone())
    .file(exe_name, read(&exe)?)
    .logos(MsixLogos::from_icon(&icon(&options)?).map_err(|e| e.to_string())?);
    if options.has("internet") {
        builder = builder.capability(Capability::InternetClient);
    }
    for spec in options.all("file") {
        let (source, target) = spec
            .split_once('=')
            .ok_or_else(|| format!("--file {spec:?} must be <source>=<package/path>"))?;
        builder = builder.file(target, read(Path::new(source))?);
    }
    let package = builder.build().map_err(|e| e.to_string())?;
    let out = options.get("out").map_or_else(
        || PathBuf::from("target/export/iron-gallery.msix"),
        PathBuf::from,
    );
    write(&out, &package)?;
    println!(
        "iron-export: MSIX {} ({} bytes, unsigned)",
        out.display(),
        package.len()
    );
    Ok(())
}

/// The ABI of a library path from its `target/<triple>/...` folder.
fn abi_of(path: &Path) -> Option<AndroidAbi> {
    let text = path.to_string_lossy().replace('\\', "/");
    [
        ("aarch64-linux-android", AndroidAbi::Arm64V8a),
        ("armv7-linux-androideabi", AndroidAbi::ArmeabiV7a),
        ("i686-linux-android", AndroidAbi::X86),
        ("x86_64-linux-android", AndroidAbi::X86_64),
    ]
    .into_iter()
    .find(|(triple, _)| text.contains(triple))
    .map(|(_, abi)| abi)
}

fn add_assets(mut builder: AabBuilder, root: &Path, dir: &Path) -> Result<AabBuilder, String> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            builder = add_assets(builder, root, &path)?;
        } else {
            let relative = path
                .strip_prefix(root)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            builder = builder.asset(relative, read(&path)?);
        }
    }
    Ok(builder)
}

fn aab(args: &[String]) -> Result<(), String> {
    let options = Options::parse(args, &["debuggable"])?;
    options.check(&[
        "lib",
        "abi",
        "lib-for",
        "out",
        "proto-apk",
        "package",
        "version-code",
        "version-name",
        "label",
        "icon",
        "assets",
        "min-sdk",
        "target-sdk",
        "debuggable",
        "permission",
    ])?;
    let number = |name: &str, default: u32| -> Result<u32, String> {
        options.get(name).map_or(Ok(default), |v| {
            v.parse()
                .map_err(|_| format!("--{name} {v:?} is not a number"))
        })
    };
    let mut builder = AabBuilder::new(
        options.get("package").unwrap_or("com.ironengine.gallery"),
        number("version-code", 1)?,
        options.get("version-name").unwrap_or("0.1.0"),
    )
    .sdk(number("min-sdk", 26)?, number("target-sdk", 35)?)
    .label(options.get("label").unwrap_or("Iron Gallery"))
    .icon(square_png(&icon(&options)?, 192).map_err(|e| e.to_string())?)
    .debuggable(options.has("debuggable"));
    let mut libs: Vec<(AndroidAbi, PathBuf)> = Vec::new();
    if let Some(lib) = options.get("lib") {
        let path = PathBuf::from(lib);
        let abi = match options.get("abi") {
            Some(a) => AndroidAbi::parse(a).ok_or_else(|| format!("unknown --abi {a}"))?,
            None => abi_of(&path).ok_or("give --abi: the library path names no Android target")?,
        };
        libs.push((abi, path));
    }
    for spec in options.all("lib-for") {
        let (abi, lib) = spec
            .split_once('=')
            .ok_or_else(|| format!("--lib-for {spec:?} must be <abi>=<libapp.so>"))?;
        let abi = AndroidAbi::parse(abi).ok_or_else(|| format!("unknown ABI {abi}"))?;
        libs.push((abi, PathBuf::from(lib)));
    }
    if libs.is_empty() {
        return Err("aab needs --lib <libapp.so>".into());
    }
    for (abi, path) in libs {
        builder = builder.native_library(abi, file_name(&path)?, read(&path)?);
    }
    let permissions: Vec<&str> = options.all("permission").collect();
    if permissions.is_empty() {
        builder = builder.permission("android.permission.INTERNET");
    }
    for p in permissions {
        builder = builder.permission(p);
    }
    if let Some(dir) = options.get("assets") {
        builder = add_assets(builder, Path::new(dir), Path::new(dir))?;
    }
    let bundle = builder.build().map_err(|e| e.to_string())?;
    let out = options.get("out").map_or_else(
        || PathBuf::from("target/export/iron-gallery.aab"),
        PathBuf::from,
    );
    write(&out, &bundle)?;
    println!(
        "iron-export: AAB {} ({} bytes, unsigned)",
        out.display(),
        bundle.len()
    );
    if let Some(apk) = options.get("proto-apk") {
        let proto = builder.build_proto_apk().map_err(|e| e.to_string())?;
        write(Path::new(apk), &proto)?;
        println!("iron-export: proto APK {apk} (for aapt2 convert)");
    }
    Ok(())
}
