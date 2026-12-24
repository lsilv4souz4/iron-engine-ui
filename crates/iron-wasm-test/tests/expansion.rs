//! What the macros give to the crates that use them, on this system and on
//! wasm32. A macro is only seen in the code that it is used in, so each test
//! compiles the crate and a small file of tests that uses it, and reads what
//! that file answers. The wasm32 side is chosen with `--cfg`: neither the
//! target nor a browser is needed.
#![cfg(not(target_arch = "wasm32"))]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// In the place of the real `wasm_bindgen_test`: a test of this system with
/// `on_wasm_` before its name, and never `async`.
const WASM_BINDGEN_TEST: &str = r##"
use proc_macro::{Ident, TokenStream, TokenTree};
#[proc_macro_attribute]
pub fn wasm_bindgen_test(_: TokenStream, item: TokenStream) -> TokenStream {
    let mut out: TokenStream = "#[::core::prelude::v1::test]".parse().unwrap();
    let mut before = String::new();
    for token in item {
        let text = token.to_string();
        if before == "fn" {
            let name = Ident::new(&format!("on_wasm_{text}"), token.span());
            out.extend([TokenTree::Ident(name)]);
        } else if text != "async" {
            out.extend([token]);
        }
        before = text;
    }
    out
}
"##;

/// The folder where one test compiles.
struct Bench {
    dir: PathBuf,
}

impl Bench {
    /// The macros, built with `features`, and the stand-in, in a new folder.
    fn new(name: &str, features: &[&str]) -> Result<Self, String> {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("expansion")
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let bench = Self { dir };
        let macros = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs");
        let proc_macro = ["--crate-type=proc-macro", "--extern=proc_macro"].map(str::to_owned);
        let mut args = proc_macro.to_vec();
        for feature in features {
            args.push("--cfg".to_owned());
            args.push(format!("feature=\"{feature}\""));
        }
        bench.rustc("iron_wasm_test", &macros, &args)?;
        let stand_in = bench.write("wasm_bindgen_test.rs", WASM_BINDGEN_TEST)?;
        bench.rustc("wasm_bindgen_test", &stand_in, &proc_macro)?;
        Ok(bench)
    }

    fn write(&self, name: &str, text: &str) -> Result<PathBuf, String> {
        let path = self.dir.join(name);
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, text).map_err(|e| e.to_string())?;
        Ok(path)
    }

    /// Compiles `source`; the error is what the compiler said.
    fn rustc(&self, name: &str, source: &Path, args: &[String]) -> Result<(), String> {
        let out = Command::new(compiler())
            .args(["--edition=2021", "--crate-name", name, "--out-dir"])
            .arg(&self.dir)
            .args(args)
            .arg(source)
            .env("CARGO_MANIFEST_DIR", &self.dir)
            .output()
            .map_err(|e| format!("rustc: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!(
                "{name}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    }

    /// Compiles `code` as a file of tests, for wasm32 or for this system, runs
    /// it and returns the lines about its tests, sorted.
    fn tests(&self, code: &str, wasm: bool) -> Result<Vec<String>, String> {
        let name = if wasm { "on_wasm" } else { "native" };
        let source = self.write(&format!("{name}.rs"), code)?;
        let mut args = vec!["--test".to_owned(), "--cap-lints=allow".to_owned()];
        for macros in ["iron_wasm_test", "wasm_bindgen_test"] {
            let file = self.dir.join(format!(
                "{}{macros}{}",
                std::env::consts::DLL_PREFIX,
                std::env::consts::DLL_SUFFIX
            ));
            args.push("--extern".to_owned());
            args.push(format!("{macros}={}", file.display()));
        }
        if wasm {
            args.push("--cfg".to_owned());
            args.push("target_arch=\"wasm32\"".to_owned());
        }
        self.rustc(name, &source, &args)?;
        let program = self
            .dir
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        let out = Command::new(program).output().map_err(|e| e.to_string())?;
        let mut lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|line| line.strip_prefix("test "))
            .filter(|line| !line.starts_with("result:"))
            .map(str::to_owned)
            .collect();
        lines.sort();
        Ok(lines)
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The compiler next to the cargo that runs this test.
fn compiler() -> OsString {
    std::env::var_os("CARGO")
        .map(|cargo| {
            Path::new(&cargo).with_file_name(format!("rustc{}", std::env::consts::EXE_SUFFIX))
        })
        .filter(|path| path.is_file())
        .map_or_else(|| "rustc".into(), PathBuf::into_os_string)
}

/// With the lines of the crate's documentation at the root, a `#[test]` that
/// nobody touched runs under `wasm_bindgen_test`.
#[test]
fn an_ordinary_test_becomes_one_of_wasm() -> Result<(), String> {
    let bench = Bench::new("ordinary", &[])?;
    let code = "#[macro_use] extern crate iron_wasm_test;
        #[test] fn adds() { assert_eq!([1, 2][0] + 1, 2); }
        #[test] #[should_panic] fn panics() { panic!() }";
    assert_eq!(
        bench.tests(code, true)?,
        [
            "on_wasm_adds ... ok",
            "on_wasm_panics - should panic ... ok"
        ]
    );
    Ok(())
}

/// A page and a GPU exist only in the browser: without the feature that says
/// so, their tests are ignored with the way to run them; with it, they run.
#[test]
fn the_tests_of_the_browser_run_only_with_their_feature() -> Result<(), String> {
    let code = "static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());
        #[iron_wasm_test::dom_test] async fn clicks() {}
        #[iron_wasm_test::gpu_test] async fn draws() {}
        #[iron_wasm_test::gpu_test(GPU)] async fn draws_alone() {}
        #[iron_wasm_test::gpu_test] #[ignore = \"its own reason\"] async fn waits() {}";
    let node = Bench::new("node", &[])?.tests(code, true)?;
    assert_eq!(
        node,
        [
            "on_wasm_clicks ... ignored, needs a DOM: sh tools/test-wasm.sh --browser",
            "on_wasm_draws ... ignored, needs WebGPU: sh tools/test-wasm.sh --browser",
            "on_wasm_draws_alone ... ignored, needs WebGPU: sh tools/test-wasm.sh --browser",
            "on_wasm_waits ... ignored, its own reason",
        ]
    );
    let browser = Bench::new("browser", &["dom", "gpu"])?.tests(code, true)?;
    assert_eq!(
        browser,
        [
            "on_wasm_clicks ... ok",
            "on_wasm_draws ... ok",
            "on_wasm_draws_alone ... ok",
            "on_wasm_waits ... ignored, its own reason",
        ]
    );
    Ok(())
}

/// On this system a `gpu_test` is an ordinary test: it drives the future to
/// its end, hands its result on, and holds the lock it was given.
#[test]
fn a_gpu_test_runs_here_and_holds_its_lock() -> Result<(), String> {
    let code = "static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());
        #[iron_wasm_test::gpu_test(GPU)]
        #[allow(dead_code)]
        pub async fn holds() { assert!(GPU.try_lock().is_err()); }
        #[iron_wasm_test::gpu_test]
        #[should_panic(expected = \"after the turn\")]
        async fn goes_to_the_end() {
            let mut turns = 0;
            std::future::poll_fn(|_| {
                turns += 1;
                if turns < 3 { std::task::Poll::Pending } else { std::task::Poll::Ready(()) }
            }).await;
            panic!(\"after the turn\");
        }
        #[iron_wasm_test::gpu_test]
        async fn hands_its_error_on() -> Result<(), String> { Err(\"no\".into()) }
        #[iron_wasm_test::dom_test] async fn is_of_a_page() {}";
    assert_eq!(
        Bench::new("native", &[])?.tests(code, false)?,
        [
            "goes_to_the_end - should panic ... ok",
            "hands_its_error_on ... FAILED",
            "holds ... ok",
        ]
    );
    Ok(())
}

/// Every file of the folder comes with its name and contents, sorted by name,
/// without the folders inside; a folder that is not there is a compile error.
#[test]
fn a_folder_is_embedded_sorted_by_name() -> Result<(), String> {
    let bench = Bench::new("folder", &[])?;
    bench.write("data/b.txt", "two")?;
    bench.write("data/a.bin", "one")?;
    bench.write("data/inside/c.txt", "three")?;
    let code = "#[test] fn files() {
            let files: &[(&str, &[u8])] = iron_wasm_test::embed_dir!(\"data\");
            assert_eq!(files, [(\"a.bin\", &b\"one\"[..]), (\"b.txt\", &b\"two\"[..])]);
        }";
    assert_eq!(bench.tests(code, false)?, ["files ... ok"]);
    let error = bench
        .tests(&code.replace("\"data\"", "\"nowhere\""), false)
        .err()
        .ok_or("a folder that is not there was accepted")?;
    assert!(error.contains("embed_dir!: cannot read"), "{error}");
    Ok(())
}
