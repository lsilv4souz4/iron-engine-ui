//! `iron bundle`: builds an app and packages it for Windows.
//!
//! Pipeline: `cargo metadata` (app metadata from `[package.metadata.iron]`
//! and the resolved dependency license inventory) → `cargo build --profile
//! release-min` (or `release`) → a staging folder (exe, icon, licenses,
//! notices) → a portable ZIP → an MSIX layout with `AppxManifest.xml`, packed
//! with `makeappx` when the Windows SDK has it → optional Authenticode
//! signature with `signtool`, only when `--sign` is given. Nothing is
//! installed and nothing is signed unless asked.

use serde_json::Value;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::zip;

/// Command-line options of `iron bundle`.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct BundleOptions {
    /// Package to bundle (`-p`); default: the package of the current folder.
    pub package: Option<String>,
    /// Binary (`--bin`); default: the package's only/first binary.
    pub bin: Option<String>,
    /// `--release-min` (smallest binary) instead of `--release`.
    pub release_min: bool,
    /// Authenticode certificate (`--sign <cert.pfx>`).
    pub sign: Option<PathBuf>,
    /// Environment variable holding the certificate password.
    pub sign_password_env: Option<String>,
    /// Output folder (`--out`); default `<target>/bundle`.
    pub out: Option<PathBuf>,
    /// Use this executable instead of building (`--exe`, tests and CI).
    pub exe: Option<PathBuf>,
    /// Windows SDK `bin` folder override (`--sdk-bin`).
    pub sdk_bin: Option<PathBuf>,
    /// Do not look for or run SDK tools (`--no-installer`).
    pub no_installer: bool,
    /// `Cargo.toml` of the app (`--manifest-path`, or `-C <dir>`); default:
    /// the current folder's workspace.
    pub manifest_path: Option<PathBuf>,
    /// B11: `--macos` / `--windows`; default: the system running `iron`.
    pub target: Option<BundleTarget>,
    /// B11: Developer ID for `codesign` (`--identity`); default: ad hoc.
    pub identity: Option<String>,
    /// B11: `notarytool` keychain profile (`--notary-profile`).
    pub notary_profile: Option<String>,
}

/// Which package `iron bundle` produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BundleTarget {
    /// Portable ZIP and MSIX.
    Windows,
    /// `.app` and zip (B11).
    MacOs,
}

impl BundleTarget {
    /// The system running `iron`.
    pub fn host() -> Self {
        if std::env::consts::OS == "macos" {
            Self::MacOs
        } else {
            Self::Windows
        }
    }

    /// `--filter-platform` of `cargo metadata` (dependency licenses).
    fn platform(self) -> &'static str {
        match self {
            Self::Windows => "x86_64-pc-windows-msvc",
            Self::MacOs => "aarch64-apple-darwin",
        }
    }
}

pub fn parse_args(args: &[String]) -> Result<BundleOptions, String> {
    let mut o = BundleOptions::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "-p" | "--package" => o.package = Some(value(arg)?),
            "--bin" => o.bin = Some(value(arg)?),
            "--release-min" => o.release_min = true,
            "--release" => o.release_min = false,
            "--sign" => o.sign = Some(PathBuf::from(value(arg)?)),
            "--sign-password-env" => o.sign_password_env = Some(value(arg)?),
            "--out" => o.out = Some(PathBuf::from(value(arg)?)),
            "--exe" => o.exe = Some(PathBuf::from(value(arg)?)),
            "--sdk-bin" => o.sdk_bin = Some(PathBuf::from(value(arg)?)),
            "--no-installer" => o.no_installer = true,
            "--manifest-path" => o.manifest_path = Some(PathBuf::from(value(arg)?)),
            "-C" => o.manifest_path = Some(PathBuf::from(value(arg)?).join("Cargo.toml")),
            "--macos" => o.target = Some(BundleTarget::MacOs),
            "--windows" => o.target = Some(BundleTarget::Windows),
            "--identity" => o.identity = Some(value(arg)?),
            "--notary-profile" => o.notary_profile = Some(value(arg)?),
            other => return Err(format!("unknown option: {other}")),
        }
    }
    Ok(o)
}

/// A file type the app opens ("open project by argument").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileAssociation {
    /// Extension without dot, lower case (`project`).
    pub extension: String,
    /// Description shown by Windows.
    pub description: String,
}

/// `[package.metadata.iron]` plus package defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppMeta {
    /// Package name (Cargo).
    pub package: String,
    /// Display name.
    pub name: String,
    /// Package identity name (letters, digits, dots, dashes).
    pub identifier: String,
    /// Publisher distinguished name (`CN=...`), must match the certificate.
    pub publisher: String,
    /// Publisher display name.
    pub publisher_display: String,
    /// Four-part version (`1.2.3.0`).
    pub version: String,
    /// Description.
    pub description: String,
    /// Icon file (absolute), if any.
    pub icon: Option<PathBuf>,
    /// File associations.
    pub file_associations: Vec<FileAssociation>,
    /// Start-menu shortcut (an MSIX app entry is the shortcut).
    pub shortcut: bool,
    /// Executable name (`app.exe`).
    pub exe_name: String,
    /// Output folder of `iron icons` when the app has an `icons.toml`.
    pub icons_out: Option<PathBuf>,
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// `1.2.3-beta` → `1.2.3.0` (MSIX needs four numeric parts).
pub fn four_part_version(version: &str) -> String {
    let core = version.split(['-', '+']).next().unwrap_or(version);
    let mut parts: Vec<u32> = core
        .split('.')
        .map(|p| p.parse().unwrap_or(0))
        .take(4)
        .collect();
    parts.resize(4, 0);
    parts
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(".")
}

fn identity(name: &str) -> String {
    let id: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if id.len() < 3 {
        format!("{id}-app")
    } else {
        id
    }
}

/// Reads the app metadata of `package` from `cargo metadata` JSON.
pub fn app_meta(package: &Value, bin: Option<&str>) -> Result<AppMeta, String> {
    let name = str_of(package, "name")
        .ok_or("package without a name")?
        .to_owned();
    let manifest = PathBuf::from(str_of(package, "manifest_path").unwrap_or_default());
    let dir = manifest.parent().map(Path::to_path_buf).unwrap_or_default();
    let iron = package
        .get("metadata")
        .and_then(|m| m.get("iron"))
        .cloned()
        .unwrap_or(Value::Null);
    let bins: Vec<String> = package
        .get("targets")
        .and_then(Value::as_array)
        .map(|targets| {
            targets
                .iter()
                .filter(|t| {
                    t.get("kind")
                        .and_then(Value::as_array)
                        .is_some_and(|k| k.iter().any(|k| k == "bin"))
                })
                .filter_map(|t| str_of(t, "name").map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let bin = match bin {
        Some(b) if bins.iter().any(|x| x == b) => b.to_owned(),
        Some(b) => return Err(format!("package {name} has no binary {b}")),
        None => bins
            .iter()
            .find(|b| **b == name)
            .or_else(|| bins.first())
            .cloned()
            .ok_or_else(|| format!("package {name} has no binary"))?,
    };
    let display = str_of(&iron, "name").unwrap_or(&name).to_owned();
    let publisher_display = str_of(&iron, "publisher")
        .unwrap_or("Unknown publisher")
        .to_owned();
    let publisher = if publisher_display.contains("CN=") {
        publisher_display.clone()
    } else {
        format!("CN={}", publisher_display.replace([',', '"'], " "))
    };
    let version = str_of(&iron, "version")
        .or_else(|| str_of(package, "version"))
        .unwrap_or("0.1.0");
    let icon = str_of(&iron, "icon").map(|p| dir.join(p));
    let file_associations = iron
        .get("file_associations")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    let ext = match a {
                        Value::String(s) => s.as_str(),
                        _ => str_of(a, "extension")?,
                    };
                    let ext = ext.trim_start_matches('.').to_lowercase();
                    (!ext.is_empty()).then(|| FileAssociation {
                        description: str_of(a, "description")
                            .map_or_else(|| format!("{display} .{ext}"), str::to_owned),
                        extension: ext,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let icons_out = if dir.join(crate::icons::MANIFEST).is_file() {
        Some(dir.join(crate::icons::read_manifest(&dir)?.out))
    } else {
        None
    };
    Ok(AppMeta {
        icons_out,
        identifier: str_of(&iron, "identifier").map_or_else(|| identity(&display), identity),
        description: str_of(&iron, "description")
            .or_else(|| str_of(package, "description"))
            .unwrap_or(&display)
            .to_owned(),
        shortcut: iron
            .get("shortcut")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        exe_name: format!("{bin}.exe"),
        version: four_part_version(version),
        package: name,
        name: display,
        publisher,
        publisher_display,
        icon,
        file_associations,
    })
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// `AppxManifest.xml` of the MSIX package.
pub fn appx_manifest(meta: &AppMeta) -> String {
    let mut assoc = String::new();
    if !meta.file_associations.is_empty() {
        assoc.push_str("      <Extensions>\n");
        for a in &meta.file_associations {
            let _ = write!(
                assoc,
                "        <uap:Extension Category=\"windows.fileTypeAssociation\">\n          <uap:FileTypeAssociation Name=\"{}\">\n            <uap:DisplayName>{}</uap:DisplayName>\n            <uap:SupportedFileTypes>\n              <uap:FileType>.{}</uap:FileType>\n            </uap:SupportedFileTypes>\n          </uap:FileTypeAssociation>\n        </uap:Extension>\n",
                xml(&a.extension),
                xml(&a.description),
                xml(&a.extension)
            );
        }
        assoc.push_str("      </Extensions>\n");
    }
    let list = if meta.shortcut {
        ""
    } else {
        " AppListEntry=\"none\""
    };
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
         xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
         xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
         IgnorableNamespaces="uap rescap">
  <Identity Name="{id}" Publisher="{publisher}" Version="{version}" ProcessorArchitecture="x64" />
  <Properties>
    <DisplayName>{name}</DisplayName>
    <PublisherDisplayName>{publisher_display}</PublisherDisplayName>
    <Logo>Assets\StoreLogo.png</Logo>
  </Properties>
  <Dependencies>
    <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" MaxVersionTested="10.0.26100.0" />
  </Dependencies>
  <Resources>
    <Resource Language="pt-BR" />
  </Resources>
  <Applications>
    <Application Id="App" Executable="{exe}" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements DisplayName="{name}" Description="{description}" BackgroundColor="transparent"
                          Square150x150Logo="Assets\Square150x150Logo.png" Square44x44Logo="Assets\Square44x44Logo.png"{list} />
{assoc}    </Application>
  </Applications>
  <Capabilities>
    <rescap:Capability Name="runFullTrust" />
  </Capabilities>
</Package>
"#,
        id = xml(&meta.identifier),
        publisher = xml(&meta.publisher),
        version = xml(&meta.version),
        name = xml(&meta.name),
        publisher_display = xml(&meta.publisher_display),
        description = xml(&meta.description),
        exe = xml(&meta.exe_name),
    )
}

/// Windows SDK tools found on this machine.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SdkTools {
    /// `makeappx.exe`.
    pub makeappx: Option<PathBuf>,
    /// `signtool.exe`.
    pub signtool: Option<PathBuf>,
}

/// Looks for `makeappx`/`signtool` under `<bin>/<10.0.x>/x64` (newest first)
/// or directly in `bin`. `roots` default: `IRON_WINDOWS_SDK_BIN`, then
/// `C:\Program Files (x86)\Windows Kits\10\bin` (VS Build Tools 2022).
pub fn find_sdk(roots: &[PathBuf]) -> SdkTools {
    let mut tools = SdkTools::default();
    for root in roots {
        let mut dirs = vec![root.join("x64"), root.clone()];
        if let Ok(read) = fs::read_dir(root) {
            let mut versions: Vec<PathBuf> = read
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with("10."))
                })
                .collect();
            versions.sort_by_key(|p| std::cmp::Reverse(version_key(p)));
            dirs.splice(0..0, versions.into_iter().map(|v| v.join("x64")));
        }
        for dir in dirs {
            if tools.makeappx.is_none() && dir.join("makeappx.exe").is_file() {
                tools.makeappx = Some(dir.join("makeappx.exe"));
            }
            if tools.signtool.is_none() && dir.join("signtool.exe").is_file() {
                tools.signtool = Some(dir.join("signtool.exe"));
            }
        }
    }
    tools
}

fn version_key(path: &Path) -> Vec<u32> {
    path.file_name()
        .map(|n| {
            n.to_string_lossy()
                .split('.')
                .map(|p| p.parse().unwrap_or(0))
                .collect()
        })
        .unwrap_or_default()
}

fn default_sdk_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(dir) = std::env::var_os("IRON_WINDOWS_SDK_BIN") {
        roots.push(PathBuf::from(dir));
    }
    roots.push(PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin"));
    roots
}

/// Writes `THIRD_PARTY_NOTICES.md` and copies license files of every resolved
/// package (logic of `tools/package-gallery.ps1`).
pub fn license_inventory(metadata: &Value, dest: &Path) -> std::io::Result<usize> {
    let mut notice = String::from(
        "# Resolved dependency license inventory\n\nIncludes resolved target/optional dependencies; this is not an exact list of linked objects. Source license texts are preserved when present in each resolved package.\n\n",
    );
    let mut packages: Vec<&Value> = metadata
        .get("packages")
        .and_then(Value::as_array)
        .map(|p| p.iter().collect())
        .unwrap_or_default();
    packages.sort_by_key(|p| (str_of(p, "name"), str_of(p, "version")));
    let mut copied = 0;
    for p in packages {
        let (name, version) = (
            str_of(p, "name").unwrap_or("?"),
            str_of(p, "version").unwrap_or("?"),
        );
        let _ = writeln!(
            notice,
            "- {name} {version}: {}",
            str_of(p, "license").unwrap_or("(see license file)")
        );
        let Some(source) = str_of(p, "manifest_path").and_then(|m| Path::new(m).parent()) else {
            continue;
        };
        let mut files: Vec<PathBuf> = fs::read_dir(source)
            .map(|r| {
                r.filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|f| f.is_file() && is_license_name(f))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(explicit) = str_of(p, "license_file") {
            let f = source.join(explicit);
            if f.is_file() && !files.contains(&f) {
                files.push(f);
            }
        }
        if files.is_empty() {
            continue;
        }
        let target = dest.join("licenses").join(format!("{name}-{version}"));
        fs::create_dir_all(&target)?;
        files.sort();
        for f in files {
            if let Some(file_name) = f.file_name() {
                fs::copy(&f, target.join(file_name))?;
                copied += 1;
            }
        }
    }
    fs::write(dest.join("THIRD_PARTY_NOTICES.md"), notice)?;
    Ok(copied)
}

fn is_license_name(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_uppercase())
        .unwrap_or_default();
    ["LICENSE", "LICENCE", "COPYING", "NOTICE"].iter().any(|p| {
        name == *p
            || name
                .strip_prefix(p)
                .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('-'))
    })
}

/// Result of a bundle run.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BundleReport {
    /// Staging folder (portable layout).
    pub staging: PathBuf,
    /// Portable ZIP.
    pub zip: PathBuf,
    /// MSIX layout folder (with `AppxManifest.xml`).
    pub msix_layout: PathBuf,
    /// Packed MSIX, when `makeappx` was found.
    pub msix: Option<PathBuf>,
    /// Whether the exe (and MSIX) were signed.
    pub signed: bool,
    /// Messages for the user (missing tools and how to get them).
    pub notes: Vec<String>,
}

/// PNG logos MSIX requires; the app icon when it is a PNG, else a 1x1 placeholder.
fn write_logos(meta: &AppMeta, assets: &Path) -> std::io::Result<bool> {
    fs::create_dir_all(assets)?;
    let png = meta
        .icon
        .as_ref()
        .filter(|i| i.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")))
        .map(fs::read)
        .transpose()?;
    let real = png.is_some();
    let bytes = png.unwrap_or_else(placeholder_png);
    for name in [
        "StoreLogo.png",
        "Square150x150Logo.png",
        "Square44x44Logo.png",
    ] {
        fs::write(assets.join(name), &bytes)?;
    }
    Ok(real)
}

/// A valid 1x1 transparent RGBA PNG (zlib "stored" block).
pub fn placeholder_png() -> Vec<u8> {
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&u32::try_from(data.len()).unwrap_or(0).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&zip::crc32(&body).to_be_bytes());
    }
    let raw = [0_u8; 5]; // filter byte + one RGBA pixel
    let (mut a, mut b) = (1_u32, 0_u32);
    for byte in raw {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    let mut idat = vec![0x78, 0x01, 0x01, 0x05, 0x00, 0xFA, 0xFF];
    idat.extend_from_slice(&raw);
    idat.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    chunk(&mut out, b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0]);
    chunk(&mut out, b"IDAT", &idat);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Packages an already built `exe`: staging, ZIP, MSIX layout, and (with
/// `tools`) `makeappx`/`signtool`. Never installs anything.
pub fn package(
    meta: &AppMeta,
    metadata: &Value,
    exe: &Path,
    workspace_root: &Path,
    out: &Path,
    options: &BundleOptions,
    tools: &SdkTools,
) -> Result<BundleReport, String> {
    let io = |e: std::io::Error| e.to_string();
    let base = format!("{}-{}", meta.package, meta.version);
    let staging = out.join(&base);
    if staging.exists() {
        fs::remove_dir_all(&staging).map_err(io)?;
    }
    fs::create_dir_all(&staging).map_err(io)?;
    let mut report = BundleReport {
        staging: staging.clone(),
        ..Default::default()
    };
    fs::copy(exe, staging.join(&meta.exe_name)).map_err(|e| format!("{}: {e}", exe.display()))?;
    if let Some(icon) = &meta.icon {
        let name = icon.file_name().ok_or("icon without a file name")?;
        fs::copy(icon, staging.join(name)).map_err(|e| format!("{}: {e}", icon.display()))?;
    }
    for name in ["LICENSE", "LICENSE-MIT", "LICENSE-APACHE"] {
        let f = workspace_root.join(name);
        if f.is_file() {
            fs::copy(&f, staging.join(name)).map_err(io)?;
        }
    }
    license_inventory(metadata, &staging).map_err(io)?;
    for asset in bundled_asset_licenses(metadata) {
        let target = staging.join("licenses").join(&asset.name);
        fs::create_dir_all(&target).map_err(io)?;
        for f in &asset.files {
            if let Some(file_name) = f.file_name() {
                fs::copy(f, target.join(file_name)).map_err(io)?;
            }
        }
    }
    if let Some(icons) = &meta.icons_out {
        // The subset is a modified Material Symbols font: Apache-2.0 text,
        // provenance and the list of kept symbols go with it.
        let target = staging.join("licenses/material-symbols-subset");
        fs::create_dir_all(&target).map_err(io)?;
        for name in ["LICENSE", "provenance.json", "icons.lock"] {
            let f = icons.join(name);
            if f.is_file() {
                fs::copy(&f, target.join(name)).map_err(io)?;
            }
        }
    }
    let signing = options.sign.is_some();
    if signing {
        match &tools.signtool {
            Some(signtool) => {
                sign(signtool, &staging.join(&meta.exe_name), options)?;
                report.signed = true;
            }
            None => report
                .notes
                .push("signtool.exe not found: the executable was not signed.".into()),
        }
    }
    report.zip = out.join(format!("{base}-windows-portable.zip"));
    let files = zip::collect_dir(&staging, &base).map_err(io)?;
    zip::write_zip(&report.zip, &files).map_err(io)?;

    report.msix_layout = out.join(format!("{base}-msix"));
    if report.msix_layout.exists() {
        fs::remove_dir_all(&report.msix_layout).map_err(io)?;
    }
    copy_dir(&staging, &report.msix_layout).map_err(io)?;
    if !write_logos(meta, &report.msix_layout.join("Assets")).map_err(io)? {
        report.notes.push(
            "No PNG icon in [package.metadata.iron] icon: the MSIX uses an empty logo (use a 256x256 PNG for the Start menu tiles)."
                .into(),
        );
    }
    fs::write(
        report.msix_layout.join("AppxManifest.xml"),
        appx_manifest(meta),
    )
    .map_err(io)?;
    if options.no_installer {
        return Ok(report);
    }
    match &tools.makeappx {
        Some(makeappx) => {
            let msix = out.join(format!("{base}.msix"));
            let status = Command::new(makeappx)
                .arg("pack")
                .arg("/o")
                .arg("/d")
                .arg(&report.msix_layout)
                .arg("/p")
                .arg(&msix)
                .stdout(std::process::Stdio::null())
                .status()
                .map_err(io)?;
            if !status.success() {
                return Err(format!("makeappx failed ({status})"));
            }
            if signing {
                if let Some(signtool) = &tools.signtool {
                    sign(signtool, &msix, options)?;
                }
            } else {
                report.notes.push(
                    "Unsigned MSIX: Windows only installs signed MSIX packages. Use --sign <cert.pfx> (the certificate Publisher must match [package.metadata.iron] publisher)."
                        .into(),
                );
            }
            report.msix = Some(msix);
        }
        None => report.notes.push(
            "makeappx.exe not found: only the portable ZIP was made. For the MSIX installer, install the Windows SDK (Visual Studio Build Tools 2022 → component \"Windows 11 SDK\", or https://developer.microsoft.com/windows/downloads/windows-sdk/); it lives in C:\\Program Files (x86)\\Windows Kits\\10\\bin\\<version>\\x64. Or point IRON_WINDOWS_SDK_BIN / --sdk-bin at that folder. The finished layout is in the -msix folder (makeappx pack /d <folder> /p app.msix)."
                .into(),
        ),
    }
    Ok(report)
}

fn sign(signtool: &Path, file: &Path, options: &BundleOptions) -> Result<(), String> {
    let Some(cert) = &options.sign else {
        return Ok(());
    };
    let mut cmd = Command::new(signtool);
    cmd.args(["sign", "/fd", "SHA256", "/f"]).arg(cert);
    if let Some(var) = &options.sign_password_env {
        let password = std::env::var(var)
            .map_err(|_| format!("variable {var} (certificate password) is missing"))?;
        cmd.arg("/p").arg(password);
    }
    let status = cmd.arg(file).status().map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("signtool failed on {} ({status})", file.display()))
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Folder of the resolved package `name` (from its `manifest_path`), wherever
/// it lives: the md3 workspace, a path dependency, git or the registry (S-16).
pub fn package_dir(metadata: &Value, name: &str) -> Option<PathBuf> {
    metadata
        .get("packages")
        .and_then(Value::as_array)?
        .iter()
        .find(|p| str_of(p, "name") == Some(name))
        .and_then(|p| str_of(p, "manifest_path"))
        .and_then(|m| Path::new(m).parent())
        .map(Path::to_path_buf)
}

/// License files of assets embedded by a resolved package (fonts, symbols).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetLicense {
    /// Folder name under `licenses/`.
    pub name: String,
    /// Files to copy (license texts and `provenance.json`).
    pub files: Vec<PathBuf>,
}

/// Licenses of the embedded assets of `md3-icons` (Material Symbols,
/// Apache-2.0) and `md3-fonts` (one folder per family, OFL), found through
/// `cargo metadata` of the app's workspace (S-16).
pub fn bundled_asset_licenses(metadata: &Value) -> Vec<AssetLicense> {
    let files_of = |dir: &Path| -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = fs::read_dir(dir)
            .map(|r| {
                r.filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|f| {
                        f.is_file()
                            && (is_license_name(f)
                                || f.file_name().is_some_and(|n| {
                                    n == "provenance.json" || n.eq_ignore_ascii_case("OFL.txt")
                                }))
                    })
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
        files
    };
    let mut out = Vec::new();
    if let Some(dir) = package_dir(metadata, "md3-icons") {
        let files = files_of(&dir.join("assets").join("material-symbols"));
        if !files.is_empty() {
            out.push(AssetLicense {
                name: "material-symbols".into(),
                files,
            });
        }
    }
    if let Some(dir) = package_dir(metadata, "md3-fonts") {
        let mut families: Vec<PathBuf> = fs::read_dir(dir.join("assets"))
            .map(|r| {
                r.filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| p.is_dir())
                    .collect()
            })
            .unwrap_or_default();
        families.sort();
        for family in families {
            let files = files_of(&family);
            if let (false, Some(name)) = (files.is_empty(), family.file_name()) {
                out.push(AssetLicense {
                    name: format!("fonts-{}", name.to_string_lossy()),
                    files,
                });
            }
        }
    }
    out
}

/// `cargo metadata` for the workspace of `manifest_path`, else of the
/// current folder.
pub fn cargo_metadata(manifest_path: Option<&Path>) -> Result<Value, String> {
    cargo_metadata_for(manifest_path, BundleTarget::Windows)
}

/// [`cargo_metadata`] filtered for the dependencies of `target`.
pub fn cargo_metadata_for(
    manifest_path: Option<&Path>,
    target: BundleTarget,
) -> Result<Value, String> {
    let mut cmd = Command::new("cargo");
    cmd.args([
        "metadata",
        "--format-version",
        "1",
        "--filter-platform",
        target.platform(),
    ]);
    if let Some(path) = manifest_path {
        cmd.arg("--manifest-path").arg(path);
    }
    let output = cmd.output().map_err(|e| format!("cargo metadata: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())
}

/// The package to bundle: `-p`, else the package of `manifest_path`, else
/// the package whose manifest is in the current folder.
pub fn select_package<'a>(
    metadata: &'a Value,
    name: Option<&str>,
    manifest_path: Option<&Path>,
) -> Result<&'a Value, String> {
    let packages = metadata
        .get("packages")
        .and_then(Value::as_array)
        .ok_or("cargo metadata has no packages")?;
    let members: Vec<&str> = metadata
        .get("workspace_members")
        .and_then(Value::as_array)
        .map(|m| m.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let is_member = |p: &&Value| str_of(p, "id").is_some_and(|id| members.contains(&id));
    if let Some(name) = name {
        return packages
            .iter()
            .filter(is_member)
            .find(|p| str_of(p, "name") == Some(name))
            .ok_or_else(|| format!("package {name} is not in the workspace"));
    }
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let here = manifest_path.map_or_else(|| cwd.join("Cargo.toml"), |m| cwd.join(m));
    let here = fs::canonicalize(&here).unwrap_or(here);
    packages
        .iter()
        .filter(is_member)
        .find(|p| {
            str_of(p, "manifest_path").is_some_and(|m| {
                let m = Path::new(m);
                m == here || fs::canonicalize(m).is_ok_and(|c| c == here)
            })
        })
        .ok_or_else(|| "use -p <package> (the current folder is not a package)".to_owned())
}

/// `iron bundle ...`.
pub fn run(args: &[String]) -> Result<BundleReport, String> {
    let options = parse_args(args)?;
    let target = options.target.unwrap_or_else(BundleTarget::host);
    let manifest_path = options.manifest_path.as_deref();
    let metadata = cargo_metadata_for(manifest_path, target)?;
    let pkg = select_package(&metadata, options.package.as_deref(), manifest_path)?;
    let meta = app_meta(pkg, options.bin.as_deref())?;
    if meta.icons_out.is_some() {
        // The app opted in with icons.toml; refresh its subset first.
        let report = crate::icons::generate_for(&metadata, pkg)?;
        crate::icons::print_report(&report);
    }
    let target_dir = PathBuf::from(str_of(&metadata, "target_directory").unwrap_or("target"));
    let workspace_root = PathBuf::from(str_of(&metadata, "workspace_root").unwrap_or("."));
    let profile = if options.release_min {
        "release-min"
    } else {
        "release"
    };
    let exe = match &options.exe {
        Some(exe) => exe.clone(),
        None => {
            let bin = meta.exe_name.trim_end_matches(".exe").to_owned();
            println!(
                "iron bundle: cargo build --profile {profile} -p {} --bin {bin}",
                meta.package
            );
            let mut cmd = Command::new("cargo");
            cmd.args([
                "build",
                "--profile",
                profile,
                "-p",
                &meta.package,
                "--bin",
                &bin,
            ]);
            if let Some(path) = manifest_path {
                cmd.arg("--manifest-path").arg(path);
            }
            let status = cmd.status().map_err(|e| e.to_string())?;
            if !status.success() {
                return Err("the build failed".into());
            }
            let exe = match target {
                BundleTarget::Windows => meta.exe_name.clone(),
                BundleTarget::MacOs => bin,
            };
            target_dir.join(profile).join(exe)
        }
    };
    let out = options
        .out
        .clone()
        .unwrap_or_else(|| target_dir.join("bundle"));
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    if target == BundleTarget::MacOs {
        return crate::bundle_macos::package(
            &meta,
            &metadata,
            &exe,
            &workspace_root,
            &out,
            &options,
        );
    }
    let tools = if options.no_installer && options.sign.is_none() {
        SdkTools::default()
    } else {
        find_sdk(
            &options
                .sdk_bin
                .clone()
                .map_or_else(default_sdk_roots, |d| vec![d]),
        )
    };
    package(
        &meta,
        &metadata,
        &exe,
        &workspace_root,
        &out,
        &options,
        &tools,
    )
}

#[cfg(test)]
#[path = "bundle_tests.rs"]
mod tests;
