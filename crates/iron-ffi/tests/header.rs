//! Checks that `include/iron_ffi.h` matches the Rust ABI in `src/abi.rs`:
//! the same functions (names and parameter counts), the same constants and
//! a C example that builds and runs against the library. The comparisons
//! work on the source text; `hello_example_runs_headless` needs a C
//! toolchain (`cl` via PATH or vcvars64.bat, or `cc`) and is skipped with a
//! notice only when none is installed.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::process::Command;

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn header_text() -> String {
    let text = read(&crate_dir().join("include").join("iron_ffi.h"));
    assert!(!text.is_empty(), "include/iron_ffi.h is missing or empty");
    text
}

fn abi_text() -> String {
    let text = read(&crate_dir().join("src").join("abi.rs"));
    assert!(!text.is_empty(), "src/abi.rs is missing or empty");
    text
}

/// Counts the parameters of a parameter list (the text between the
/// parentheses). `void` and an empty list both mean zero.
fn count_params(params: &str) -> usize {
    let trimmed = params.trim();
    if trimmed.is_empty() || trimmed == "void" {
        return 0;
    }
    let mut depth = 0i32;
    let mut current_empty = true;
    let mut count = 0usize;
    for ch in trimmed.chars() {
        match ch {
            '(' | '<' | '[' => depth += 1,
            ')' | '>' | ']' => depth -= 1,
            ',' if depth == 0 => {
                if !current_empty {
                    count += 1;
                }
                current_empty = true;
                continue;
            }
            _ => {}
        }
        if !ch.is_whitespace() {
            current_empty = false;
        }
    }
    if !current_empty {
        count += 1;
    }
    count
}

/// `(name, parameter count)` of each `pub ... extern "C" fn NAME(...)`.
fn rust_functions(src: &str) -> Vec<(String, usize)> {
    let needle = "extern \"C\" fn ";
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(pos) = src[from..].find(needle) {
        let at = from + pos;
        let after = at + needle.len();
        from = after;
        let line_start = src[..at].rfind('\n').map_or(0, |i| i + 1);
        if !src[line_start..at].trim_start().starts_with("pub") {
            continue;
        }
        let rest = &src[after..];
        let Some(open) = rest.find('(') else {
            continue;
        };
        let name = rest[..open].trim().to_owned();
        let mut depth = 0i32;
        let mut close = None;
        for (i, b) in rest.bytes().enumerate().skip(open) {
            match b {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(close) = close else {
            continue;
        };
        out.push((name, count_params(&rest[open + 1..close])));
    }
    out
}

/// `(name, value)` of each `pub const IRON_...: T = N;` in the Rust source.
fn rust_consts(src: &str) -> Vec<(String, String)> {
    src.lines()
        .filter_map(|line| {
            let t = line.trim();
            let rest = t.strip_prefix("pub const ")?;
            if !rest.starts_with("IRON_") {
                return None;
            }
            let name = rest.split(':').next()?.trim().to_owned();
            let value = rest.rsplit('=').next()?.trim().trim_end_matches(';').trim();
            Some((name, value.to_owned()))
        })
        .collect()
}

/// `(name, parameter count)` of each prototype in the header. Prototypes are
/// single lines that start with a type; comments and directives are skipped.
fn header_functions(h: &str) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    for line in h.lines() {
        let t = line.trim_start();
        if t.is_empty()
            || t.starts_with("/*")
            || t.starts_with('*')
            || t.starts_with("//")
            || t.starts_with('#')
            || t.starts_with("typedef")
        {
            continue;
        }
        let Some(start) = t.find("iron_") else {
            continue;
        };
        let prev_ok = start == 0 || matches!(t.as_bytes()[start - 1], b' ' | b'*');
        if !prev_ok {
            continue;
        }
        let rest = &t[start..];
        let Some(open) = rest.find('(') else {
            continue;
        };
        let name = &rest[..open];
        if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            continue;
        }
        let Some(close) = rest.rfind(')') else {
            continue;
        };
        out.push((name.to_owned(), count_params(&rest[open + 1..close])));
    }
    out
}

/// True when the header has `#define NAME VALUE` or `NAME = VALUE` (with an
/// optional trailing comma, as in an enum).
fn header_defines(h: &str, name: &str, value: &str) -> bool {
    h.lines().any(|line| {
        let normalized = line.replace(['=', ','], " ");
        let tokens: Vec<&str> = normalized.split_whitespace().collect();
        let rest: &[&str] = if tokens.first() == Some(&"#define") {
            &tokens[1..]
        } else {
            &tokens
        };
        rest.len() >= 2 && rest[0] == name && rest[1] == value
    })
}

#[test]
fn every_rust_function_has_a_matching_prototype_and_back() {
    let header = header_text();
    let abi = abi_text();
    let rust = rust_functions(&abi);
    let c = header_functions(&header);
    assert!(
        !rust.is_empty(),
        "no extern \"C\" functions found in abi.rs"
    );
    assert!(!c.is_empty(), "no prototypes found in the header");

    for (name, _) in &rust {
        assert!(
            c.iter().any(|(n, _)| n == name),
            "`{name}` is exported by abi.rs but has no prototype in iron_ffi.h"
        );
    }
    for (name, _) in &c {
        assert!(
            rust.iter().any(|(n, _)| n == name),
            "`{name}` is declared in iron_ffi.h but not exported by abi.rs"
        );
    }
}

#[test]
fn parameter_counts_match() {
    let header = header_text();
    let abi = abi_text();
    let rust = rust_functions(&abi);
    let c = header_functions(&header);
    for (name, rust_count) in &rust {
        let Some((_, c_count)) = c.iter().find(|(n, _)| n == name) else {
            continue; // reported by the previous test
        };
        assert_eq!(
            rust_count, c_count,
            "parameter count of `{name}` differs: abi.rs has {rust_count}, header has {c_count}"
        );
    }
}

#[test]
fn every_rust_constant_is_defined_in_the_header_with_the_same_value() {
    let header = header_text();
    let abi = abi_text();
    let consts = rust_consts(&abi);
    assert!(!consts.is_empty(), "no IRON_ constants found in abi.rs");
    for (name, value) in &consts {
        assert!(
            header_defines(&header, name, value),
            "`{name} = {value}` from abi.rs is not defined with that value in iron_ffi.h"
        );
    }
}

#[test]
fn header_has_the_abi_version_and_event_struct() {
    let header = header_text();
    assert!(header_defines(&header, "IRON_ABI_VERSION", "1"));
    assert!(
        header.contains("#ifndef IRON_FFI_H"),
        "include guard missing"
    );
    assert!(header.contains("#include <stdint.h>"));
    assert!(header.contains("#include <stddef.h>"));
    assert!(header.contains("extern \"C\""), "C++ guard missing");
    assert!(header.contains("typedef struct IronApp IronApp;"));
    assert!(header.contains("typedef int IronStatus;"));
    assert!(header.contains("uint32_t kind;"));
    assert!(header.contains("const char *source;"));
    assert!(header.contains("const char *action;"));
    assert!(header.contains("const char *value;"));
    assert!(header.contains(
        "typedef void (*IronEventCallback)(IronApp *app, const IronEvent *event, void *user_data);"
    ));
}

/// The files Cargo made for the library of `package` and its dependencies, one
/// list per crate, the library last. Asked of Cargo (its JSON messages): where
/// it keeps them inside `target/` is its own business and changed in 1.100.
fn cargo_artifacts(package: &str) -> Vec<Vec<PathBuf>> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command.args(["build", "--lib", "--message-format=json", "-p", package]);
    // A relative `CARGO_TARGET_DIR` is relative to the workspace, not to the
    // folder of the crate, where Cargo runs its tests.
    command.current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    if !cfg!(debug_assertions) {
        command.arg("--release");
    }
    let output = command.output();
    assert!(output.is_ok(), "could not run cargo: {output:?}");
    let Ok(output) = output else {
        return Vec::new();
    };
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.contains("\"reason\":\"compiler-artifact\""))
        .filter_map(|line| line.split_once("\"filenames\":[")?.1.split_once(']'))
        .map(|(files, _)| {
            files
                .split(',')
                .map(|file| PathBuf::from(file.trim_matches('"').replace("\\\\", "\\")))
                .collect()
        })
        .collect()
}

/// Directory holding the cdylib (`iron_ffi.dll` + `iron_ffi.dll.lib`,
/// `libiron_ffi.so` or `libiron_ffi.dylib`).
fn library_dir() -> Option<PathBuf> {
    let names = ["iron_ffi.dll.lib", "libiron_ffi.so", "libiron_ffi.dylib"];
    cargo_artifacts("iron-ffi")
        .pop()?
        .iter()
        .find(|file| names.iter().any(|name| file.ends_with(name)))?
        .parent()
        .map(Path::to_path_buf)
}

/// `vcvars64.bat` of a Visual Studio installation (Build Tools or IDE), for
/// running `cl` outside a Developer Command Prompt.
fn find_vcvars() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("IRON_VCVARS").map(PathBuf::from) {
        return path.is_file().then_some(path);
    }
    let vswhere =
        PathBuf::from(r"C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe");
    if vswhere.is_file() {
        let out = Command::new(&vswhere)
            .args(["-latest", "-products", "*", "-property", "installationPath"])
            .output()
            .ok()?;
        let root = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        let bat = Path::new(&root).join(r"VC\Auxiliary\Build\vcvars64.bat");
        if !root.is_empty() && bat.is_file() {
            return Some(bat);
        }
    }
    let editions = ["BuildTools", "Community", "Professional", "Enterprise"];
    for base in [
        r"C:\Program Files (x86)\Microsoft Visual Studio",
        r"C:\Program Files\Microsoft Visual Studio",
    ] {
        for year in ["2022", "2019"] {
            for edition in editions {
                let bat = Path::new(base)
                    .join(year)
                    .join(edition)
                    .join(r"VC\Auxiliary\Build\vcvars64.bat");
                if bat.is_file() {
                    return Some(bat);
                }
            }
        }
    }
    None
}

/// Builds `examples/hello.c` against the header and the import library of
/// this build, then runs `hello --check` (headless: values, events with a
/// re-entrant callback, navigation, error codes). Uses `cl` (from PATH or
/// through `vcvars64.bat`) on Windows, `cc` elsewhere. Passes with a notice
/// only when no C toolchain exists.
#[test]
#[cfg_attr(miri, ignore = "runs the C compiler, another program")]
fn hello_example_runs_headless() {
    let dir = crate_dir();
    let include = dir.join("include");
    let source = dir.join("examples").join("hello.c");
    assert!(source.is_file(), "examples/hello.c is missing");
    let lib_dir = library_dir();
    assert!(lib_dir.is_some(), "cargo built no iron_ffi cdylib");
    let Some(lib_dir) = lib_dir else { return };

    let out_dir = std::env::temp_dir().join(format!("iron_ffi_hello_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out_dir);
    assert!(
        std::fs::create_dir_all(&out_dir).is_ok(),
        "cannot create {}",
        out_dir.display()
    );

    let built = if cfg!(windows) {
        build_with_cl(&include, &source, &lib_dir, &out_dir)
    } else {
        build_with_cc(&include, &source, &lib_dir, &out_dir)
    };
    let Some(exe) = built else {
        let _ = std::fs::remove_dir_all(&out_dir);
        eprintln!("SKIPPED (no C toolchain): examples/hello.c was not built");
        return;
    };

    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![lib_dir.clone()];
    paths.extend(std::env::split_paths(&path));
    let joined = std::env::join_paths(paths).unwrap_or_default();
    let run = Command::new(&exe)
        .arg("--check")
        .env("PATH", joined)
        .env("LD_LIBRARY_PATH", &lib_dir)
        .env("DYLD_LIBRARY_PATH", &lib_dir)
        .output();
    let _ = std::fs::remove_dir_all(&out_dir);
    assert!(run.is_ok(), "could not run {}: {run:?}", exe.display());
    let Ok(out) = run else { return };
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("hello --check: OK"),
        "hello --check failed ({:?}):\n{stdout}\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Compiles and links with MSVC. `None` when no `cl` can be found.
fn build_with_cl(include: &Path, source: &Path, lib_dir: &Path, out_dir: &Path) -> Option<PathBuf> {
    let exe = out_dir.join("hello.exe");
    let import_lib = lib_dir.join("iron_ffi.dll.lib");
    let cl_args = format!(
        "cl /nologo /W4 /WX /I \"{}\" \"{}\" /Fe\"{}\" /link \"{}\"",
        include.display(),
        source.display(),
        exe.display(),
        import_lib.display()
    );
    let on_path = Command::new("cl").arg("/?").output().is_ok();
    let script = if on_path {
        format!("@echo off\r\n{cl_args}\r\n")
    } else {
        let vcvars = find_vcvars()?;
        format!(
            "@echo off\r\ncall \"{}\" >nul\r\nif errorlevel 1 exit /b 1\r\n{cl_args}\r\n",
            vcvars.display()
        )
    };
    let bat = out_dir.join("build.cmd");
    assert!(
        std::fs::write(&bat, script).is_ok(),
        "cannot write {}",
        bat.display()
    );
    let out = Command::new("cmd")
        .arg("/C")
        .arg(&bat)
        .current_dir(out_dir)
        .output();
    let out = match out {
        Ok(out) => out,
        Err(_) => return None,
    };
    assert!(
        out.status.success() && exe.is_file(),
        "cl failed on examples/hello.c:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Some(exe)
}

/// Compiles and links with `cc`/`clang`/`gcc`. `None` when none exists.
fn build_with_cc(include: &Path, source: &Path, lib_dir: &Path, out_dir: &Path) -> Option<PathBuf> {
    let compiler = ["cc", "clang", "gcc"]
        .into_iter()
        .find(|name| Command::new(name).arg("--version").output().is_ok())?;
    let exe = out_dir.join("hello");
    let out = Command::new(compiler)
        .args(["-std=c99", "-Wall", "-Werror", "-I"])
        .arg(include)
        .arg(source)
        .arg("-L")
        .arg(lib_dir)
        .arg("-liron_ffi")
        .arg("-o")
        .arg(&exe)
        .output()
        .ok()?;
    assert!(
        out.status.success(),
        "{compiler} failed on examples/hello.c:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(exe)
}

// ---------------------------------------------------------------------------
// Parameter and return types, enum values, cross-language copies

/// Splits a parameter list on top-level commas.
fn split_params(params: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for ch in params.chars() {
        match ch {
            '(' | '<' | '[' => depth += 1,
            ')' | '>' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(ch);
    }
    out.push(cur);
    out.into_iter()
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty() && p != "void")
        .collect()
}

/// Canonical C spelling: words joined by a space, then the stars
/// (`const char*`, `IronApp**`).
fn canon_c(tokens: &str) -> String {
    let spaced = tokens.replace('*', " * ");
    let mut words = Vec::new();
    let mut stars = 0;
    for t in spaced.split_whitespace() {
        if t == "*" {
            stars += 1;
        } else {
            words.push(t);
        }
    }
    format!("{}{}", words.join(" "), "*".repeat(stars))
}

/// Rust type of the ABI -> canonical C type.
fn rust_type_to_c(ty: &str) -> String {
    let ty = ty.trim();
    if let Some(rest) = ty.strip_prefix("*mut ") {
        return format!("{}*", rust_type_to_c(rest));
    }
    if let Some(rest) = ty.strip_prefix("*const ") {
        return format!("const {}*", rust_type_to_c(rest));
    }
    if ty.starts_with("IronEventCallback") {
        return "IronEventCallback".to_owned();
    }
    match ty {
        "c_char" => "char",
        "c_int" => "int",
        "c_void" => "void",
        "usize" => "size_t",
        "u32" => "uint32_t",
        "f64" => "double",
        "" | "()" => "void",
        other => other,
    }
    .to_owned()
}

/// Drops the parameter name from a C parameter (`const char *key` ->
/// `const char*`).
fn c_param_type(param: &str) -> String {
    let spaced = param.replace('*', " * ");
    let mut tokens: Vec<&str> = spaced.split_whitespace().collect();
    if tokens.len() >= 2 && tokens.last().is_some_and(|t| *t != "*") {
        tokens.pop();
    }
    canon_c(&tokens.join(" "))
}

type Signature = (String, Vec<String>, String);

/// `(name, parameter types, return type)` of each Rust entry point.
fn rust_signatures(src: &str) -> Vec<Signature> {
    let needle = "extern \"C\" fn ";
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(pos) = src[from..].find(needle) {
        let at = from + pos;
        let after = at + needle.len();
        from = after;
        let line_start = src[..at].rfind('\n').map_or(0, |i| i + 1);
        if !src[line_start..at].trim_start().starts_with("pub") {
            continue;
        }
        let rest = &src[after..];
        let Some(open) = rest.find('(') else { continue };
        let name = rest[..open].trim().to_owned();
        let mut depth = 0i32;
        let mut close = None;
        for (i, b) in rest.bytes().enumerate().skip(open) {
            match b {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(close) = close else { continue };
        let params = split_params(&rest[open + 1..close])
            .iter()
            .map(|p| rust_type_to_c(p.split_once(':').map_or("", |(_, t)| t)))
            .collect();
        let head = rest[close + 1..].split('{').next().unwrap_or("");
        let ret = head.split_once("->").map_or("", |(_, r)| r);
        out.push((name, params, rust_type_to_c(ret)));
    }
    out
}

/// Same for the header prototypes.
fn header_signatures(h: &str) -> Vec<Signature> {
    let mut out = Vec::new();
    for (name, _) in header_functions(h) {
        let key = format!("{name}(");
        let Some(line) = h.lines().find(|l| {
            let t = l.trim_start();
            !t.starts_with("/*")
                && !t.starts_with('*')
                && !t.starts_with("typedef")
                && t.contains(&key)
        }) else {
            continue;
        };
        let t = line.trim_start();
        let start = t.find(&key).unwrap_or(0);
        let ret = canon_c(&t[..start]);
        let open = start + name.len();
        let close = t.rfind(')').unwrap_or(t.len());
        let params = split_params(&t[open + 1..close])
            .iter()
            .map(|p| c_param_type(p))
            .collect();
        out.push((name, params, ret));
    }
    out
}

#[test]
fn parameter_and_return_types_match() {
    let rust = rust_signatures(&abi_text());
    let c = header_signatures(&header_text());
    assert!(
        rust.len() >= 26,
        "found only {} Rust entry points",
        rust.len()
    );
    assert_eq!(rust.len(), c.len(), "different number of functions");
    for (name, rust_params, rust_ret) in &rust {
        let found = c.iter().find(|(n, _, _)| n == name);
        assert!(found.is_some(), "`{name}` has no prototype");
        let Some((_, c_params, c_ret)) = found else {
            continue;
        };
        assert_eq!(rust_ret, c_ret, "return type of `{name}` differs");
        assert_eq!(
            rust_params, c_params,
            "parameter types of `{name}` differ (abi.rs vs iron_ffi.h)"
        );
    }
}

/// Every `#define <prefix>NAME VALUE` of the header, as `(NAME, VALUE)`.
fn header_prefixed(h: &str, prefix: &str) -> Vec<(String, u32)> {
    h.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            if it.next()? != "#define" {
                return None;
            }
            let name = it.next()?.strip_prefix(prefix)?;
            Some((name.to_owned(), it.next()?.parse().ok()?))
        })
        .collect()
}

/// `NAME = N` lines of the indented body of `class <class>` in Python text.
fn python_class_values(src: &str, class: &str) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in src.lines() {
        if line.starts_with(&format!("class {class}(")) {
            inside = true;
            continue;
        }
        if inside && !line.starts_with(' ') && !line.trim().is_empty() {
            inside = false;
        }
        if !inside {
            continue;
        }
        if let Some((n, v)) = line.trim().split_once(" = ") {
            if let Ok(v) = v.trim().parse::<u32>() {
                if n.chars().all(|c| c.is_ascii_uppercase() || c == '_') {
                    out.push((n.to_owned(), v));
                }
            }
        }
    }
    out
}

/// Top-level `IRON_ERR_X = N` / `IRON_OK = N` lines, as `(X or OK, N)`.
fn python_status_values(src: &str) -> Vec<(String, u32)> {
    src.lines()
        .filter_map(|l| {
            let (n, v) = l.split_once(" = ")?;
            let v = v.trim().parse::<u32>().ok()?;
            if n == "IRON_OK" {
                return Some(("OK".to_owned(), v));
            }
            Some((n.strip_prefix("IRON_ERR_")?.to_owned(), v))
        })
        .collect()
}

fn python_file(name: &str) -> String {
    let path = crate_dir()
        .join("..")
        .join("..")
        .join("bindings")
        .join("python")
        .join("iron_py")
        .join(name);
    let text = read(&path);
    assert!(!text.is_empty(), "{} is missing", path.display());
    text
}

fn sorted(mut v: Vec<(String, u32)>) -> Vec<(String, u32)> {
    v.sort();
    v
}

#[test]
fn variant_values_match_rust_and_python() {
    let header = header_text();
    let variants = header_prefixed(&header, "IRON_VARIANT_");
    assert_eq!(variants.len(), 9, "the header must define 9 variants");
    for (name, value) in &variants {
        let from_index = iron_engine_ui::declarative::variant_from_index(*value);
        let from_name = iron_engine_ui::declarative::variant_from_name(&name.to_lowercase());
        assert!(
            from_index.is_some() && from_index == from_name,
            "IRON_VARIANT_{name} = {value} does not match the Rust variant of that name"
        );
    }
    assert!(iron_engine_ui::declarative::variant_from_index(variants.len() as u32).is_none());
    assert_eq!(
        sorted(variants),
        sorted(python_class_values(&python_file("app.py"), "Variant")),
        "Python `Variant` differs from the header"
    );
}

#[test]
fn contrast_event_and_status_values_match_python() {
    let header = header_text();
    let app = python_file("app.py");
    assert_eq!(
        sorted(header_prefixed(&header, "IRON_CONTRAST_")),
        sorted(python_class_values(&app, "Contrast")),
        "Python `Contrast` differs from the header"
    );
    assert_eq!(
        sorted(header_prefixed(&header, "IRON_EVENT_")),
        sorted(python_class_values(&app, "EventKind")),
        "Python `EventKind` differs from the header"
    );
    let mut status = header_prefixed(&header, "IRON_ERR_");
    status.push(("OK".to_owned(), 0));
    assert_eq!(
        sorted(status),
        sorted(python_status_values(&python_file("_lib.py"))),
        "Python status codes differ from the header"
    );
}

#[test]
fn header_documents_the_free_once_contract_and_the_zero_capacity_case() {
    let header = header_text();
    assert!(
        header.contains("exactly once") && header.contains("must not be used"),
        "iron_app_free must state: release once, no use after release"
    );
    assert!(
        header.contains("cap is 0"),
        "iron_app_get_text must say what cap == 0 does"
    );
    assert!(
        !header.contains("(still NUL-terminated)"),
        "the cap == 0 comment is wrong: nothing is written then"
    );
}

/// The library cannot be built with `panic = "abort"` (the release-min
/// profile), because every entry point relies on `catch_unwind`.
#[test]
fn building_with_panic_abort_is_refused_with_an_explanation() {
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let out = Command::new(rustc)
        .args(["--edition", "2021", "--crate-type", "lib"])
        .args(["--emit", "metadata", "-C", "panic=abort", "--out-dir"])
        .arg(std::env::temp_dir())
        .arg(crate_dir().join("src").join("lib.rs"))
        .output();
    let Ok(out) = out else {
        eprintln!("SKIPPED (no rustc): the refusal of panic=abort was not checked");
        return;
    };
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "panic=abort must not compile");
    assert!(
        stderr.contains("panic = \"abort\"") && stderr.contains("release-min"),
        "the error must explain the problem and the profile to avoid:\n{stderr}"
    );
}
