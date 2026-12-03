//! Translation of the keyboard into editing commands.

use super::*;
use crate::core::keyboard::{key_platform, KeyPlatform};

/// Default translation of keyboard input into editing commands (on top of [`KeyCode`]).
///
/// `multiline` enables Up/Down, PageUp/PageDown and Enter as a line break; in a
/// single line only Enter becomes [`EditCommand::Submit`]. `page_rows` is the jump of
/// PageUp/PageDown. Letters without Ctrl are not commands (the `TextInput` that follows
/// inserts them).
///
/// Shortcuts that become more than one command (Ctrl+K and Cmd+Backspace on macOS)
/// answer `None` here; use [`key_commands`] to get them.
pub fn key_command(event: &DomEvent, multiline: bool, page_rows: usize) -> Option<EditCommand> {
    let mut commands = key_commands(event, multiline, page_rows);
    if commands.len() == 1 {
        commands.pop()
    } else {
        None
    }
}

/// Like [`key_command`], but returns the whole sequence: preparatory movements
/// (which do not change the text) followed by the final command. Empty when
/// the key is not a command.
///
/// With [`KeyPlatform::Mac`] in [`crate::core::keyboard::key_platform`], the macOS
/// map applies: Cmd+arrows go to the start/end of the line or document,
/// Cmd+Backspace/Delete erase to the start/end of the line, Option+arrows and
/// Option+Backspace/Delete act by word, and Control (without Cmd) follows the
/// Emacs style: A/E start/end of line, K erases to the end, B/F/P/N move,
/// D and H erase.
pub fn key_commands(event: &DomEvent, multiline: bool, page_rows: usize) -> Vec<EditCommand> {
    let DomEventKind::KeyDown {
        ctrl, shift, alt, ..
    } = event.kind
    else {
        return Vec::new();
    };
    let Some(key) = KeyCode::from_event(event) else {
        return Vec::new();
    };
    if key_platform() == KeyPlatform::Mac {
        // `ctrl` is Ctrl or Cmd; Control alone is the physical Ctrl without Cmd.
        let control_only =
            ctrl && crate::js::events::held_control() && !crate::js::events::held_modifiers().ctrl;
        if control_only {
            return emacs(key, shift, multiline);
        }
        if alt && !ctrl {
            return option(key, shift);
        }
        if ctrl {
            if let Some(commands) = command_key(key, shift, multiline) {
                return commands;
            }
        }
    }
    standard(key, ctrl, shift, alt, multiline, page_rows)
        .into_iter()
        .collect()
}

fn mv(motion: Motion, extend: bool) -> EditCommand {
    EditCommand::Move { motion, extend }
}

fn line_start(multiline: bool) -> Motion {
    if multiline {
        Motion::LineStart
    } else {
        Motion::DocStart
    }
}

fn line_end(multiline: bool) -> Motion {
    if multiline {
        Motion::LineEnd
    } else {
        Motion::DocEnd
    }
}

/// Map common to all platforms (Ctrl = action modifier).
fn standard(
    key: KeyCode,
    ctrl: bool,
    shift: bool,
    alt: bool,
    multiline: bool,
    page_rows: usize,
) -> Option<EditCommand> {
    if alt {
        return None;
    }
    let mv = |motion| Some(mv(motion, shift));
    match key {
        KeyCode::ArrowLeft if ctrl => mv(Motion::WordLeft),
        KeyCode::ArrowRight if ctrl => mv(Motion::WordRight),
        KeyCode::ArrowLeft => mv(Motion::Left),
        KeyCode::ArrowRight => mv(Motion::Right),
        KeyCode::ArrowUp if multiline => mv(Motion::Up),
        KeyCode::ArrowDown if multiline => mv(Motion::Down),
        KeyCode::PageUp if multiline => mv(Motion::PageUp(page_rows.max(1))),
        KeyCode::PageDown if multiline => mv(Motion::PageDown(page_rows.max(1))),
        KeyCode::Home if ctrl => mv(Motion::DocStart),
        KeyCode::End if ctrl => mv(Motion::DocEnd),
        KeyCode::Home => mv(line_start(multiline)),
        KeyCode::End => mv(line_end(multiline)),
        KeyCode::Backspace if ctrl => Some(EditCommand::DeleteWordBack),
        KeyCode::Delete if ctrl => Some(EditCommand::DeleteWordForward),
        KeyCode::Backspace => Some(EditCommand::Backspace),
        KeyCode::Delete => Some(EditCommand::Delete),
        KeyCode::Enter if multiline && !ctrl => Some(EditCommand::InsertNewline),
        KeyCode::Enter => Some(EditCommand::Submit),
        KeyCode::A if ctrl => Some(EditCommand::SelectAll),
        KeyCode::Z if ctrl && shift => Some(EditCommand::Redo),
        KeyCode::Z if ctrl => Some(EditCommand::Undo),
        KeyCode::Y if ctrl => Some(EditCommand::Redo),
        KeyCode::C if ctrl => Some(EditCommand::Copy),
        KeyCode::X if ctrl => Some(EditCommand::Cut),
        KeyCode::V if ctrl => Some(EditCommand::Paste),
        _ => None,
    }
}

/// macOS, Cmd: arrows go to the line/document edges; Backspace and Delete
/// erase up to them. `None` lets the common map answer (Cmd+A/C/V/X/Z...).
fn command_key(key: KeyCode, shift: bool, multiline: bool) -> Option<Vec<EditCommand>> {
    let commands = match key {
        KeyCode::ArrowLeft => vec![mv(line_start(multiline), shift)],
        KeyCode::ArrowRight => vec![mv(line_end(multiline), shift)],
        KeyCode::ArrowUp => vec![mv(Motion::DocStart, shift)],
        KeyCode::ArrowDown => vec![mv(Motion::DocEnd, shift)],
        KeyCode::Backspace => vec![mv(line_start(multiline), true), EditCommand::Backspace],
        KeyCode::Delete => vec![mv(line_end(multiline), true), EditCommand::Delete],
        _ => return None,
    };
    Some(commands)
}

/// macOS, Option: movement and erasing by word. Other keys with
/// Option produce characters (the `TextInput` that follows inserts them).
fn option(key: KeyCode, shift: bool) -> Vec<EditCommand> {
    match key {
        KeyCode::ArrowLeft => vec![mv(Motion::WordLeft, shift)],
        KeyCode::ArrowRight => vec![mv(Motion::WordRight, shift)],
        KeyCode::Backspace => vec![EditCommand::DeleteWordBack],
        KeyCode::Delete => vec![EditCommand::DeleteWordForward],
        _ => Vec::new(),
    }
}

/// macOS, Control without Cmd: Emacs-style shortcuts of the system fields.
fn emacs(key: KeyCode, shift: bool, multiline: bool) -> Vec<EditCommand> {
    match key {
        KeyCode::A => vec![mv(line_start(multiline), shift)],
        KeyCode::E => vec![mv(line_end(multiline), shift)],
        KeyCode::B => vec![mv(Motion::Left, shift)],
        KeyCode::F => vec![mv(Motion::Right, shift)],
        KeyCode::P if multiline => vec![mv(Motion::Up, shift)],
        KeyCode::N if multiline => vec![mv(Motion::Down, shift)],
        KeyCode::D => vec![EditCommand::Delete],
        KeyCode::H => vec![EditCommand::Backspace],
        KeyCode::K => vec![mv(line_end(multiline), true), EditCommand::Delete],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::keyboard::set_key_platform;
    use crate::js::events::{set_held_control, set_held_modifiers, EventModifiers};

    fn key(code: u32, ctrl: bool, shift: bool, alt: bool) -> DomEvent {
        DomEvent::new(DomEventKind::KeyDown {
            key_code: code,
            shift,
            ctrl,
            alt,
        })
    }

    /// Keyboard state written by a test; dropping it puts back the defaults.
    /// The platform and the held modifiers are thread-locals, and wasm runs
    /// every test on one thread, so a test that left "Mac" behind changed
    /// the map of the tests after it.
    #[must_use]
    struct KeyState;

    impl Drop for KeyState {
        fn drop(&mut self) {
            set_key_platform(KeyPlatform::Other);
            set_held_control(false);
            set_held_modifiers(EventModifiers::default());
        }
    }

    /// macOS map with safe Cmd (`cmd`) or physical Control (`control`).
    fn mac(cmd: bool, control: bool) -> KeyState {
        set_key_platform(KeyPlatform::Mac);
        set_held_control(control);
        set_held_modifiers(EventModifiers {
            ctrl: cmd,
            shift: false,
            alt: false,
        });
        KeyState
    }

    const LEFT: u32 = 37;
    const RIGHT: u32 = 39;
    const UP: u32 = 38;
    const BACKSPACE: u32 = 8;
    const DELETE: u32 = 46;

    #[test]
    fn other_platforms_keep_the_standard_map() {
        set_key_platform(KeyPlatform::Other);
        assert_eq!(
            key_commands(&key(LEFT, true, false, false), false, 1),
            vec![mv(Motion::WordLeft, false)]
        );
        assert!(key_commands(&key(LEFT, false, false, true), false, 1).is_empty());
        assert_eq!(
            key_command(&key(65, true, false, false), false, 1),
            Some(EditCommand::SelectAll)
        );
    }

    #[test]
    fn mac_command_arrows_go_to_the_edges() {
        let _keys = mac(true, false);
        assert_eq!(
            key_commands(&key(LEFT, true, false, false), true, 1),
            vec![mv(Motion::LineStart, false)]
        );
        assert_eq!(
            key_commands(&key(RIGHT, true, true, false), false, 1),
            vec![mv(Motion::DocEnd, true)]
        );
        assert_eq!(
            key_commands(&key(UP, true, false, false), true, 1),
            vec![mv(Motion::DocStart, false)]
        );
        // Cmd+A, Cmd+Z and Cmd+Shift+Z stay in the common map.
        assert_eq!(
            key_command(&key(65, true, false, false), false, 1),
            Some(EditCommand::SelectAll)
        );
        assert_eq!(
            key_command(&key(90, true, true, false), false, 1),
            Some(EditCommand::Redo)
        );
    }

    #[test]
    fn mac_command_backspace_and_delete_cut_to_the_line_edges() {
        let _keys = mac(true, false);
        assert_eq!(
            key_commands(&key(BACKSPACE, true, false, false), true, 1),
            vec![mv(Motion::LineStart, true), EditCommand::Backspace]
        );
        assert_eq!(
            key_commands(&key(DELETE, true, false, false), true, 1),
            vec![mv(Motion::LineEnd, true), EditCommand::Delete]
        );
        // Sequences do not fit in `key_command`.
        assert_eq!(
            key_command(&key(BACKSPACE, true, false, false), true, 1),
            None
        );
    }

    #[test]
    fn mac_option_works_by_word_and_leaves_other_keys_to_text_input() {
        let _keys = mac(false, false);
        assert_eq!(
            key_commands(&key(LEFT, false, true, true), false, 1),
            vec![mv(Motion::WordLeft, true)]
        );
        assert_eq!(
            key_commands(&key(BACKSPACE, false, false, true), false, 1),
            vec![EditCommand::DeleteWordBack]
        );
        // Option+E is the dead key for the acute accent: it is not a command.
        assert!(key_commands(&key(69, false, false, true), false, 1).is_empty());
    }

    #[test]
    fn mac_control_follows_emacs() {
        let _keys = mac(false, true);
        assert_eq!(
            key_commands(&key(65, true, false, false), true, 1),
            vec![mv(Motion::LineStart, false)]
        );
        assert_eq!(
            key_commands(&key(69, true, false, false), false, 1),
            vec![mv(Motion::DocEnd, false)]
        );
        assert_eq!(
            key_commands(&key(75, true, false, false), true, 1),
            vec![mv(Motion::LineEnd, true), EditCommand::Delete]
        );
        assert_eq!(
            key_commands(&key(78, true, false, false), true, 1),
            vec![mv(Motion::Down, false)]
        );
        assert!(key_commands(&key(78, true, false, false), false, 1).is_empty());
        // With Cmd also held, the Cmd shortcut applies (select all).
        let _keys = mac(true, true);
        assert_eq!(
            key_command(&key(65, true, false, false), false, 1),
            Some(EditCommand::SelectAll)
        );
    }

    #[test]
    fn mac_control_k_deletes_to_the_end_of_the_line() -> Result<(), String> {
        let _keys = mac(false, true);
        let mut state = TextEditState::from_text("abc def\nnext");
        let layout = FixedAdvance {
            advance: 8.0,
            wrap_columns: None,
        };
        state.apply(
            EditCommand::SetSelection {
                anchor: 3,
                focus: 3,
            },
            &layout,
        );
        for command in key_commands(&key(75, true, false, false), true, 1) {
            state.apply(command, &layout);
        }
        if state.text() != "abc\nnext" {
            return Err(format!("text: {:?}", state.text()));
        }
        Ok(())
    }
}
