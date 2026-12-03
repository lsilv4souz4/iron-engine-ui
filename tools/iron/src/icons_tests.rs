#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use super::*;
use md3_icons::subset::SfntFont;

/// Unique fixture folder per test (process id), emptied before use.
fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("iron-icons-test-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn notices_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/md3-icons/assets/material-symbols")
}

fn symbols_dir() -> SymbolAssets {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates");
    SymbolAssets::new(
        notices_dir(),
        ["outlined", "rounded", "sharp"].map(|s| Some(crates.join(format!("md3-icons-{s}")))),
    )
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// App source with the four usage forms the scanner knows. Line 5 holds the unknown name.
const MAIN_RS: &str = r#"fn main() {
    let a = Button::new().with_symbol("add");
    let b = Md3IconButton::symbol("movie_edit");
    let c = icons::VIDEO_LIBRARY;
    let d = Md3IconButton::new().with_symbol("not_a_real_icon");
}
"#;

#[test]
fn generate_builds_subset_fonts_and_support_files() {
    let app = fixture("generate");
    fs::create_dir_all(app.join("src")).unwrap();
    fs::write(app.join("src").join("main.rs"), MAIN_RS).unwrap();
    fs::write(
        app.join(MANIFEST),
        "include = [\"home\"]\nexclude = [\"star\"]\nstyles = [\"outlined\", \"rounded\"]\n",
    )
    .unwrap();
    let manifest = read_manifest(&app).unwrap();
    let report = generate(&app, &manifest, &symbols_dir()).unwrap();

    let out = app.join("assets").join("icons");
    assert_eq!(report.out, out);
    for style in ["outlined", "rounded"] {
        let path = out.join(format!("material-symbols-subset-{style}.ttf"));
        assert!(path.is_file(), "{}", path.display());
        let bytes = fs::read(&path).unwrap();
        assert!(bytes.len() < 300_000, "{style}: {} bytes", bytes.len());
        assert_eq!(&bytes[..4], &[0, 1, 0, 0], "{style}: not a TrueType font");
    }

    for name in ["add", "movie_edit", "video_library", "home", "close"] {
        assert!(
            report.names.iter().any(|n| n == name),
            "{name} missing from {:?}",
            report.names
        );
    }
    assert!(!report.names.iter().any(|n| n == "star"));
    assert!(
        report
            .unknown
            .iter()
            .any(|u| u.contains("src") && u.contains("main.rs:5") && u.contains("not_a_real_icon")),
        "{:?}",
        report.unknown
    );

    let md3 = notices_dir();
    for file in ["LICENSE", "provenance.json"] {
        let copied = fs::read(out.join(file)).unwrap();
        let original = fs::read(md3.join(file)).unwrap();
        assert_eq!(copied, original, "{file} differs");
    }

    let lock = fs::read_to_string(out.join("icons.lock")).unwrap();
    assert!(lock.lines().any(|l| l.starts_with("home U+")), "{lock}");

    let register = fs::read_to_string(out.join("register.rs")).unwrap();
    assert!(
        register
            .contains("register_font(include_bytes!(\"material-symbols-subset-outlined.ttf\"))"),
        "{register}"
    );
    assert!(
        register.contains("register_font(include_bytes!(\"material-symbols-subset-rounded.ttf\"))"),
        "{register}"
    );

    let outlined = fs::read(out.join("material-symbols-subset-outlined.ttf")).unwrap();
    let font = SfntFont::parse(&outlined).unwrap();
    let add = find_symbol("add").unwrap().codepoint;
    let search = find_symbol("search").unwrap().codepoint;
    assert_ne!(font.glyph_id(add).unwrap(), 0);
    assert_eq!(font.glyph_id(search).unwrap(), 0);

    let _ = fs::remove_dir_all(&app);
}

#[test]
fn read_manifest_defaults_without_file_and_errors_on_bad_file() {
    let dir = fixture("manifest");
    assert_eq!(read_manifest(&dir).unwrap(), IconManifest::default());

    fs::write(dir.join(MANIFEST), "styles = [\"bold\"]\n").unwrap();
    assert!(read_manifest(&dir).is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parse_args_reads_directory_and_manifest_path_flags() {
    let o = parse_args(&strings(&["-C", "some/dir"])).unwrap();
    assert_eq!(
        o.manifest_path,
        Some(PathBuf::from("some/dir").join("Cargo.toml"))
    );

    let o = parse_args(&strings(&["--manifest-path", "x/Cargo.toml", "-p", "app"])).unwrap();
    assert_eq!(o.manifest_path, Some(PathBuf::from("x/Cargo.toml")));
    assert_eq!(o.package.as_deref(), Some("app"));
}

#[test]
fn parse_args_rejects_unknown_flag_and_missing_value() {
    assert!(parse_args(&strings(&["--nope"])).is_err());
    assert!(parse_args(&strings(&["-C"])).is_err());
}
