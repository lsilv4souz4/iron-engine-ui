//! Helper modes of an executable.
//!
//! An app sometimes needs work done outside its UI process: something slow,
//! something that may hang or crash, or something that must finish after
//! the window closes. Instead of shipping a second program, the app's own
//! executable is run again with a flag as its first argument
//! (`myapp --thumbnails <folder>`), does that one job and exits, without
//! building the UI, opening a window or creating a GPU device.
//!
//! [`HelperModes`] is the table of flags the app declares. Ask it first
//! thing in `main`, before anything else is built:
//!
//! ```
//! use iron_platform::helper_mode::HelperModes;
//!
//! # fn main() -> Result<(), iron_platform::incoming_url::InvalidName> {
//! let modes = HelperModes::new().with("--count", |args| args.len() as i32)?;
//! // `modes.run_from_env()` in a real app.
//! if let Some(code) = modes.run(["--count", "a", "b"]) {
//!     assert_eq!(code, 2);
//!     // std::process::exit(code) in a real app.
//!     return Ok(());
//! }
//! // ...build and run the app as usual.
//! # Ok(())
//! # }
//! ```
//!
//! Only the **first** argument selects a mode, and only a flag the app
//! declared: a file name or a URL later on the command line never does.
//! The arguments still come from outside the app (any program of the user
//! can run the executable): validate them like any other input.

use crate::incoming_url::InvalidName;
use crate::{PlatformError, PlatformResult};

/// The body of a helper mode: takes the arguments after the flag and gives
/// the process exit code.
type HelperBody = Box<dyn FnOnce(&[String]) -> i32>;

/// The helper modes an executable declares. See the [module](self).
#[derive(Default)]
pub struct HelperModes {
    modes: Vec<(String, HelperBody)>,
}

impl std::fmt::Debug for HelperModes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.modes.iter().map(|(flag, _)| flag))
            .finish()
    }
}

/// Longest flag accepted, with the two dashes.
const MAX_FLAG_LEN: usize = 64;

/// Checks the shape of a helper flag: `--` followed by lowercase ASCII
/// letters, digits and single dashes, starting with a letter
/// (`--shell-worker`).
pub fn check_helper_flag(flag: &str) -> Result<(), InvalidName> {
    let refuse = |reason| {
        Err(InvalidName {
            name: flag.to_owned(),
            reason,
        })
    };
    let Some(name) = flag.strip_prefix("--") else {
        return refuse("a helper flag starts with two dashes");
    };
    if flag.len() > MAX_FLAG_LEN {
        return refuse("a helper flag has at most 64 characters");
    }
    if !name.starts_with(|c: char| c.is_ascii_lowercase()) {
        return refuse("a helper flag starts with a lowercase letter after the dashes");
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return refuse("a helper flag has only lowercase letters, digits and dashes");
    }
    if name.ends_with('-') || name.contains("--") {
        return refuse("a helper flag has single dashes between its words");
    }
    Ok(())
}

impl HelperModes {
    /// No mode declared: [`run`](Self::run) always answers `None`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Declares a mode. `flag` is checked by [`check_helper_flag`] and may
    /// be declared once; `body` takes the arguments after the flag and
    /// gives the process exit code.
    pub fn with(
        mut self,
        flag: &str,
        body: impl FnOnce(&[String]) -> i32 + 'static,
    ) -> Result<Self, InvalidName> {
        check_helper_flag(flag)?;
        if self.modes.iter().any(|(known, _)| known == flag) {
            return Err(InvalidName {
                name: flag.to_owned(),
                reason: "this helper flag was already declared",
            });
        }
        self.modes.push((flag.to_owned(), Box::new(body)));
        Ok(self)
    }

    /// The declared flags, in the order they were declared.
    pub fn flags(&self) -> impl Iterator<Item = &str> {
        self.modes.iter().map(|(flag, _)| flag.as_str())
    }

    /// The declared mode `args` selects, if any: the one whose flag is
    /// exactly the first argument. `args` come without the program name.
    pub fn selected<'a>(&self, args: &'a [String]) -> Option<&'a str> {
        let first = args.first()?;
        self.modes
            .iter()
            .any(|(flag, _)| flag == first)
            .then_some(first.as_str())
    }

    /// Runs the mode the arguments select and gives its exit code, or
    /// `None` when they select none (the app then starts as usual). `args`
    /// come without the program name: `std::env::args().skip(1)`.
    pub fn run<I, S>(self, args: I) -> Option<i32>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let args: Vec<String> = args.into_iter().map(Into::into).collect();
        let (first, rest) = args.split_first()?;
        let (_, body) = self.modes.into_iter().find(|(flag, _)| flag == first)?;
        Some(body(rest))
    }

    /// [`run`](Self::run) with the arguments of this process.
    pub fn run_from_env(self) -> Option<i32> {
        self.run(std::env::args().skip(1))
    }
}

/// The command that runs this same executable in a helper mode: `flag`
/// first, then `args`. The caller sets what it needs (output, environment)
/// and spawns it; the child is the caller's to wait for or to let finish
/// on its own. Fails where there is no executable path (the browser).
pub fn helper_command<I, S>(flag: &str, args: I) -> PlatformResult<std::process::Command>
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    check_helper_flag(flag).map_err(|e| PlatformError::InvalidInput(e.to_string()))?;
    let exe = std::env::current_exe().map_err(|e| PlatformError::Failed(e.to_string()))?;
    let mut command = std::process::Command::new(exe);
    command.arg(flag).args(args);
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_first_argument_selects_a_declared_mode() -> Result<(), InvalidName> {
        let seen = Rc::new(Cell::new(0));
        let count = seen.clone();
        let modes = HelperModes::new()
            .with("--worker", move |rest| {
                count.set(rest.len());
                7
            })?
            .with("--other", |_| 1)?;
        assert_eq!(modes.flags().collect::<Vec<_>>(), ["--worker", "--other"]);
        let line = args(&["--worker", "a", "--other"]);
        assert_eq!(modes.selected(&line), Some("--worker"));
        assert_eq!(modes.run(line), Some(7));
        // The body got what came after the flag, another flag included.
        assert_eq!(seen.get(), 2);
        Ok(())
    }

    /// A normal start, a URL, a file and a flag in another position do not
    /// select a mode: the app opens as usual.
    #[test]
    fn anything_else_starts_the_app() -> Result<(), InvalidName> {
        for line in [
            &[][..],
            &["myapp://page/1"],
            &["C:\\docs\\--worker"],
            &["file.txt", "--worker"],
            &["--Worker"],
            &["--worker=1"],
            &["--unknown"],
            &["-worker"],
        ] {
            let ran = Rc::new(Cell::new(false));
            let flag = ran.clone();
            let modes = HelperModes::new().with("--worker", move |_| {
                flag.set(true);
                0
            })?;
            let line = args(line);
            assert_eq!(modes.selected(&line), None, "{line:?}");
            assert_eq!(modes.run(line.clone()), None, "{line:?}");
            assert!(!ran.get(), "{line:?}");
        }
        assert_eq!(HelperModes::new().run(args(&["--worker"])), None);
        Ok(())
    }

    #[test]
    fn flags_are_checked_and_declared_once() -> Result<(), InvalidName> {
        for bad in [
            "",
            "worker",
            "-w",
            "--",
            "--Worker",
            "--1x",
            "--a b",
            "--a=b",
            "--a--b",
            "--a-",
            "---a",
            "--ação",
            "myapp://x",
        ] {
            assert!(check_helper_flag(bad).is_err(), "{bad:?}");
            assert!(HelperModes::new().with(bad, |_| 0).is_err(), "{bad:?}");
            assert!(helper_command(bad, [""; 0]).is_err(), "{bad:?}");
        }
        let long = format!("--{}", "a".repeat(63));
        assert!(check_helper_flag(&long).is_err());
        for good in ["--w", "--shell-worker", "--usage2", "--a-b-c"] {
            assert!(check_helper_flag(good).is_ok(), "{good:?}");
        }
        let twice = HelperModes::new().with("--w", |_| 0)?.with("--w", |_| 1);
        assert!(twice.is_err());
        Ok(())
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no executable path")]
    fn the_helper_command_is_this_executable_with_the_flag_first() -> PlatformResult<()> {
        let command = helper_command("--worker", ["a", "b"])?;
        let exe = std::env::current_exe().map_err(|e| PlatformError::Failed(e.to_string()))?;
        assert_eq!(command.get_program(), exe.as_os_str());
        let line: Vec<_> = command.get_args().collect();
        assert_eq!(line, ["--worker", "a", "b"]);
        Ok(())
    }
}
