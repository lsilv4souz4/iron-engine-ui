//! `iron bundle` on macOS: an `.app` with `Info.plist` built from
//! `[package.metadata.iron]`, licenses in `Contents/Resources`, signing and,
//! when requested, notarization. Without `--identity` the signature is ad hoc
//! (enough to run on the same Mac; Gatekeeper refuses it on others); with
//! `--identity "Developer ID Application: ..."` it adds the hardened runtime
//! and the timestamp that notarization requires; `--notary-profile` sends the
//! zip to `notarytool` (profile created with `xcrun notarytool
//! store-credentials`), waits for the result and staples the ticket to the
//! `.app`. Nothing is signed with the user's account unless they ask.

use crate::bundle::{
    bundled_asset_licenses, license_inventory, AppMeta, BundleOptions, BundleReport,
};
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::Command;

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Executable name without the Windows extension.
pub fn bin_name(meta: &AppMeta) -> String {
    meta.exe_name.trim_end_matches(".exe").to_owned()
}

/// `1.2.3.0` -> `1.2.3` (`CFBundleShortVersionString` has three parts).
pub fn short_version(version: &str) -> String {
    let parts: Vec<&str> = version.split('.').take(3).collect();
    parts.join(".")
}

/// Bundle identifier (reverse DNS); the metadata one when it has a dot.
pub fn bundle_identifier(meta: &AppMeta) -> String {
    if meta.identifier.contains('.') {
        meta.identifier.clone()
    } else {
        format!("app.iron.{}", meta.identifier)
    }
}

/// `Info.plist` of the `.app`. `icon_file` is the `.icns` name in Resources.
pub fn info_plist(meta: &AppMeta, icon_file: Option<&str>) -> String {
    let mut documents = String::new();
    if !meta.file_associations.is_empty() {
        documents.push_str("  <key>CFBundleDocumentTypes</key>\n  <array>\n");
        for a in &meta.file_associations {
            documents.push_str(&format!(
                "    <dict>\n      <key>CFBundleTypeName</key><string>{}</string>\n      <key>CFBundleTypeRole</key><string>Editor</string>\n      <key>CFBundleTypeExtensions</key><array><string>{}</string></array>\n    </dict>\n",
                xml(&a.description),
                xml(&a.extension)
            ));
        }
        documents.push_str("  </array>\n");
    }
    let icon = icon_file
        .map(|f| format!("  <key>CFBundleIconFile</key><string>{}</string>\n", xml(f)))
        .unwrap_or_default();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>{name}</string>
  <key>CFBundleDisplayName</key><string>{name}</string>
  <key>CFBundleIdentifier</key><string>{id}</string>
  <key>CFBundleExecutable</key><string>{exe}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>{version}</string>
  <key>CFBundleShortVersionString</key><string>{short}</string>
  <key>CFBundleGetInfoString</key><string>{description}</string>
  <key>NSHumanReadableCopyright</key><string>{publisher}</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>NSHighResolutionCapable</key><true/>
{icon}{documents}</dict>
</plist>
"#,
        name = xml(&meta.name),
        id = xml(&bundle_identifier(meta)),
        exe = xml(&bin_name(meta)),
        version = xml(&meta.version),
        short = xml(&short_version(&meta.version)),
        description = xml(&meta.description),
        publisher = xml(&meta.publisher_display),
    )
}

/// `codesign` arguments: ad hoc without an identity; with an identity,
/// hardened runtime and timestamp (required by notarization).
pub fn codesign_args(identity: Option<&str>, app: &Path) -> Vec<String> {
    let mut args = vec!["--force".to_owned()];
    match identity {
        Some(id) => args.extend([
            "--options".to_owned(),
            "runtime".to_owned(),
            "--timestamp".to_owned(),
            "--sign".to_owned(),
            id.to_owned(),
        ]),
        None => args.extend(["--sign".to_owned(), "-".to_owned()]),
    }
    args.push(app.to_string_lossy().into_owned());
    args
}

/// `xcrun` arguments to submit `zip` for notarization and wait.
pub fn notary_args(zip: &Path, profile: &str) -> Vec<String> {
    vec![
        "notarytool".to_owned(),
        "submit".to_owned(),
        zip.to_string_lossy().into_owned(),
        "--keychain-profile".to_owned(),
        profile.to_owned(),
        "--wait".to_owned(),
    ]
}

fn run_tool(program: &str, args: &[String]) -> Result<(), String> {
    let status = Command::new(program)
        .args(args)
        .status()
        .map_err(|e| format!("{program}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} {} failed ({status})", args.join(" ")))
    }
}

fn zip_app(app: &Path, zip: &Path) -> Result<(), String> {
    if zip.exists() {
        fs::remove_file(zip).map_err(|e| e.to_string())?;
    }
    let args = vec![
        "-c".to_owned(),
        "-k".to_owned(),
        "--keepParent".to_owned(),
        app.to_string_lossy().into_owned(),
        zip.to_string_lossy().into_owned(),
    ];
    run_tool("ditto", &args)
}

/// Builds, signs and (optionally) notarizes the `.app` of an already built
/// executable. Returns the `.app` in `staging` and the zip.
pub fn package(
    meta: &AppMeta,
    metadata: &Value,
    exe: &Path,
    workspace_root: &Path,
    out: &Path,
    options: &BundleOptions,
) -> Result<BundleReport, String> {
    let io = |e: std::io::Error| e.to_string();
    if options.notary_profile.is_some() && options.identity.is_none() {
        return Err("--notary-profile needs --identity (Developer ID)".into());
    }
    let app = out.join(format!("{}.app", meta.name));
    if app.exists() {
        fs::remove_dir_all(&app).map_err(io)?;
    }
    let contents = app.join("Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");
    fs::create_dir_all(&macos).map_err(io)?;
    fs::create_dir_all(&resources).map_err(io)?;
    let bin = bin_name(meta);
    fs::copy(exe, macos.join(&bin)).map_err(|e| format!("{}: {e}", exe.display()))?;
    let mut icon_file = None;
    if let Some(icon) = &meta.icon {
        let name = icon.file_name().ok_or("icon without a file name")?;
        fs::copy(icon, resources.join(name)).map_err(|e| format!("{}: {e}", icon.display()))?;
        if icon.extension().is_some_and(|e| e == "icns") {
            icon_file = Some(name.to_string_lossy().into_owned());
        }
    }
    fs::write(
        contents.join("Info.plist"),
        info_plist(meta, icon_file.as_deref()),
    )
    .map_err(io)?;
    for name in ["LICENSE", "LICENSE-MIT", "LICENSE-APACHE"] {
        let f = workspace_root.join(name);
        if f.is_file() {
            fs::copy(&f, resources.join(name)).map_err(io)?;
        }
    }
    license_inventory(metadata, &resources).map_err(io)?;
    for asset in bundled_asset_licenses(metadata) {
        let target = resources.join("licenses").join(&asset.name);
        fs::create_dir_all(&target).map_err(io)?;
        for f in &asset.files {
            if let Some(file_name) = f.file_name() {
                fs::copy(f, target.join(file_name)).map_err(io)?;
            }
        }
    }
    let mut report = BundleReport {
        staging: app.clone(),
        zip: out.join(format!(
            "{}-{}-macos.zip",
            meta.package,
            short_version(&meta.version)
        )),
        ..Default::default()
    };
    run_tool(
        "codesign",
        &codesign_args(options.identity.as_deref(), &app),
    )?;
    report.signed = options.identity.is_some();
    if !report.signed {
        report.notes.push(
            "ad hoc signature: runs on this Mac; to distribute use --identity \"Developer ID Application: ...\""
                .into(),
        );
    }
    zip_app(&app, &report.zip)?;
    if let Some(profile) = &options.notary_profile {
        run_tool("xcrun", &notary_args(&report.zip, profile))?;
        run_tool(
            "xcrun",
            &[
                "stapler".to_owned(),
                "staple".to_owned(),
                app.to_string_lossy().into_owned(),
            ],
        )?;
        // The submitted zip has no ticket; the final one carries the stapled .app.
        zip_app(&app, &report.zip)?;
        report.notes.push("notarized and stapled".into());
    }
    Ok(report)
}

#[cfg(test)]
#[path = "bundle_macos_tests.rs"]
mod tests;
