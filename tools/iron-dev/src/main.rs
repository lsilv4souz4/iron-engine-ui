//! `iron-dev`: live preview.
//!
//! ```text
//! cargo run -p iron-dev -- -p iron-gallery [--bin iron-gallery] [--features devtools]
//!     [--release] [--watch DIR]... [-- APP ARGS]
//! ```
//!
//! Approach: **rebuild and restart with state** (hot reload, phase 1). The
//! runner scans the watched folders (default: `crates` and `examples`) by
//! `mtime` every 400 ms (no file-watching crates), runs `cargo build` and, if
//! the build passes, asks the running app to save its state and exit (stdin
//! protocol, `quit`; see `iron_host_winit::dev`), then opens the new process
//! with `IRON_DEV_SNAPSHOT=<file>`: named signals, scroll positions, focus,
//! window and theme come back on their own. `IRON_DEV_STATE` still works
//! (gallery page and preset). The save-to-ready time is measured from the
//! `iron-dev:ready` line the app prints on its first frame. A build with an
//! error keeps the previous version open. `iron-dev serve ...` is a synonym
//! (seed of the future `iron serve`).
// Demo/tool binary, not library code; indices come from its own fixed data.
#![allow(clippy::indexing_slicing)]

use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

/// Command-line options.
#[derive(Debug, Default, PartialEq)]
struct Options {
    package: String,
    bin: Option<String>,
    features: Option<String>,
    release: bool,
    watch: Vec<PathBuf>,
    app_args: Vec<String>,
}

fn parse_args(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let mut value = || {
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("{arg} needs a value"))
        };
        match arg {
            "-p" | "--package" => options.package = value()?,
            "--bin" => options.bin = Some(value()?),
            "--features" => options.features = Some(value()?),
            "--watch" => options.watch.push(PathBuf::from(value()?)),
            "--release" => options.release = true,
            "--" => {
                options.app_args = args[i + 1..].to_vec();
                break;
            }
            other => return Err(format!("unknown argument: {other}")),
        }
        i += 1;
    }
    if options.package.is_empty() {
        return Err("usage: iron-dev -p <package> [--bin B] [--features F] [--release] [--watch DIR]... [-- args]".into());
    }
    if options.watch.is_empty() {
        options.watch = vec![PathBuf::from("crates"), PathBuf::from("examples")];
    }
    Ok(options)
}

/// Newest `mtime` of `.rs`, `.toml`, `.md` and `.json` files under `dir`
/// (skips `target` and hidden folders).
fn newest_mtime(dir: &Path) -> Option<SystemTime> {
    let mut newest: Option<SystemTime> = None;
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name == "target" {
            continue;
        }
        let candidate = if path.is_dir() {
            newest_mtime(&path)
        } else if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("rs" | "toml" | "md" | "json")
        ) {
            entry.metadata().and_then(|m| m.modified()).ok()
        } else {
            None
        };
        newest = newest.max(candidate);
    }
    newest
}

fn snapshot_mtime(dirs: &[PathBuf]) -> Option<SystemTime> {
    dirs.iter().filter_map(|d| newest_mtime(d)).max()
}

fn target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target"))
}

fn build(options: &Options) -> io::Result<bool> {
    let mut cargo = Command::new("cargo");
    cargo.args(["build", "-p", &options.package]);
    if let Some(bin) = &options.bin {
        cargo.args(["--bin", bin]);
    }
    if let Some(features) = &options.features {
        cargo.args(["--features", features]);
    }
    if options.release {
        cargo.arg("--release");
    }
    Ok(cargo.status()?.success())
}

fn executable(options: &Options) -> PathBuf {
    let name = options.bin.as_deref().unwrap_or(&options.package);
    let profile = if options.release { "release" } else { "debug" };
    target_dir()
        .join(profile)
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

/// A running app under the dev-state protocol: stdin is the control channel,
/// stdout is forwarded and watched for `iron-dev:ready`.
struct Running {
    child: Child,
    ready: mpsc::Receiver<Instant>,
}

fn launch(options: &Options, state: &Path, snapshot: &Path) -> io::Result<Running> {
    // Run a copy: Windows locks a running executable, so `cargo build` could
    // not replace the original while the previous version is still open.
    let built = executable(options);
    let copy = built.with_file_name(format!(
        "{}-iron-dev-run{}",
        built
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        std::env::consts::EXE_SUFFIX
    ));
    fs::copy(&built, &copy)?;
    let mut child = Command::new(&copy)
        .args(&options.app_args)
        .env("IRON_DEV_STATE", state)
        .env("IRON_DEV_SNAPSHOT", snapshot)
        .env("IRON_DEV_PROTOCOL", "stdin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let (tx, ready) = mpsc::channel();
    if let Some(stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if line.trim() == "iron-dev:ready" {
                    let _ = tx.send(Instant::now());
                } else {
                    println!("{line}");
                }
            }
        });
    }
    Ok(Running { child, ready })
}

/// Asks the app to save its state and exit (closing stdin after `quit`);
/// kills it when it does not exit within `grace`. Returns how long the
/// save-and-exit took.
fn stop(running: &mut Option<Running>, grace: Duration) -> Option<Duration> {
    let mut app = running.take()?;
    let started = Instant::now();
    if let Some(mut stdin) = app.child.stdin.take() {
        let _ = stdin.write_all(b"quit\n");
        // Dropping stdin closes the pipe: end of input also means quit.
    }
    while started.elapsed() < grace {
        if let Ok(Some(_)) = app.child.try_wait() {
            return Some(started.elapsed());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("iron-dev: the app did not exit within {grace:?}; killing it (state not saved)");
    let _ = app.child.kill();
    let _ = app.child.wait();
    None
}

fn run(options: &Options) -> io::Result<()> {
    let state = target_dir().join(format!("iron-dev-{}.state", options.package));
    let snapshot = target_dir().join(format!("iron-dev-{}.snapshot", options.package));
    println!(
        "iron-dev: state in {} and {}",
        state.display(),
        snapshot.display()
    );
    let mut running = None;
    if build(options)? {
        running = Some(launch(options, &state, &snapshot)?);
    }
    let mut seen = snapshot_mtime(&options.watch);
    loop {
        std::thread::sleep(Duration::from_millis(400));
        let now = snapshot_mtime(&options.watch);
        if now == seen {
            continue;
        }
        seen = now;
        let detected = Instant::now();
        // Age of the newest edit when it was seen: the scan latency.
        let edit_age = now
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .unwrap_or_default();
        println!("iron-dev: change detected, rebuilding…");
        if !build(options)? {
            println!("iron-dev: build error; the previous version stays open");
            continue;
        }
        let built = detected.elapsed();
        let saved = stop(&mut running, Duration::from_secs(3));
        let next = launch(options, &state, &snapshot)?;
        let ready = next.ready.recv_timeout(Duration::from_secs(60)).ok();
        running = Some(next);
        match ready {
            Some(at) => {
                let total = at.duration_since(detected) + edit_age;
                println!(
                    "iron-dev: restarted with state in {} ms (save→ready; detection {} ms, \
                     build {} ms, save+exit {} ms, open+restore {} ms)",
                    total.as_millis(),
                    edit_age.as_millis(),
                    built.as_millis(),
                    saved.map_or(0, |d| d.as_millis()),
                    at.duration_since(detected)
                        .saturating_sub(built + saved.unwrap_or_default())
                        .as_millis(),
                );
            }
            None => println!("iron-dev: restarted (no ready signal from the app)"),
        }
    }
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // `iron-dev serve ...` is the same as `iron-dev ...` (seed of `iron serve`).
    if args.first().map(String::as_str) == Some("serve") {
        args.remove(0);
    }
    match parse_args(&args) {
        Ok(options) => match run(&options) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("iron-dev: {error}");
                ExitCode::FAILURE
            }
        },
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_package_features_and_app_args() {
        let options = parse_args(&args(&[
            "-p",
            "iron-gallery",
            "--features",
            "devtools",
            "--",
            "--page=home",
        ]));
        let options = options.unwrap_or_default();
        assert_eq!(options.package, "iron-gallery");
        assert_eq!(options.features.as_deref(), Some("devtools"));
        assert_eq!(options.app_args, args(&["--page=home"]));
        assert_eq!(options.watch.len(), 2);
    }

    #[test]
    fn missing_package_is_an_error() {
        assert!(parse_args(&args(&["--release"])).is_err());
        assert!(parse_args(&args(&["--bin"])).is_err());
    }

    #[test]
    fn mtime_scan_sees_a_new_source_file() {
        let dir = std::env::temp_dir().join(format!("iron-dev-test-{}", std::process::id()));
        let _ = fs::create_dir_all(dir.join("target"));
        let _ = fs::write(dir.join("target/ignored.rs"), "");
        assert_eq!(newest_mtime(&dir), None);
        let _ = fs::write(dir.join("a.rs"), "fn main() {}");
        assert!(newest_mtime(&dir).is_some());
        let _ = fs::remove_dir_all(&dir);
    }
}
