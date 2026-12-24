//! The `iron-export` program answers with its exit code: a script that builds
//! a package has to know when none was written.

use std::process::{Command, Output};

fn iron_export(args: &[&str]) -> Result<Output, String> {
    Command::new(env!("CARGO_BIN_EXE_iron-export"))
        .args(args)
        .output()
        .map_err(|e| e.to_string())
}

#[test]
fn help_is_printed_and_succeeds() -> Result<(), String> {
    let out = iron_export(&["--help"])?;
    assert!(out.status.success(), "{:?}", out.status);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("iron-export msix --exe"), "{text}");
    assert!(text.contains("iron-export aab --lib"), "{text}");
    Ok(())
}

#[test]
fn a_wrong_command_line_fails_and_says_why() -> Result<(), String> {
    for (args, why) in [
        (&[][..], "usage:"),
        (&["ipa"], "usage:"),
        (&["msix"], "msix needs --exe"),
        (&["msix", "--exe"], "--exe needs a value"),
        (&["msix", "--colour", "red"], "unknown option --colour"),
    ] {
        let out = iron_export(args)?;
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        let text = String::from_utf8_lossy(&out.stderr);
        assert!(text.contains(why), "{args:?}: {text}");
    }
    Ok(())
}
