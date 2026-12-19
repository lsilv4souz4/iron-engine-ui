//! Workspace guard: every workspace crate tells, in its `README.md`
//! and in the top `//!` doc of `src/lib.rs`, which other workspace crates it
//! depends on. The notice is one `**Depends on:**` sentence that names each
//! workspace dependency as `` `name` `` (regular and `[target.*]`
//! dependencies, not dev-dependencies) and no workspace crate that is not a
//! dependency. A crate without workspace dependencies says
//! `**Depends on:** no other workspace crate.`
//!
//! `Cargo.toml` is read with a tiny line-based parser: a dependency is a
//! workspace crate when its spec has `path = "…"`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const MARKER: &str = "**Depends on:**";
const NONE_TEXT: &str = "no other workspace crate";

/// Members left out of the check.
const SKIPPED: &[&str] = &[];
/// Applications, benchmarks and tools are not libraries for other apps.
const SKIPPED_PREFIXES: &[&str] = &["examples/", "benchmarks/", "tools/"];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// Strips `#` comments that are outside double quotes.
fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (index, ch) in line.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..index],
            _ => {}
        }
    }
    line
}

/// Paths listed in the root `[workspace] members = [ … ]`.
fn workspace_members(root_manifest: &str) -> Vec<String> {
    let mut members = Vec::new();
    let mut inside = false;
    for raw in root_manifest.lines() {
        let line = strip_comment(raw).trim();
        if !inside {
            if let Some(rest) = line.strip_prefix("members") {
                if rest.trim_start().starts_with('=') {
                    inside = true;
                } else {
                    continue;
                }
            } else {
                continue;
            }
        }
        members.extend(quoted_strings(line));
        if line.contains(']') {
            break;
        }
    }
    members
}

fn quoted_strings(line: &str) -> Vec<String> {
    line.split('"')
        .enumerate()
        .filter(|(index, _)| index % 2 == 1)
        .map(|(_, text)| text.to_string())
        .collect()
}

/// Value of `key = "value"` on a line, if the line sets that key.
fn string_value(line: &str, key: &str) -> Option<String> {
    let rest = line.strip_prefix(key)?.trim_start().strip_prefix('=')?;
    quoted_strings(rest).into_iter().next()
}

/// Value of `key = "…"` inside an inline table such as `{ path = "…" }`.
fn inline_value(spec: &str, key: &str) -> Option<String> {
    let inner = spec.trim().strip_prefix('{')?;
    inner
        .split(',')
        .find_map(|part| string_value(part.trim().trim_end_matches('}').trim(), key))
}

/// Whether a section header names a regular or target dependency table.
/// Returns `Some(None)` for `[dependencies]` and `Some(Some(name))` for
/// `[dependencies.name]` (also under `[target.'…']`).
fn dependency_section(header: &str) -> Option<Option<String>> {
    let inner = header.strip_prefix('[')?.strip_suffix(']')?.trim();
    let tail = if let Some(target) = inner.strip_prefix("target.") {
        let close = target.rfind(".dependencies")?;
        &target[close + 1..]
    } else {
        inner
    };
    if tail == "dependencies" {
        Some(None)
    } else {
        tail.strip_prefix("dependencies.")
            .map(|name| Some(name.trim_matches('"').to_string()))
    }
}

struct Package {
    name: String,
    path_deps: BTreeSet<String>,
}

fn parse_package(manifest: &str) -> Package {
    let mut name = String::new();
    let mut path_deps = BTreeSet::new();
    let mut in_package = false;
    let mut in_deps = false;
    // `[dependencies.name]` table being read: (key, package rename, has path).
    let mut table: Option<(String, Option<String>, bool)> = None;
    let flush = |table: &mut Option<(String, Option<String>, bool)>,
                 deps: &mut BTreeSet<String>| {
        if let Some((key, package, true)) = table.take() {
            deps.insert(package.unwrap_or(key));
        }
    };
    for raw in manifest.trim_start_matches('\u{feff}').lines() {
        let line = strip_comment(raw).trim();
        if line.starts_with('[') {
            flush(&mut table, &mut path_deps);
            in_package = line == "[package]";
            in_deps = false;
            match dependency_section(line) {
                Some(None) => in_deps = true,
                Some(Some(key)) => table = Some((key, None, false)),
                None => {}
            }
            continue;
        }
        if in_package && name.is_empty() {
            if let Some(value) = string_value(line, "name") {
                name = value;
            }
        }
        if let Some((_, package, has_path)) = table.as_mut() {
            if string_value(line, "path").is_some() {
                *has_path = true;
            }
            if let Some(value) = string_value(line, "package") {
                *package = Some(value);
            }
        }
        if in_deps {
            let Some((key, spec)) = line.split_once('=') else {
                continue;
            };
            if inline_value(spec, "path").is_some() {
                let key = key.trim().trim_matches('"').to_string();
                path_deps.insert(inline_value(spec, "package").unwrap_or(key));
            }
        }
    }
    flush(&mut table, &mut path_deps);
    Package { name, path_deps }
}

/// Content of the top `//!` block of a `lib.rs`, without the `//!` prefix.
/// Inner attributes and blank lines before the block are skipped.
fn crate_doc_lines(source: &str) -> Vec<String> {
    let source = source.trim_start_matches('\u{feff}');
    let mut lines = Vec::new();
    for raw in source.lines() {
        let line = raw.trim();
        if let Some(doc) = line.strip_prefix("//!") {
            lines.push(doc.strip_prefix(' ').unwrap_or(doc).to_string());
        } else if lines.is_empty() && (line.is_empty() || line.starts_with("#![")) {
            continue;
        } else {
            break;
        }
    }
    lines
}

/// The `**Depends on:**` sentence: from the marker to the first full stop
/// outside backticks, across the lines of its paragraph.
fn depends_sentence(lines: &[String]) -> Option<String> {
    let start = lines.iter().position(|line| line.contains(MARKER))?;
    let mut paragraph = String::new();
    for line in lines.iter().skip(start) {
        if line.trim().is_empty() {
            break;
        }
        paragraph.push_str(line.trim());
        paragraph.push(' ');
    }
    let from = paragraph.find(MARKER)? + MARKER.len();
    let text = &paragraph[from..];
    let mut in_code = false;
    let mut chars = text.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        match ch {
            '`' => in_code = !in_code,
            '.' if !in_code && chars.peek().is_none_or(|(_, next)| next.is_whitespace()) => {
                return text.get(..index).map(str::to_string);
            }
            _ => {}
        }
    }
    Some(text.to_string())
}

/// Names written as `` `name` `` in a sentence.
fn code_spans(sentence: &str) -> BTreeSet<String> {
    sentence
        .split('`')
        .enumerate()
        .filter(|(index, _)| index % 2 == 1)
        .map(|(_, text)| text.to_string())
        .collect()
}

fn check_doc(
    member: &str,
    file: &str,
    lines: &[String],
    package: &Package,
    workspace: &BTreeSet<String>,
    failures: &mut Vec<String>,
) {
    let Some(sentence) = depends_sentence(lines) else {
        failures.push(format!("{member}/{file}: no `{MARKER}` line"));
        return;
    };
    // A path dependency outside the workspace (the winit copy in
    // `third_party/`) must be named too, so "missing" looks at every name;
    // "extra" only at names of workspace crates.
    let spans = code_spans(&sentence);
    let missing: Vec<&String> = package.path_deps.difference(&spans).collect();
    let named: BTreeSet<String> = spans
        .iter()
        .filter(|name| workspace.contains(*name))
        .cloned()
        .collect();
    let extra: Vec<&String> = named.difference(&package.path_deps).collect();
    if !missing.is_empty() {
        failures.push(format!("{member}/{file}: missing {missing:?}"));
    }
    if !extra.is_empty() {
        failures.push(format!("{member}/{file}: names non-dependencies {extra:?}"));
    }
    if package.path_deps.is_empty() && !sentence.contains(NONE_TEXT) {
        failures.push(format!(
            "{member}/{file}: no workspace dependency, expected \"{MARKER} {NONE_TEXT}.\""
        ));
    }
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn every_crate_documents_its_workspace_dependencies() -> TestResult {
    let root = workspace_root();
    let members = workspace_members(&fs::read_to_string(root.join("Cargo.toml"))?);
    assert!(members.len() > 20, "members not parsed: {members:?}");

    let mut packages = Vec::new();
    for member in &members {
        let manifest = fs::read_to_string(root.join(member).join("Cargo.toml"))?;
        packages.push((member.as_str(), parse_package(&manifest)));
    }
    let workspace: BTreeSet<String> = packages.iter().map(|(_, p)| p.name.clone()).collect();
    let unnamed: Vec<&&str> = packages
        .iter()
        .filter(|(_, p)| p.name.is_empty())
        .map(|(member, _)| member)
        .collect();
    assert!(unnamed.is_empty(), "package name not parsed: {unnamed:?}");

    let mut failures = Vec::new();
    let mut checked = 0;
    for (member, package) in &packages {
        let skipped = SKIPPED.contains(member)
            || SKIPPED_PREFIXES
                .iter()
                .any(|prefix| member.starts_with(prefix));
        if skipped {
            continue;
        }
        checked += 1;
        let dir = root.join(member);
        match fs::read_to_string(dir.join("README.md")) {
            Ok(readme) => {
                let lines: Vec<String> = readme.lines().map(str::to_string).collect();
                check_doc(
                    member,
                    "README.md",
                    &lines,
                    package,
                    &workspace,
                    &mut failures,
                );
            }
            Err(_) => failures.push(format!("{member}/README.md: file missing")),
        }
        match fs::read_to_string(dir.join("src").join("lib.rs")) {
            Ok(source) => check_doc(
                member,
                "src/lib.rs",
                &crate_doc_lines(&source),
                package,
                &workspace,
                &mut failures,
            ),
            Err(_) => failures.push(format!("{member}/src/lib.rs: file missing")),
        }
    }
    assert!(checked > 20, "only {checked} crates checked");
    assert!(
        failures.is_empty(),
        "{} dependency notice problem(s):\n{}",
        failures.len(),
        failures.join("\n")
    );
    Ok(())
}

/// The layer of every library crate. Dependencies point down: a crate may use
/// its own layer or a lower one, never a higher one. A crate that is not in
/// this table fails the test, so a new crate gets a layer when it is added.
const LAYERS: &[(&str, u8)] = &[
    // 0 Foundation
    ("iron-engine-runtime", 0),
    ("iron-thread-store", 0),
    ("iron-semantics", 0),
    ("md3-design", 0),
    ("md3-icons", 0),
    ("md3-icons-outlined", 0),
    ("md3-icons-rounded", 0),
    ("md3-icons-sharp", 0),
    ("md3-fonts", 0),
    ("iron-wasm-test", 0),
    // 1 Platform
    ("iron-platform", 1),
    ("iron-platform-windows", 1),
    ("iron-platform-macos", 1),
    ("iron-platform-linux", 1),
    ("iron-platform-unix", 1),
    ("iron-platform-android", 1),
    ("iron-platform-ios", 1),
    ("iron-platform-web", 1),
    ("iron-platform-detect", 1),
    ("iron-webview-core", 1),
    ("iron-webview-windows", 1),
    ("iron-webview-macos", 1),
    ("iron-webview-linux", 1),
    ("iron-webview-web", 1),
    // 2 Core
    ("iron-engine-core", 2),
    ("iron-layout", 2),
    ("iron-text", 2),
    ("iron-security", 2),
    ("iron-gpu-wgpu", 2),
    ("iron-gpu-cache", 2),
    ("iron-gpu-d3d11", 2),
    ("iron-scene3d", 2),
    ("iron-video", 2),
    // 3 Widgets
    ("iron-controls", 3),
    ("iron-components-data", 3),
    ("iron-components-document", 3),
    ("iron-components", 3),
    ("md3-charts", 3),
    ("iron-webview", 3),
    // 4 Hosts
    ("iron-host-winit", 4),
    ("iron-host-web", 4),
    // 5 Facades and bindings
    ("iron-engine-ui", 5),
    ("iron-ffi", 5),
    ("iron-js", 5),
    ("iron-mcp", 5),
    ("iron-web", 5),
    ("iron-router", 5),
    ("iron-export", 5),
];

/// Upward edges accepted on purpose, with the reason. Empty for now.
const UPWARD_EXCEPTIONS: &[(&str, &str, &str)] = &[];

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn every_dependency_points_down_the_layers() -> TestResult {
    let root = workspace_root();
    let members = workspace_members(&fs::read_to_string(root.join("Cargo.toml"))?);
    let layer = |name: &str| LAYERS.iter().find(|(n, _)| *n == name).map(|(_, l)| *l);
    let mut failures = Vec::new();
    let mut checked = 0;
    for member in &members {
        if SKIPPED_PREFIXES.iter().any(|p| member.starts_with(p)) {
            continue;
        }
        let package = parse_package(&fs::read_to_string(root.join(member).join("Cargo.toml"))?);
        let Some(own) = layer(&package.name) else {
            failures.push(format!("{}: no layer in LAYERS", package.name));
            continue;
        };
        checked += 1;
        for dep in &package.path_deps {
            let Some(theirs) = layer(dep) else {
                continue; // reported on its own line
            };
            let excepted = UPWARD_EXCEPTIONS
                .iter()
                .any(|(from, to, _)| *from == package.name && to == dep);
            if theirs > own && !excepted {
                failures.push(format!(
                    "{} (layer {own}) depends on {dep} (layer {theirs})",
                    package.name
                ));
            }
        }
    }
    assert!(checked > 30, "only {checked} crates checked");
    let stale: Vec<_> = LAYERS
        .iter()
        .filter(|(name, _)| {
            !members.iter().any(|m| {
                fs::read_to_string(root.join(m).join("Cargo.toml"))
                    .map(|t| parse_package(&t).name == *name)
                    .unwrap_or(false)
            })
        })
        .collect();
    assert!(
        stale.is_empty(),
        "LAYERS names crates that are gone: {stale:?}"
    );
    assert!(
        failures.is_empty(),
        "{} layer problem(s):\n{}",
        failures.len(),
        failures.join("\n")
    );
    Ok(())
}

#[test]
fn parser_reads_path_dependencies_of_every_table_kind() {
    let manifest = r#"
[package]
name = "demo"

[dependencies]
iron-engine-core = { path = "../iron-engine-core", version = "0.1" } # comment
serde = { version = "1" }
renamed = { package = "md3-color", path = "../md3-color", optional = true }

[target.'cfg(target_os = "android")'.dependencies]
iron-platform-android = { path = "../iron-platform-android" }

[target.'cfg(windows)'.dependencies.iron-platform-windows]
path = "../iron-platform-windows"

[dev-dependencies]
iron-design = { path = "../iron-design" }
"#;
    let package = parse_package(manifest);
    assert_eq!(package.name, "demo");
    let expected: BTreeSet<String> = [
        "iron-engine-core",
        "md3-color",
        "iron-platform-android",
        "iron-platform-windows",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    assert_eq!(package.path_deps, expected);
}

#[test]
fn depends_sentence_stops_at_the_first_full_stop() {
    let lines: Vec<String> = [
        "Intro.",
        "",
        "**Depends on:** `iron-engine-core` (scene, see `a.b`), `md3-color`",
        "(colors). Moved out of `iron-components`.",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    let sentence = depends_sentence(&lines).unwrap_or_default();
    let names = code_spans(&sentence);
    assert!(names.contains("iron-engine-core") && names.contains("md3-color"));
    assert!(!names.contains("iron-components"), "{sentence}");
}

/// The facade's window host, renderer and video
/// frames are optional (feature `native-host`, on by default), and the JS
/// bindings build the facade without them: no winit, wgpu or Vulkan bridge
/// in a wasm module that has no host of its own.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn the_js_bindings_build_the_facade_without_the_native_host() -> TestResult {
    let root = workspace_root();
    let facade = fs::read_to_string(root.join("crates/iron-engine-ui/Cargo.toml"))?;
    let line = |text: &str, dep: &str| {
        text.lines()
            .map(strip_comment)
            .find(|l| l.trim_start().starts_with(&format!("{dep} =")))
            .map(str::to_owned)
            .unwrap_or_default()
    };
    for dep in ["iron-host-winit", "iron-gpu-wgpu", "iron-video"] {
        assert!(
            line(&facade, dep).contains("optional = true"),
            "{dep} must be optional in the facade: {}",
            line(&facade, dep)
        );
    }
    let default = line(&facade, "default");
    assert!(
        default.contains("\"native-host\""),
        "native-host on by default: {default}"
    );
    let js = fs::read_to_string(root.join("crates/iron-js/Cargo.toml"))?;
    let facade_dep = line(&js, "iron-engine-ui");
    assert!(
        facade_dep.contains("default-features = false"),
        "{facade_dep}"
    );
    for host in [
        "native-host",
        "native-accessibility",
        "inspector",
        "scene3d",
        "mcp",
    ] {
        assert!(
            !facade_dep.contains(&format!("\"{host}\"")),
            "iron-js turns on {host}: {facade_dep}"
        );
    }
    Ok(())
}
