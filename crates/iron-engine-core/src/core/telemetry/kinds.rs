//! Kinds of telemetry records: frame causes and waits, input, severity and milestones.

use crate::core::keyboard::vk;

/// A blocking wait inside a presented frame that is not CPU work of the
/// engine: the swapchain image acquisition (vsync / frame latency) and the
/// `present` call. Reported with [`TelemetryRecorder::frame_wait`](super::TelemetryRecorder::frame_wait) and
/// subtracted from the frame's CPU time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameWait {
    /// `Surface::get_current_texture` blocked waiting for a free image.
    Acquire,
    /// `Queue::present` blocked.
    Present,
}

/// Order-sensitive 64-bit fingerprint of a frame's scene buffers, used by the
/// telemetry to tell a frame that changed something visible from one that
/// reproduced the previous frame exactly. One multiply-xor per 32-bit word;
/// the host computes it only when telemetry is on.
#[derive(Debug, Clone, Copy)]
pub struct FrameFingerprint(u64);

impl Default for FrameFingerprint {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameFingerprint {
    /// Creates an empty fingerprint.
    pub fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
    #[inline]
    pub(super) fn word(&mut self, word: u64) {
        self.0 = (self.0 ^ word)
            .wrapping_mul(0x0000_0100_0000_01b3)
            .rotate_left(23);
    }
    pub(super) fn floats(&mut self, values: &[f32]) {
        for value in values {
            self.word(u64::from(value.to_bits()));
        }
    }
    pub(super) fn bytes(&mut self, bytes: &[u8]) {
        self.word(bytes.len() as u64);
        for chunk in bytes.chunks(8) {
            let mut word = [0u8; 8];
            if let Some(dst) = word.get_mut(..chunk.len()) {
                dst.copy_from_slice(chunk);
            }
            self.word(u64::from_le_bytes(word));
        }
    }
    /// Adds primitive instances (every field, bit-exact).
    pub fn instances(&mut self, instances: &[crate::scene::instance::GpuPrimitiveInstance]) {
        self.word(instances.len() as u64);
        for i in instances {
            for field in [
                &i.bounds,
                &i.clip_bounds,
                &i.corner_radii,
                &i.bg_color,
                &i.state_color,
                &i.border_color,
                &i.ripple_data,
                &i.shadow_data,
                &i.notch_data,
                &i.shadow_key,
            ] {
                self.floats(field);
            }
        }
    }
    /// Adds text commands: text, position, size, color, clip and icon.
    pub fn text(&mut self, commands: &[crate::core::widget::TextDrawCommand]) {
        self.word(commands.len() as u64);
        for c in commands {
            self.bytes(c.text.as_str().as_bytes());
            self.floats(&[c.x, c.baseline_y]);
            self.word(u64::from(c.size_pt));
            if c.weight != 0 {
                // Only styled text adds a word (old fingerprints stay).
                self.word(u64::from(c.weight) | 1 << 32);
            }
            self.floats(&c.color);
            self.floats(&c.clip_bounds);
            self.bytes(c.icon_path.unwrap_or("").as_bytes());
            self.bytes(c.owned_icon_path.as_deref().unwrap_or("").as_bytes());
            match c.material_symbol {
                Some((symbol, style)) => {
                    let style = match style {
                        md3_icons::MaterialSymbolStyle::Outlined => 1,
                        md3_icons::MaterialSymbolStyle::Rounded => 2,
                        md3_icons::MaterialSymbolStyle::Sharp => 3,
                    };
                    self.word(u64::from(u32::from(symbol)) | (style << 32));
                }
                None => self.word(u64::MAX),
            }
        }
    }
    /// Adds any other value that changes the picture (a count, a size).
    pub fn value(&mut self, value: u64) {
        self.word(value);
    }
    /// Returns the 64-bit fingerprint.
    pub fn finish(self) -> u64 {
        self.0
    }
}

/// Severity of a warning or a planning finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Informational finding.
    Info,
    /// Finding worth reviewing.
    Warn,
    /// Severe finding that should be fixed first.
    Critical,
}
impl Severity {
    /// Stable name, used in the JSON export.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Critical => "critical",
        }
    }
}

/// What a warning or finding is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Area {
    /// Performance: frame time, latency and throughput.
    Performance,
    /// Usability: input and interaction problems.
    Usability,
    /// Stability: errors and failures.
    Stability,
}
impl Area {
    /// Stable name, used in the JSON export.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Performance => "performance",
            Self::Usability => "usability",
            Self::Stability => "stability",
        }
    }
}

/// Startup milestones, in the order a native host reaches them. A device that
/// needs no window (Direct3D 11) opens while the window is being made, so its
/// milestones may come first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Milestone {
    /// The native window was created.
    WindowCreated,
    /// The GPU surface was configured.
    GpuSurface,
    /// A GPU adapter was selected.
    GpuAdapter,
    /// The GPU device was created.
    GpuDevice,
    /// The render pipelines were built.
    Pipelines,
    /// The first frame was presented.
    FirstFrame,
}
impl Milestone {
    /// All milestones, in startup order.
    pub const ALL: [Self; 6] = [
        Self::WindowCreated,
        Self::GpuSurface,
        Self::GpuAdapter,
        Self::GpuDevice,
        Self::Pipelines,
        Self::FirstFrame,
    ];
    /// Stable name, used in the JSON export.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WindowCreated => "window_created",
            Self::GpuSurface => "gpu_surface",
            Self::GpuAdapter => "gpu_adapter",
            Self::GpuDevice => "gpu_device",
            Self::Pipelines => "pipelines",
            Self::FirstFrame => "first_frame",
        }
    }
    pub(super) fn index(self) -> usize {
        self as usize
    }
}

/// Why a frame was drawn. When several apply, the first in this order wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FrameCause {
    /// The first frame of the run.
    Startup,
    /// Handled input (click, key, wheel, hover change) waited for it.
    Input,
    /// The window size or scale changed.
    Resize,
    /// Theme, text scale or density changed.
    Theme,
    /// A job posted to the main conductor asked for it.
    Job,
    /// A widget reported an active animation.
    Animation,
    /// Anything else (a widget wake-up, a GPU recovery redraw).
    Other,
}
impl FrameCause {
    /// All frame causes.
    pub const ALL: [Self; 7] = [
        Self::Startup,
        Self::Input,
        Self::Resize,
        Self::Theme,
        Self::Job,
        Self::Animation,
        Self::Other,
    ];
    /// Stable name, used in the JSON export.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Startup => "startup",
            Self::Input => "input",
            Self::Resize => "resize",
            Self::Theme => "theme",
            Self::Job => "job",
            Self::Animation => "animation",
            Self::Other => "other",
        }
    }
    pub(super) fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// Class of a key press. The key itself is never stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyCategory {
    /// A printable character (letters, digits, punctuation).
    Character,
    /// Tab, arrows, Home/End, Page Up/Down.
    Navigation,
    /// Backspace, Delete.
    Editing,
    /// Enter and Space (activate the focused control).
    Activation,
    /// A character with Ctrl, Alt or Cmd: a command.
    Shortcut,
    /// Escape and the F keys.
    Function,
    /// Any other key.
    Other,
}
/// Last printable ASCII code (`~`) and first code past DEL: the limits of the
/// codes that count as typed characters, not key identities.
const ASCII_TILDE: u32 = 126;
const FIRST_EXTENDED: u32 = 128;

impl KeyCategory {
    /// Classifies a legacy key code (as `DomEventKind::KeyDown` carries it).
    pub fn from_key_code(key_code: u32, ctrl: bool, alt: bool) -> Self {
        // Ctrl+Alt is AltGr on Windows keyboards: it types characters.
        let command = ctrl != alt;
        match key_code {
            vk::Tab | vk::PageUp..=vk::ArrowDown => Self::Navigation,
            vk::Backspace | vk::Delete => Self::Editing,
            vk::Enter | vk::Space if !command => Self::Activation,
            vk::Escape | vk::F1..=vk::F12 => Self::Function,
            0 => Self::Other,
            _ if command => Self::Shortcut,
            vk::PageUp..=ASCII_TILDE | FIRST_EXTENDED.. => Self::Character,
            _ => Self::Other,
        }
    }
    /// Stable name, used in the JSON export.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Character => "character",
            Self::Navigation => "navigation",
            Self::Editing => "editing",
            Self::Activation => "activation",
            Self::Shortcut => "shortcut",
            Self::Function => "function",
            Self::Other => "other",
        }
    }
}

/// Kind of a recorded input event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    /// A pointer button was pressed.
    PointerDown {
        /// Pointer button number.
        button: u8,
    },
    /// A pointer button was released.
    PointerUp {
        /// Pointer button number.
        button: u8,
    },
    /// Consecutive wheel steps within 300 ms are merged into one record.
    Wheel,
    /// A key was pressed.
    Key(KeyCategory),
    /// Committed input-method text: only its length is known.
    ImeCommit {
        /// Number of characters committed by the input method.
        chars: u32,
    },
    /// Focus moved to another widget.
    FocusChange {
        /// Whether the focus moved by keyboard.
        by_keyboard: bool,
    },
    /// An action requested by an assistive technology.
    AccessibilityAction,
    /// End of a hover span over a control (`value_ms` is the dwell).
    Hover,
    /// A component asked the host for feedback (haptics or an interface
    /// sound). Only the kind is kept. Not user input: it neither counts as
    /// activity nor waits for a frame.
    Feedback {
        /// What happened in the interface.
        kind: crate::core::feedback::FeedbackKind,
    },
}
impl InputKind {
    /// Stable name, used in the JSON export.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PointerDown { .. } => "pointer_down",
            Self::PointerUp { .. } => "pointer_up",
            Self::Wheel => "wheel",
            Self::Key(_) => "key",
            Self::ImeCommit { .. } => "ime_commit",
            Self::FocusChange { .. } => "focus_change",
            Self::AccessibilityAction => "accessibility_action",
            Self::Hover => "hover",
            Self::Feedback { .. } => "feedback",
        }
    }
    pub(super) fn is_pointer(self) -> bool {
        matches!(
            self,
            Self::PointerDown { .. } | Self::PointerUp { .. } | Self::Wheel
        )
    }
    pub(super) fn is_keyboard(self) -> bool {
        matches!(self, Self::Key(_) | Self::ImeCommit { .. })
    }
}
