//! `iron`, the Iron Engine UI command line.
//!
//! ```text
//! iron serve -p <app> [iron-dev options]       live preview (= iron-dev serve)
//! iron icons [-p <app>] [--manifest-path Cargo.toml | -C dir]  only the symbols in use
//! iron bundle [-p <app>] [--manifest-path Cargo.toml | -C dir] [--bin <bin>] [--release-min] [--sign <cert.pfx>
//!     [--sign-password-env VAR]] [--out DIR] [--exe FILE] [--sdk-bin DIR] [--no-installer]
//!     [--macos | --windows] [--identity "Developer ID Application: ..."] [--notary-profile PROFILE]
//! ```
//!
//! `bundle` builds the app, collects exe, icon and licenses into a portable
//! ZIP and an MSIX layout (packed with the Windows SDK's `makeappx` when it
//! is installed). On macOS (or with `--macos`) it builds a signed `.app`
//! and a zip instead, notarized when `--notary-profile` is given. See
//! the user guide (distribution chapter).
// Tool binary, not library code: offsets come from its own ZIP writer.
#![allow(clippy::indexing_slicing)]

mod bundle;
mod bundle_macos;
mod icons;
mod icons_scan;
mod test_runner;
mod ws;
mod zip;

use std::process::{Command, ExitCode};

const USAGE: &str = "usage: iron <serve|bundle|icons|test> [options]
  iron test <scripts> [--launch <exe> | --android | --web <url>] [--report DIR]   (test scripts over MCP)
  iron serve -p <app> [...]   (same as iron-dev serve)
  iron bundle [-p <app>] [--manifest-path Cargo.toml | -C dir] [--release-min] [--sign <cert.pfx>] [--out DIR] [--no-installer]
      on macOS: [--identity \"Developer ID Application: ...\"] [--notary-profile PROFILE]
  iron icons [-p <app>] [--manifest-path Cargo.toml | -C dir]   (subset of the Material Symbols in use)";

/// `iron serve`: runs the `iron-dev` next to this executable, else through cargo.
fn serve(args: &[String]) -> Result<(), String> {
    let sibling = std::env::current_exe().ok().and_then(|exe| {
        let dev = exe.with_file_name(if cfg!(windows) {
            "iron-dev.exe"
        } else {
            "iron-dev"
        });
        dev.is_file().then_some(dev)
    });
    let status = match sibling {
        Some(dev) => Command::new(dev).arg("serve").args(args).status(),
        None => Command::new("cargo")
            .args(["run", "-p", "iron-dev", "--", "serve"])
            .args(args)
            .status(),
    }
    .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("iron-dev exited with {status}"))
    }
}

fn print_report(report: &bundle::BundleReport) {
    println!("iron bundle: portable folder {}", report.staging.display());
    println!("iron bundle: zip {}", report.zip.display());
    if !report.msix_layout.as_os_str().is_empty() {
        println!("iron bundle: MSIX layout {}", report.msix_layout.display());
    }
    if let Some(msix) = &report.msix {
        println!("iron bundle: installer {}", msix.display());
    }
    if report.signed {
        println!("iron bundle: signed");
    }
    for note in &report.notes {
        println!("iron bundle: {note}");
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = args.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let result = match command.as_str() {
        "serve" => serve(rest),
        "bundle" => bundle::run(rest).map(|report| print_report(&report)),
        "icons" => icons::run(rest).map(|report| icons::print_report(&report)),
        "test" => match test_runner::run(rest) {
            Ok(0) => Ok(()),
            Ok(failed) => Err(format!("{failed} script(s) failed")),
            Err(e) => Err(e),
        },
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            Ok(())
        }
        other => Err(format!("unknown command: {other}\n{USAGE}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("iron: {error}");
            ExitCode::FAILURE
        }
    }
}
