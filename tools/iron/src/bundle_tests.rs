#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use super::*;
use serde_json::json;

/// Unique scratch folder per test, emptied before use.
fn scratch(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("iron-bundle-test-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// `cargo metadata`-like JSON: `demo-app` (bin + [package.metadata.iron]) and `dep-x`.
fn fake_metadata(root: &Path) -> Value {
    let demo_manifest = root.join("demo-app").join("Cargo.toml");
    let dep_manifest = root.join("dep-x").join("Cargo.toml");
    json!({
        "packages": [
            {
                "name": "demo-app",
                "version": "1.2.3-beta",
                "id": "demo-app 1.2.3-beta (path+file:///demo-app)",
                "manifest_path": demo_manifest.to_string_lossy(),
                "license": "MIT",
                "description": "Demo application",
                "targets": [
                    { "name": "demo-app", "kind": ["bin"] }
                ],
                "metadata": {
                    "iron": {
                        "name": "Demo App",
                        "publisher": "Iron Dev",
                        "icon": "icon.png",
                        "file_associations": [
                            { "extension": ".project", "description": "Projeto Demo" }
                        ],
                        "shortcut": true
                    }
                }
            },
            {
                "name": "dep-x",
                "version": "0.1.0",
                "id": "dep-x 0.1.0 (registry+https://example.invalid)",
                "manifest_path": dep_manifest.to_string_lossy(),
                "license": "MIT",
                "targets": [
                    { "name": "dep_x", "kind": ["lib"] }
                ],
                "metadata": null
            }
        ],
        "workspace_members": ["demo-app 1.2.3-beta (path+file:///demo-app)"],
        "workspace_root": root.to_string_lossy(),
        "target_directory": root.join("out-target").to_string_lossy()
    })
}

/// Creates the files of the fake packages (icon, license files of dep-x).
fn fake_tree(root: &Path) {
    let demo = root.join("demo-app");
    let dep = root.join("dep-x");
    fs::create_dir_all(&demo).unwrap();
    fs::create_dir_all(&dep).unwrap();
    fs::write(demo.join("Cargo.toml"), "[package]\n").unwrap();
    fs::write(dep.join("Cargo.toml"), "[package]\n").unwrap();
    fs::write(demo.join("icon.png"), placeholder_png()).unwrap();
    fs::write(dep.join("LICENSE-MIT"), "MIT license text").unwrap();
    fs::write(dep.join("README"), "not a license").unwrap();
}

fn demo_meta(root: &Path) -> AppMeta {
    let metadata = fake_metadata(root);
    let pkg = select_package(&metadata, Some("demo-app"), None).unwrap();
    app_meta(pkg, None).unwrap()
}

#[test]
fn parse_args_reads_all_flags() {
    let args = strings(&[
        "-p",
        "demo-app",
        "--bin",
        "demo-bin",
        "--release-min",
        "--sign",
        "cert.pfx",
        "--sign-password-env",
        "CERT_PASS",
        "--out",
        "out-dir",
        "--exe",
        "app.exe",
        "--sdk-bin",
        "sdk/bin",
        "--no-installer",
    ]);
    let o = parse_args(&args).unwrap();
    assert_eq!(o.package.as_deref(), Some("demo-app"));
    assert_eq!(o.bin.as_deref(), Some("demo-bin"));
    assert!(o.release_min);
    assert_eq!(o.sign, Some(PathBuf::from("cert.pfx")));
    assert_eq!(o.sign_password_env.as_deref(), Some("CERT_PASS"));
    assert_eq!(o.out, Some(PathBuf::from("out-dir")));
    assert_eq!(o.exe, Some(PathBuf::from("app.exe")));
    assert_eq!(o.sdk_bin, Some(PathBuf::from("sdk/bin")));
    assert!(o.no_installer);

    let back = parse_args(&strings(&["--release-min", "--release"])).unwrap();
    assert!(!back.release_min, "--release restores the default");
}

#[test]
fn parse_args_rejects_unknown_flag_and_missing_value() {
    let unknown = parse_args(&strings(&["--wat"])).unwrap_err();
    assert!(unknown.contains("--wat"), "{unknown}");

    let missing = parse_args(&strings(&["-p"])).unwrap_err();
    assert!(missing.contains("needs a value"), "{missing}");
    assert!(missing.contains("-p"), "{missing}");
}

#[test]
fn four_part_version_pads_and_strips_prerelease() {
    assert_eq!(four_part_version("1.2.3-beta"), "1.2.3.0");
    assert_eq!(four_part_version("2"), "2.0.0.0");
    assert_eq!(four_part_version("1.2.3.4"), "1.2.3.4");
    assert_eq!(four_part_version("0.1.0+build.7"), "0.1.0.0");
}

#[test]
fn app_meta_reads_iron_metadata() {
    let root = scratch("app_meta");
    fake_tree(&root);
    let meta = demo_meta(&root);
    assert_eq!(meta.package, "demo-app");
    assert_eq!(meta.name, "Demo App");
    assert_eq!(meta.publisher, "CN=Iron Dev");
    assert_eq!(meta.publisher_display, "Iron Dev");
    assert_eq!(meta.identifier, "Demo-App");
    assert_eq!(meta.version, "1.2.3.0");
    assert_eq!(meta.exe_name, "demo-app.exe");
    assert!(meta.shortcut);
    assert_eq!(meta.file_associations.len(), 1);
    assert_eq!(meta.file_associations[0].extension, "project");
    assert_eq!(meta.file_associations[0].description, "Projeto Demo");
    assert_eq!(meta.icon, Some(root.join("demo-app").join("icon.png")));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn app_meta_without_bin_is_an_error() {
    let mut metadata = fake_metadata(Path::new("C:/nowhere"));
    metadata["packages"][0]["targets"] = json!([{ "name": "demo-app", "kind": ["lib"] }]);
    let pkg = select_package(&metadata, Some("demo-app"), None).unwrap();
    let err = app_meta(pkg, None).unwrap_err();
    assert!(err.contains("has no binary"), "{err}");
}

#[test]
fn appx_manifest_has_identity_and_extensions() {
    let root = scratch("appx_manifest");
    fake_tree(&root);
    let meta = demo_meta(&root);
    let xml = appx_manifest(&meta);
    assert!(xml.contains(r#"Name="Demo-App""#), "{xml}");
    assert!(xml.contains(r#"Publisher="CN=Iron Dev""#), "{xml}");
    assert!(xml.contains(r#"Version="1.2.3.0""#), "{xml}");
    assert!(xml.contains(r#"Executable="demo-app.exe""#), "{xml}");
    assert!(
        xml.contains("<uap:FileType>.project</uap:FileType>"),
        "{xml}"
    );
    assert!(xml.contains("runFullTrust"), "{xml}");
    assert!(
        !xml.contains("AppListEntry"),
        "an active shortcut does not hide the app"
    );

    let mut hidden = meta.clone();
    hidden.shortcut = false;
    assert!(appx_manifest(&hidden).contains(r#"AppListEntry="none""#));

    let mut escaped = meta;
    escaped.name = "Tom & Jerry".into();
    let xml = appx_manifest(&escaped);
    assert!(xml.contains("Tom &amp; Jerry"), "{xml}");
    assert!(!xml.contains("Tom & Jerry"), "{xml}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn find_sdk_picks_newest_version() {
    let root = scratch("find_sdk");
    let bin = root.join("bin");
    let old = bin.join("10.0.17134.0").join("x64");
    let new = bin.join("10.0.26100.0").join("x64");
    fs::create_dir_all(&old).unwrap();
    fs::create_dir_all(&new).unwrap();
    fs::write(old.join("makeappx.exe"), b"").unwrap();
    fs::write(new.join("makeappx.exe"), b"").unwrap();
    fs::write(new.join("signtool.exe"), b"").unwrap();

    let tools = find_sdk(std::slice::from_ref(&bin));
    assert_eq!(tools.makeappx, Some(new.join("makeappx.exe")));
    assert_eq!(tools.signtool, Some(new.join("signtool.exe")));

    let empty = root.join("empty");
    fs::create_dir_all(&empty).unwrap();
    assert_eq!(find_sdk(&[empty]), SdkTools::default());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn package_writes_portable_and_msix_layouts() {
    let root = scratch("package_layouts");
    fake_tree(&root);
    let exe = root.join("fake").join("demo-app.exe");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::write(&exe, b"MZ fake executable").unwrap();
    let out = root.join("out");
    fs::create_dir_all(&out).unwrap();
    let meta = demo_meta(&root);
    let options = BundleOptions {
        no_installer: true,
        ..Default::default()
    };
    let report = package(
        &meta,
        &fake_metadata(&root),
        &exe,
        &root,
        &out,
        &options,
        &SdkTools::default(),
    )
    .unwrap();

    let staging = out.join("demo-app-1.2.3.0");
    assert_eq!(report.staging, staging);
    assert!(staging.join("demo-app.exe").is_file());
    assert!(staging.join("icon.png").is_file());
    let notices = fs::read_to_string(staging.join("THIRD_PARTY_NOTICES.md")).unwrap();
    assert!(notices.contains("dep-x 0.1.0"), "{notices}");
    assert!(staging.join("licenses/dep-x-0.1.0/LICENSE-MIT").is_file());
    assert!(!staging.join("licenses/dep-x-0.1.0/README").exists());

    let bytes = fs::read(&report.zip).unwrap();
    let names = zip::list_names(&bytes);
    assert!(
        names.contains(&"demo-app-1.2.3.0/demo-app.exe".to_owned()),
        "{names:?}"
    );

    let layout = out.join("demo-app-1.2.3.0-msix");
    assert_eq!(report.msix_layout, layout);
    assert!(layout.join("AppxManifest.xml").is_file());
    for asset in [
        "StoreLogo.png",
        "Square150x150Logo.png",
        "Square44x44Logo.png",
    ] {
        assert!(layout.join("Assets").join(asset).is_file(), "{asset}");
    }
    assert!(report.msix.is_none());
    assert!(!report.signed);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn package_without_sdk_notes_missing_makeappx() {
    let root = scratch("package_no_sdk");
    fake_tree(&root);
    let exe = root.join("demo-app.exe");
    fs::write(&exe, b"MZ fake executable").unwrap();
    let out = root.join("out");
    fs::create_dir_all(&out).unwrap();
    let meta = demo_meta(&root);
    let report = package(
        &meta,
        &fake_metadata(&root),
        &exe,
        &root,
        &out,
        &BundleOptions::default(),
        &SdkTools::default(),
    )
    .unwrap();
    assert!(report.msix.is_none());
    assert!(report.zip.is_file());
    let note = report.notes.join("\n");
    assert!(note.contains("makeappx"), "{note}");
    assert!(note.contains("Windows SDK"), "{note}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn package_with_sign_but_no_signtool_is_not_signed() {
    let root = scratch("package_sign");
    fake_tree(&root);
    let exe = root.join("demo-app.exe");
    fs::write(&exe, b"MZ fake executable").unwrap();
    let out = root.join("out");
    fs::create_dir_all(&out).unwrap();
    let meta = demo_meta(&root);
    let options = BundleOptions {
        sign: Some(PathBuf::from("cert.pfx")),
        no_installer: true,
        ..Default::default()
    };
    let report = package(
        &meta,
        &fake_metadata(&root),
        &exe,
        &root,
        &out,
        &options,
        &SdkTools::default(),
    )
    .unwrap();
    assert!(!report.signed);
    assert!(
        report.notes.join("\n").contains("signtool"),
        "{:?}",
        report.notes
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn placeholder_png_is_a_valid_png() {
    let png = placeholder_png();
    assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    // IHDR: length (4) + "IHDR" (4) + 13 data bytes + CRC (4), starting at byte 8.
    assert_eq!(&png[8..12], &13_u32.to_be_bytes());
    assert_eq!(&png[12..16], b"IHDR");
    let crc = u32::from_be_bytes([png[29], png[30], png[31], png[32]]);
    assert_eq!(crc, zip::crc32(&png[12..29]));
    // Width and height are both 1.
    assert_eq!(&png[16..24], &[0, 0, 0, 1, 0, 0, 0, 1]);
}

/// Creates the fake asset packages `md3-icons` and `md3-fonts` under `ext`
/// (an "external" folder, outside the app) and returns their metadata entries.
fn external_asset_packages(ext: &Path) -> Vec<Value> {
    let icons = ext.join("md3-icons");
    let symbols = icons.join("assets").join("material-symbols");
    fs::create_dir_all(&symbols).unwrap();
    fs::write(icons.join("Cargo.toml"), "[package]\n").unwrap();
    fs::write(symbols.join("LICENSE"), "Apache License 2.0").unwrap();
    fs::write(symbols.join("provenance.json"), "{}").unwrap();
    fs::write(symbols.join("Outlined.ttf"), b"dummy font").unwrap();

    let fonts = ext.join("md3-fonts");
    let roboto = fonts.join("assets").join("roboto");
    fs::create_dir_all(&roboto).unwrap();
    fs::write(fonts.join("Cargo.toml"), "[package]\n").unwrap();
    fs::write(roboto.join("OFL.txt"), "SIL Open Font License").unwrap();
    fs::write(roboto.join("provenance.json"), "{}").unwrap();

    vec![
        json!({
            "name": "md3-icons",
            "version": "0.1.0",
            "id": "md3-icons 0.1.0 (path+file:///external/md3-icons)",
            "manifest_path": icons.join("Cargo.toml").to_string_lossy(),
            "targets": [{ "name": "md3_icons", "kind": ["lib"] }],
            "metadata": null
        }),
        json!({
            "name": "md3-fonts",
            "version": "0.1.0",
            "id": "md3-fonts 0.1.0 (path+file:///external/md3-fonts)",
            "manifest_path": fonts.join("Cargo.toml").to_string_lossy(),
            "targets": [{ "name": "md3_fonts", "kind": ["lib"] }],
            "metadata": null
        }),
    ]
}

#[test]
fn parse_args_accepts_manifest_path_and_directory_flag() {
    let args = strings(&["--manifest-path", "a/Cargo.toml"]);
    assert_eq!(
        parse_args(&args).unwrap().manifest_path,
        Some(PathBuf::from("a/Cargo.toml"))
    );
    let args = strings(&["-C", "dir"]);
    assert_eq!(
        parse_args(&args).unwrap().manifest_path,
        Some(PathBuf::from("dir").join("Cargo.toml"))
    );
}

#[test]
fn bundled_asset_licenses_finds_icons_and_font_licenses() {
    let root = scratch("asset_licenses");
    let ext = root.join("external");
    let packages = external_asset_packages(&ext);
    let metadata = json!({
        "packages": packages,
        "workspace_members": [],
        "workspace_root": root.join("app").to_string_lossy(),
    });

    let assets = bundled_asset_licenses(&metadata);
    let names: Vec<&str> = assets.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, vec!["material-symbols", "fonts-roboto"]);

    let file_names = |a: &AssetLicense| -> Vec<String> {
        a.files
            .iter()
            .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    };
    assert_eq!(
        file_names(&assets[0]),
        vec!["LICENSE".to_owned(), "provenance.json".to_owned()]
    );
    assert_eq!(
        file_names(&assets[1]),
        vec!["OFL.txt".to_owned(), "provenance.json".to_owned()]
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn package_bundles_external_asset_licenses_without_local_md3_icons() {
    let root = scratch("s16_package");
    let app = root.join("app");
    fake_tree(&app);
    let ext = root.join("external");
    let mut metadata = fake_metadata(&app);
    metadata["packages"]
        .as_array_mut()
        .unwrap()
        .extend(external_asset_packages(&ext));

    let exe = root.join("fake").join("demo-app.exe");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::write(&exe, b"MZ fake executable").unwrap();
    let out = root.join("out");
    fs::create_dir_all(&out).unwrap();
    let meta = demo_meta(&app);
    let options = BundleOptions {
        no_installer: true,
        ..Default::default()
    };
    let report = package(
        &meta,
        &metadata,
        &exe,
        &app,
        &out,
        &options,
        &SdkTools::default(),
    )
    .unwrap();

    let licenses = report.staging.join("licenses");
    assert!(licenses.join("material-symbols").join("LICENSE").is_file());
    assert!(licenses
        .join("material-symbols")
        .join("provenance.json")
        .is_file());
    assert!(!licenses
        .join("material-symbols")
        .join("Outlined.ttf")
        .exists());
    assert!(licenses.join("fonts-roboto").join("OFL.txt").is_file());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn package_copies_icons_out_files_to_subset_licenses() {
    let root = scratch("icons_out_package");
    fake_tree(&root);
    let exe = root.join("fake").join("demo-app.exe");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::write(&exe, b"MZ fake executable").unwrap();
    let icons_out = root.join("assets").join("icons");
    fs::create_dir_all(&icons_out).unwrap();
    fs::write(icons_out.join("LICENSE"), "Apache License 2.0").unwrap();
    fs::write(icons_out.join("provenance.json"), "{}").unwrap();
    fs::write(icons_out.join("icons.lock"), "home U+E88A\n").unwrap();
    let out = root.join("out");
    fs::create_dir_all(&out).unwrap();

    let mut meta = demo_meta(&root);
    meta.icons_out = Some(icons_out);
    let options = BundleOptions {
        no_installer: true,
        ..Default::default()
    };
    let report = package(
        &meta,
        &fake_metadata(&root),
        &exe,
        &root,
        &out,
        &options,
        &SdkTools::default(),
    )
    .unwrap();

    let target = report
        .staging
        .join("licenses")
        .join("material-symbols-subset");
    assert!(target.join("LICENSE").is_file());
    assert!(target.join("icons.lock").is_file());
    assert!(target.join("provenance.json").is_file());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn real_cargo_metadata_fixture_resolves_md3_icons_and_generates_subset() {
    let root = scratch("real_cargo");
    let app = root.join("ext-app");
    fs::create_dir_all(app.join("src")).unwrap();
    fs::write(app.join("src").join("main.rs"), "fn main() {}\n").unwrap();

    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/md3-icons");
    let canonical = fs::canonicalize(&crate_dir).unwrap();
    let dep_path = canonical
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");
    fs::write(
        app.join("Cargo.toml"),
        format!(
            "[package]\nname = \"ext-app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
             [dependencies]\nmd3-icons = {{ path = \"{dep_path}\" }}\n\n[workspace]\n"
        ),
    )
    .unwrap();
    fs::write(app.join("icons.toml"), "include = [\"home\"]\n").unwrap();

    let manifest = app.join("Cargo.toml");
    let metadata = cargo_metadata(Some(&manifest)).unwrap();
    let pkg = select_package(&metadata, None, Some(&manifest)).unwrap();
    assert_eq!(pkg["name"], "ext-app");

    let dir = package_dir(&metadata, "md3-icons").unwrap();
    assert_eq!(fs::canonicalize(&dir).unwrap(), canonical);

    let report = crate::icons::generate_for(&metadata, pkg).unwrap();
    assert!(report.names.iter().any(|n| n == "home"));
    assert!(app
        .join("assets")
        .join("icons")
        .join("material-symbols-subset-outlined.ttf")
        .is_file());
    let _ = fs::remove_dir_all(&root);
}
