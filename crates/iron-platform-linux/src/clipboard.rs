//! Text clipboard using whichever tool is available in the session:
//! `wl-paste`/`wl-copy` (Wayland), `xclip` or `xsel` (X11).
//!
//! HTML is not written (`supports_html` stays `false`): each tool
//! offers a single content type at a time. `xclip -t text/html` advertises only
//! `text/html`, and pasting as plain text fails; `wl-copy --type text/html`
//! also advertises `text/plain`, but delivers the markup in place of the text.
//! Writing the HTML would lose the plain text that the contract requires.

use crate::system::{env, on_path, run, run_with_input};
use crate::LinuxPlatform;
use iron_platform::{Clipboard, PlatformError, PlatformResult};

/// Chosen clipboard tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClipTool {
    Wayland,
    Xclip,
    Xsel,
}

impl ClipTool {
    /// Program and arguments to read the text.
    pub(crate) fn read_command(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Wayland => ("wl-paste", &["--no-newline", "--type", "text/plain"]),
            Self::Xclip => ("xclip", &["-selection", "clipboard", "-out"]),
            Self::Xsel => ("xsel", &["--clipboard", "--output"]),
        }
    }

    /// Program and arguments to write the text (read from standard input).
    pub(crate) fn write_command(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Wayland => ("wl-copy", &["--type", "text/plain;charset=utf-8"]),
            Self::Xclip => ("xclip", &["-selection", "clipboard", "-in"]),
            Self::Xsel => ("xsel", &["--clipboard", "--input"]),
        }
    }
}

/// Chooses the tool based on the graphical session and on what is installed.
/// Wayland first; without `wl-clipboard`, the X11 ones still work via XWayland.
pub(crate) fn choose(wayland: bool, x11: bool, has: &dyn Fn(&str) -> bool) -> Option<ClipTool> {
    if wayland && has("wl-copy") && has("wl-paste") {
        return Some(ClipTool::Wayland);
    }
    if x11 {
        if has("xclip") {
            return Some(ClipTool::Xclip);
        }
        if has("xsel") {
            return Some(ClipTool::Xsel);
        }
    }
    None
}

fn current_tool() -> PlatformResult<ClipTool> {
    choose(
        env("WAYLAND_DISPLAY").is_some(),
        env("DISPLAY").is_some(),
        &on_path,
    )
    .ok_or_else(|| {
        PlatformError::unsupported("clipboard (no wl-clipboard, xclip or xsel)", "linux")
    })
}

impl Clipboard for LinuxPlatform {
    fn clipboard_platform(&self) -> &'static str {
        "linux"
    }

    fn get_text(&self) -> PlatformResult<String> {
        let tool = current_tool()?;
        let (program, args) = tool.read_command();
        let done = run(program, args)?;
        if done.success {
            Ok(done.stdout)
        } else if tool == ClipTool::Wayland && done.code == Some(1) {
            // `wl-paste` exits with 1 when the clipboard is empty.
            Ok(String::new())
        } else {
            Err(PlatformError::Failed(format!(
                "{program} exited with an error"
            )))
        }
    }

    fn set_text(&self, text: &str) -> PlatformResult<()> {
        let (program, args) = current_tool()?.write_command();
        if run_with_input(program, args, text)? {
            Ok(())
        } else {
            Err(PlatformError::Failed(format!(
                "{program} exited with an error"
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn having(tools: &'static [&'static str]) -> impl Fn(&str) -> bool {
        move |name| tools.contains(&name)
    }

    #[test]
    fn wayland_prefers_wl_clipboard_and_falls_back_to_x11_tools() {
        let all = having(&["wl-copy", "wl-paste", "xclip", "xsel"]);
        assert_eq!(choose(true, true, &all), Some(ClipTool::Wayland));
        assert_eq!(choose(false, true, &all), Some(ClipTool::Xclip));
        assert_eq!(choose(true, true, &having(&["xsel"])), Some(ClipTool::Xsel));
        assert_eq!(choose(true, false, &having(&["xclip"])), None);
        assert_eq!(choose(false, false, &all), None);
    }

    #[test]
    fn commands_target_the_clipboard_selection() {
        assert!(ClipTool::Xclip.read_command().1.contains(&"clipboard"));
        assert!(ClipTool::Xsel.write_command().1.contains(&"--clipboard"));
        assert_eq!(ClipTool::Wayland.write_command().0, "wl-copy");
    }
}
