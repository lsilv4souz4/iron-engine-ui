#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use super::*;
use crate::bundle::FileAssociation;
use serde_json::json;

fn meta() -> AppMeta {
    AppMeta {
        package: "demo-app".into(),
        name: "Demo & Co".into(),
        identifier: "Demo-Co".into(),
        publisher: "CN=Acme".into(),
        publisher_display: "Acme <Ltda>".into(),
        version: "1.2.3.0".into(),
        description: "Project \"editor\"".into(),
        icon: None,
        file_associations: vec![FileAssociation {
            extension: "proj".into(),
            description: "Projeto Demo".into(),
        }],
        shortcut: true,
        exe_name: "demo-app.exe".into(),
        icons_out: None,
    }
}

#[test]
fn info_plist_escapes_text_and_lists_document_types() {
    let plist = info_plist(&meta(), Some("Demo.icns"));
    assert!(plist.contains("<key>CFBundleName</key><string>Demo &amp; Co</string>"));
    assert!(plist.contains("<key>CFBundleIdentifier</key><string>app.iron.Demo-Co</string>"));
    assert!(plist.contains("<key>CFBundleExecutable</key><string>demo-app</string>"));
    assert!(plist.contains("<key>CFBundleVersion</key><string>1.2.3.0</string>"));
    assert!(plist.contains("<key>CFBundleShortVersionString</key><string>1.2.3</string>"));
    assert!(plist.contains("Project &quot;editor&quot;"));
    assert!(plist.contains("Acme &lt;Ltda&gt;"));
    assert!(plist.contains("<string>proj</string>"));
    assert!(plist.contains("<key>CFBundleIconFile</key><string>Demo.icns</string>"));
    assert!(!info_plist(&meta(), None).contains("CFBundleIconFile"));
}

#[test]
fn identifiers_with_a_dot_are_kept() {
    let mut m = meta();
    m.identifier = "com.acme.demo".into();
    assert_eq!(bundle_identifier(&m), "com.acme.demo");
    assert_eq!(short_version("2.0.0.0"), "2.0.0");
}

#[test]
fn codesign_is_ad_hoc_without_identity_and_hardened_with_it() {
    let app = Path::new("/tmp/Demo.app");
    assert_eq!(
        codesign_args(None, app),
        ["--force", "--sign", "-", "/tmp/Demo.app"]
    );
    assert_eq!(
        codesign_args(Some("Developer ID Application: Acme (TEAM1234)"), app),
        [
            "--force",
            "--options",
            "runtime",
            "--timestamp",
            "--sign",
            "Developer ID Application: Acme (TEAM1234)",
            "/tmp/Demo.app"
        ]
    );
    assert_eq!(
        notary_args(Path::new("/tmp/d.zip"), "iron-notary"),
        [
            "notarytool",
            "submit",
            "/tmp/d.zip",
            "--keychain-profile",
            "iron-notary",
            "--wait"
        ]
    );
}

#[test]
fn notarization_without_identity_is_refused_before_touching_disk() {
    let out = std::env::temp_dir().join(format!("iron-bundle-macos-refuse-{}", std::process::id()));
    let options = BundleOptions {
        notary_profile: Some("perfil".into()),
        ..BundleOptions::default()
    };
    let result = package(
        &meta(),
        &json!({}),
        Path::new("/x"),
        Path::new("/"),
        &out,
        &options,
    );
    assert!(result.is_err_and(|e| e.contains("--identity")));
    assert!(!out.exists());
}

/// On a Mac: a real `.app`, ad hoc signed, that `codesign` accepts.
#[test]
fn packages_a_signed_app_on_macos() {
    if std::env::consts::OS != "macos" {
        return;
    }
    let out = std::env::temp_dir().join(format!("iron-bundle-macos-{}", std::process::id()));
    let _ = fs::remove_dir_all(&out);
    fs::create_dir_all(&out).unwrap();
    let report = package(
        &meta(),
        &json!({ "packages": [] }),
        Path::new("/usr/bin/true"),
        Path::new("/nonexistent"),
        &out,
        &BundleOptions::default(),
    )
    .unwrap();
    let app = out.join("Demo & Co.app");
    assert_eq!(report.staging, app);
    assert!(app.join("Contents/MacOS/demo-app").is_file());
    assert!(app.join("Contents/Info.plist").is_file());
    assert!(app
        .join("Contents/Resources/THIRD_PARTY_NOTICES.md")
        .is_file());
    assert!(report.zip.is_file());
    assert!(!report.signed);
    let verify = Command::new("codesign")
        .args(["--verify", "--deep"])
        .arg(&app)
        .status()
        .unwrap();
    assert!(verify.success());
    let _ = fs::remove_dir_all(&out);
}
