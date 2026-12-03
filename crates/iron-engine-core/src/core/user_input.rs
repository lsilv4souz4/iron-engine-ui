//! The user's own input as a host received it, for recorders and test
//! drivers (moved from `iron-host-winit` in E2).

/// The user's own input on the main window, as the host received it (logical
/// dp). Handed to the recorder of `set_input_recorder` of the host; input a
/// test driver injects with the `inject_*` methods is not reported.
#[derive(Clone, Debug, PartialEq)]
pub enum UserInput {
    /// The pointer moved to (`x`, `y`).
    PointerMove {
        /// Logical x.
        x: f32,
        /// Logical y.
        y: f32,
    },
    /// A mouse button went down (`pressed`) or up at (`x`, `y`); `button`
    /// 0 primary, 1 middle, 2 secondary.
    PointerButton {
        /// Pressed or released.
        pressed: bool,
        /// Button code.
        button: u8,
        /// Logical x.
        x: f32,
        /// Logical y.
        y: f32,
    },
    /// A wheel turn at (`x`, `y`) of `dx`, `dy` dp (positive `dy` scrolls up).
    Wheel {
        /// Logical x.
        x: f32,
        /// Logical y.
        y: f32,
        /// Horizontal delta.
        dx: f32,
        /// Vertical delta.
        dy: f32,
    },
    /// A key press by legacy key code (13 Enter, 9 Tab, 65 A...).
    Key {
        /// Legacy key code.
        key_code: u32,
        /// Shift held.
        shift: bool,
        /// The action modifier (Ctrl, Cmd on macOS) held.
        ctrl: bool,
        /// Alt held.
        alt: bool,
    },
    /// Text typed or committed by the input method.
    Text(String),
    /// One finger on a touch screen (`finger` tells contacts apart).
    Touch {
        /// Contact id.
        finger: u64,
        /// What the finger did.
        phase: UserTouch,
        /// Logical x.
        x: f32,
        /// Logical y.
        y: f32,
    },
}

/// What a finger did, in [`UserInput::Touch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserTouch {
    /// The finger touched the screen.
    Down,
    /// The finger moved.
    Move,
    /// The finger left the screen.
    Up,
    /// The system took the touch away.
    Cancel,
}

/// Receives [`UserInput`].
pub type InputRecorder = Box<dyn FnMut(&UserInput)>;
