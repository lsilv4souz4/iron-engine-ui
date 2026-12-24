//! Calling system tools, without a shell: arguments go separately.

use iron_platform::{PlatformError, PlatformResult};
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Output of a command that finished.
pub(crate) struct Finished {
    pub(crate) success: bool,
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
}

/// Deadline of a tool that is expected to answer at once (`xdg-open`,
/// `wl-paste`, `gsettings`, `getconf`, `gdbus`).
const TOOL_TIMEOUT: Duration = Duration::from_secs(10);
/// Deadline of a tool that waits for the user (`zenity`, `kdialog`): generous,
/// it only keeps a dead dialog tool from holding the caller forever.
pub(crate) const DIALOG_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Most output kept from a tool.
const MAX_OUTPUT_BYTES: u64 = 4 * 1024 * 1024;

static NEXT_CAPTURE: AtomicU64 = AtomicU64::new(0);

/// Output of a tool, kept in a private file instead of a pipe: nobody has to
/// read a pipe while the tool runs, so waiting needs no helper thread and the
/// deadline can always be honoured. The file is created exclusively (never
/// follows a link planted in advance), readable by this user only, and
/// removed on drop.
struct Capture {
    file: File,
    path: PathBuf,
}

impl Capture {
    fn create() -> std::io::Result<Self> {
        let dir = env("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .unwrap_or_else(std::env::temp_dir);
        let path = dir.join(format!(
            "iron-tool-{}-{}.out",
            std::process::id(),
            NEXT_CAPTURE.fetch_add(1, Ordering::Relaxed)
        ));
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        // The output can be the clipboard's text: only this user reads it,
        // also when the fallback directory is the shared `/tmp`.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(&path)?;
        Ok(Self { file, path })
    }

    /// What the tool wrote (the offset is shared with the child's handle, so
    /// it is rewound first).
    fn text(&mut self) -> String {
        let mut bytes = Vec::new();
        if self.file.seek(SeekFrom::Start(0)).is_ok() {
            let _ = (&mut self.file)
                .take(MAX_OUTPUT_BYTES)
                .read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Waits for `child` for at most `limit`. At the deadline the child is killed
/// and reaped (no zombie) and the answer is an error.
fn wait_within(child: &mut Child, limit: Duration) -> Result<ExitStatus, String> {
    let start = Instant::now();
    let mut pause = Duration::from_millis(2);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error.to_string());
            }
        }
        let left = limit.saturating_sub(start.elapsed());
        if left.is_zero() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("did not finish within {} s", limit.as_secs_f32()));
        }
        std::thread::sleep(pause.min(left));
        pause = (pause * 2).min(Duration::from_millis(50));
    }
}

/// Runs `program` with `args` and captures the output, with the
/// [`TOOL_TIMEOUT`] deadline. `Err` when the program could not even start or
/// did not finish in time.
pub(crate) fn run(program: &str, args: &[&str]) -> PlatformResult<Finished> {
    run_within(program, args, TOOL_TIMEOUT)
}

/// [`run`] with the deadline as a parameter.
pub(crate) fn run_within(
    program: &str,
    args: &[&str],
    limit: Duration,
) -> PlatformResult<Finished> {
    let failed = |why: String| PlatformError::Failed(format!("{program}: {why}"));
    let mut capture = Capture::create().map_err(|e| failed(e.to_string()))?;
    let stdout = capture
        .file
        .try_clone()
        .map_err(|e| failed(e.to_string()))?;
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| failed(e.to_string()))?;
    let status = wait_within(&mut child, limit).map_err(failed)?;
    Ok(Finished {
        success: status.success(),
        code: status.code(),
        stdout: capture.text(),
    })
}

/// Runs `program` feeding `text` through standard input, without capturing the
/// output: `wl-copy` and `xclip` leave a child process serving the selection,
/// which would inherit (and keep open) an output pipe. Same deadline as
/// [`run`]. The text is not written to a pipe (a write to a tool that never
/// reads would block with no deadline, and no thread may be made outside the
/// conductor): it goes to a private file that becomes the child's standard
/// input, so the only wait left is the one with the deadline.
pub(crate) fn run_with_input(program: &str, args: &[&str], text: &str) -> PlatformResult<bool> {
    run_with_input_within(program, args, text, TOOL_TIMEOUT)
}

/// [`run_with_input`] with the deadline as a parameter.
pub(crate) fn run_with_input_within(
    program: &str,
    args: &[&str],
    text: &str,
    limit: Duration,
) -> PlatformResult<bool> {
    let failed = |why: String| PlatformError::Failed(format!("{program}: {why}"));
    let mut input = Capture::create().map_err(|e| failed(e.to_string()))?;
    input
        .file
        .write_all(text.as_bytes())
        .and_then(|()| input.file.seek(SeekFrom::Start(0)).map(|_| ()))
        .map_err(|e| failed(e.to_string()))?;
    let stdin = input.file.try_clone().map_err(|e| failed(e.to_string()))?;
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::from(stdin))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| failed(e.to_string()))?;
    let status = wait_within(&mut child, limit).map_err(failed)?;
    Ok(status.success())
}

/// Process environment variable.
pub(crate) fn env(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|value| !value.is_empty())
}

/// `true` when `program` exists as a file in some folder of the `PATH`.
pub(crate) fn on_path(program: &str) -> bool {
    env("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| is_file(&dir.join(program))))
}

fn is_file(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    /// A program that outlives any test deadline.
    fn hanging() -> (&'static str, &'static [&'static str]) {
        if cfg!(windows) {
            ("ping", &["-n", "20", "127.0.0.1"])
        } else {
            ("sleep", &["20"])
        }
    }

    #[test]
    fn a_tool_that_hangs_ends_with_an_error_at_the_deadline() {
        let (program, args) = hanging();
        let start = Instant::now();
        let result = run_within(program, args, Duration::from_millis(300));
        assert!(
            result.is_err_and(|e| e.to_string().contains("did not finish")),
            "the hang must be an error by time"
        );
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_tool_that_reads_nothing_does_not_hold_the_caller_either() {
        let (program, args) = hanging();
        // Larger than any pipe buffer: a pipe write would block on a tool
        // that never reads.
        let big = "x".repeat(256 * 1024);
        let start = Instant::now();
        let result = run_with_input_within(program, args, &big, Duration::from_millis(300));
        assert!(result.is_err());
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_tool_that_reads_its_input_gets_all_of_it() {
        let (program, args): (&str, &[&str]) = if cfg!(windows) {
            ("findstr", &["x"])
        } else {
            ("cat", &[])
        };
        let text = "x
"
        .repeat(128 * 1024);
        assert!(run_with_input_within(program, args, &text, Duration::from_secs(10)).unwrap());
    }

    #[test]
    fn output_and_exit_code_still_come_back() {
        let (program, args): (&str, &[&str]) = if cfg!(windows) {
            ("cmd", &["/C", "echo hi & exit 3"])
        } else {
            ("sh", &["-c", "echo hi; exit 3"])
        };
        let done = run(program, args).unwrap();
        assert_eq!(done.stdout.trim(), "hi");
        assert_eq!(done.code, Some(3));
        assert!(!done.success);
    }

    #[test]
    fn a_tool_that_does_not_exist_is_an_error() {
        assert!(run("iron-no-such-tool-xyz", &[]).is_err());
    }
}
