//! # Keyboard keys
//!
//! `Md3Kbd` draws a shortcut as keycaps: <kbd>Ctrl</kbd>+<kbd>K</kbd> on
//! Windows, Linux and the web, <kbd>⌘</kbd><kbd>K</kbd> on macOS.
//!
//! - One keycap per key. On [`KeyPlatform::Mac`] the modifiers are symbols in
//!   the Mac order (`⌃⌥⇧⌘`, then the key) with no separator; on
//!   [`KeyPlatform::Other`] they are `Ctrl`, `Alt`, `Shift` and the key,
//!   joined by a small `+`. [`KeyChord::ctrl`] is the platform's action
//!   modifier, so it is `⌘` on macOS.
//! - The platform is [`key_platform`] read at layout;
//!   [`Md3Kbd::with_platform`] overrides it (tests, documentation).
//! - A keycap is a rounded rectangle in `surface_container_high` with a 1 dp
//!   `outline_variant` edge and a 2 dp bottom edge. The label is `LabelMedium`
//!   (the text pipeline has no monospace family, so it uses the theme font,
//!   centered in the cap). Two sizes: [`KbdSize::Small`] (inline in text and
//!   menus) and [`KbdSize::Medium`].
//! - Pixel-cheap: a single leaf widget paints every cap (two shapes and one
//!   text run per cap); there are no child widgets.
//! - The chord is a [`Prop`]: bind it to a signal and a rebinding repaints the
//!   caps in place (only this node is marked).
//!
//! Accessibility: a `StaticText` node whose name is the chord spoken in
//! words, from [`UiStrings`] (`"Control plus Shift plus P"`,
//! `"Command plus Shift plus P"` on macOS).
//!
//! RTL: under a right-to-left context the caps are laid out from right to
//! left, so the chord reads in the direction of the text around it.

use iron_controls::widget_kit::expressive_support::baseline_offset;
use std::sync::Arc;

use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::keyboard::{
    key_platform, KeyChord, KeyChordError, KeyCode, KeyPlatform,
};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::expressive_support::{shape, styled_text_width};

/// Separator between caps on Windows, Linux and the web.
const PLUS: &str = "+";

/// Size of the keycaps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KbdSize {
    /// Inline in text, menus and tooltips: 20 dp caps.
    Small,
    /// Standalone (help pages, the command palette): 24 dp caps.
    #[default]
    Medium,
}

impl KbdSize {
    fn cap_height(self) -> f32 {
        match self {
            Self::Small => 20.0,
            Self::Medium => 24.0,
        }
    }

    fn padding(self) -> f32 {
        match self {
            Self::Small => 4.0,
            Self::Medium => 6.0,
        }
    }

    fn radius(self) -> f32 {
        match self {
            Self::Small => 4.0,
            Self::Medium => 6.0,
        }
    }

    /// Space between two caps, and on each side of the `+`.
    fn gap(self) -> f32 {
        match self {
            Self::Small => 2.0,
            Self::Medium => 4.0,
        }
    }

    fn key(self) -> u64 {
        match self {
            Self::Small => 0,
            Self::Medium => 1,
        }
    }
}

/// One painted piece, placed at layout: a keycap or a `+` separator.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Piece {
    text: &'static str,
    /// Offset from the left edge of the widget (dp).
    x: f32,
    width: f32,
    text_width: f32,
    cap: bool,
}

/// Visible label of a key that stands as the main key of a chord.
fn key_cap(key: KeyCode, platform: KeyPlatform) -> &'static str {
    match (platform, key) {
        (KeyPlatform::Mac, KeyCode::Control) => "⌘",
        (KeyPlatform::Mac, KeyCode::Alt) => "⌥",
        (KeyPlatform::Mac, KeyCode::Shift) => "⇧",
        _ => key.name(),
    }
}

/// Caps of `chord` on `platform`, in reading order (left to right).
fn caps_of(chord: KeyChord, platform: KeyPlatform) -> Vec<&'static str> {
    let mut caps = Vec::with_capacity(4);
    let modifiers: [(bool, &'static str); 3] = match platform {
        // Mac order ⌃⌥⇧⌘; `ctrl` is the action modifier, ⌘.
        KeyPlatform::Mac => [(chord.alt, "⌥"), (chord.shift, "⇧"), (chord.ctrl, "⌘")],
        KeyPlatform::Other => [
            (chord.ctrl, "Ctrl"),
            (chord.alt, "Alt"),
            (chord.shift, "Shift"),
        ],
    };
    caps.extend(modifiers.iter().filter(|(on, _)| *on).map(|(_, cap)| *cap));
    caps.push(key_cap(chord.key, platform));
    caps
}

/// Spoken name of a key.
fn key_words(key: KeyCode, platform: KeyPlatform, strings: &UiStrings) -> &'static str {
    match (platform, key) {
        (KeyPlatform::Mac, KeyCode::Control) => strings.kbd_command,
        (KeyPlatform::Mac, KeyCode::Alt) => strings.kbd_option,
        (KeyPlatform::Other, KeyCode::Control) => strings.kbd_control,
        (_, KeyCode::Shift) => strings.kbd_shift,
        _ => key.name(),
    }
}

/// The chord in words: `"Control plus Shift plus P"`. The action modifier
/// comes first on every platform, as people say it.
fn spoken(chord: KeyChord, platform: KeyPlatform, strings: &UiStrings) -> String {
    let (action, alt) = match platform {
        KeyPlatform::Mac => (strings.kbd_command, strings.kbd_option),
        KeyPlatform::Other => (strings.kbd_control, "Alt"),
    };
    let words: Vec<&str> = [
        (chord.ctrl, action),
        (chord.alt, alt),
        (chord.shift, strings.kbd_shift),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .map(|(_, word)| *word)
    .chain(std::iter::once(key_words(chord.key, platform, strings)))
    .collect();
    words.join(strings.kbd_plus)
}

/// A keyboard shortcut drawn as keycaps.
///
/// ```ignore
/// let save = Md3Kbd::new(KeyChord::new(KeyCode::S).ctrl());
/// let palette = Md3Kbd::parse("Ctrl+Shift+P")?.with_size(KbdSize::Small);
/// ```
#[derive(Debug)]
pub struct Md3Kbd {
    id: WidgetId,
    chord: KeyChord,
    chord_bind: Option<Bind<KeyChord>>,
    size: KbdSize,
    platform_override: Option<KeyPlatform>,
    platform: KeyPlatform,
    rtl: bool,
    metrics: UiMetrics,
    strings: &'static UiStrings,
    pieces: Vec<Piece>,
    width: f32,
    height: f32,
    retained: Retained,
}

impl Md3Kbd {
    /// Keycaps for `chord` (a fixed chord or a signal).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(chord: impl Into<Prop<KeyChord>>) -> Self {
        let chord = chord.into();
        let current = chord
            .get_untracked()
            .unwrap_or(KeyChord::new(KeyCode::Space));
        let retained = Retained::new();
        let chord_bind = chord
            .is_dynamic()
            .then(|| Bind::new(chord).marking(retained.handle(), Dirty::LAYOUT | Dirty::PAINT));
        Self {
            id: WidgetId::next(),
            chord: current,
            chord_bind,
            size: KbdSize::Medium,
            platform_override: None,
            platform: key_platform(),
            rtl: false,
            metrics: UiMetrics::default(),
            strings: UiStrings::of(Locale::default()),
            pieces: Vec::new(),
            width: 0.0,
            height: KbdSize::Medium.cap_height(),
            retained,
        }
    }

    /// Keycaps for a chord written as text: `"Ctrl+Shift+P"`, `"Alt+F4"`,
    /// `"Cmd+K"` (the syntax of [`KeyChord::parse`]).
    pub fn parse(text: &str) -> Result<Self, KeyChordError> {
        KeyChord::parse(text).map(Self::new)
    }

    with_id_builder!();

    /// Small (inline) or medium (default) caps.
    pub fn with_size(mut self, size: KbdSize) -> Self {
        self.size = size;
        self
    }

    /// Draws the caps for `platform` instead of the one read at layout.
    pub fn with_platform(mut self, platform: KeyPlatform) -> Self {
        self.platform_override = Some(platform);
        self
    }

    /// Replaces the chord (marks layout and paint when it changes).
    pub fn set_chord(&mut self, chord: KeyChord) {
        if self.chord != chord {
            self.chord = chord;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// The chord drawn.
    pub fn chord(&self) -> KeyChord {
        self.chord
    }

    /// Size of the caps.
    pub fn size(&self) -> KbdSize {
        self.size
    }

    /// Platform the caps are drawn for: the override, or the one read at
    /// the last layout.
    pub fn platform(&self) -> KeyPlatform {
        self.platform_override.unwrap_or(self.platform)
    }

    /// Labels of the caps, in reading order: `["Ctrl", "Shift", "P"]`, or
    /// `["⇧", "⌘", "P"]` on macOS.
    pub fn caps(&self) -> Vec<&'static str> {
        caps_of(self.chord, self.platform())
    }

    /// The chord in words, as the accessible name says it.
    pub fn spoken_label(&self) -> String {
        spoken(self.chord, self.platform(), self.strings)
    }

    /// Width of the caps after layout (dp).
    pub(crate) fn measured_width(&self) -> f32 {
        self.width
    }

    /// Places the caps and separators; returns the total width.
    fn place(&mut self) {
        let kbd = self.metrics.components().kbd;
        let style = self.metrics.type_style(TypeRole::LabelMedium);
        let height = self
            .size
            .cap_height()
            .max(style.line_height + kbd.edge + kbd.bottom_edge);
        let gap = self.size.gap();
        let platform = self.platform();
        let mut pieces = Vec::with_capacity(7);
        let mut x = 0.0;
        for (i, cap) in caps_of(self.chord, platform).into_iter().enumerate() {
            if i > 0 {
                match platform {
                    KeyPlatform::Mac => x += gap,
                    KeyPlatform::Other => {
                        let w = styled_text_width(PLUS, &style);
                        pieces.push(Piece {
                            text: PLUS,
                            x: x + gap,
                            width: w,
                            text_width: w,
                            cap: false,
                        });
                        x += w + 2.0 * gap;
                    }
                }
            }
            let text_width = styled_text_width(cap, &style);
            let width = (text_width + 2.0 * self.size.padding()).max(height);
            pieces.push(Piece {
                text: cap,
                x,
                width,
                text_width,
                cap: true,
            });
            x += width;
        }
        if self.rtl {
            for piece in &mut pieces {
                piece.x = x - piece.x - piece.width;
            }
        }
        self.pieces = pieces;
        self.width = x;
        self.height = height;
    }

    fn layout_key(&self) -> u64 {
        let chord = &self.chord;
        u64::from(chord.key.vk())
            | u64::from(chord.ctrl) << 16
            | u64::from(chord.shift) << 17
            | u64::from(chord.alt) << 18
            | u64::from(self.platform() == KeyPlatform::Mac) << 19
            | u64::from(self.rtl) << 20
            | self.size.key() << 21
    }
}

impl Widget for Md3Kbd {
    fn ignores_position(&self) -> bool {
        true
    }
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        self.platform = key_platform();
        self.rtl = ctx.is_rtl();
        if let Some(bind) = &self.chord_bind {
            bind.apply(&mut self.chord);
        }
        self.place();
        let style = FlexDivStyle::row()
            .with_width(CssValue::Dp(self.width))
            .with_height(CssValue::Dp(self.height));
        let key = self.layout_key();
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let kbd = self.metrics.components().kbd;
        let radius = self.size.radius();
        let top = rect.y + (rect.height - self.height) * 0.5;
        for piece in self.pieces.iter().filter(|p| p.cap) {
            let outer = LayoutRect::new(rect.x + piece.x, top, piece.width, self.height);
            // The edge is the outer shape; the face sits on it, inset by the
            // theme's edge on the sides and the top and by its bottom edge
            // from the bottom.
            out.push(shape(
                outer,
                clip,
                [radius; 4],
                s.outline_variant,
                Argb::TRANSPARENT,
                0.0,
            ));
            let face = LayoutRect::new(
                outer.x + kbd.edge,
                outer.y + kbd.edge,
                (outer.width - 2.0 * kbd.edge).max(0.0),
                (outer.height - kbd.edge - kbd.bottom_edge).max(0.0),
            );
            out.push(shape(
                face,
                clip,
                [(radius - kbd.edge).max(0.0); 4],
                s.surface_container_high,
                Argb::TRANSPARENT,
                0.0,
            ));
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let kbd = self.metrics.components().kbd;
        let style = self.metrics.type_style(TypeRole::LabelMedium);
        let top = rect.y + (rect.height - self.height) * 0.5;
        // Centered on the face (the bottom edge is not part of it).
        let face_height = self.height - kbd.edge - kbd.bottom_edge;
        let baseline = top + kbd.edge + face_height * 0.5 + baseline_offset(style.size);
        let clip = clip.intersect(rect).to_array();
        for piece in &self.pieces {
            let color = if piece.cap {
                s.on_surface
            } else {
                s.on_surface_variant
            };
            out.push(TextDrawCommand::styled(
                piece.text,
                rect.x + piece.x + (piece.width - piece.text_width) * 0.5,
                baseline,
                &style,
                color.to_linear_f32_rgba(),
                clip,
            ));
        }
    }

    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.chord_bind.as_ref(), &wake);
    }

    fn tick(&mut self, _dt: f32) -> bool {
        false
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::StaticText, rect)
                .with_label(self.spoken_label()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::core::graph::Signal;

    fn ctrl_shift_p() -> KeyChord {
        KeyChord::new(KeyCode::P).ctrl().shift()
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    fn laid_out(mut kbd: Md3Kbd, locale: Locale) -> Md3Kbd {
        let mut engine = LayoutEngine::new();
        let ctx = CssContext::default().with_locale(locale);
        kbd.layout(&mut engine, &ctx);
        kbd
    }

    #[test]
    fn kbd_other_platforms_use_words_joined_by_plus() {
        let kbd = Md3Kbd::new(ctrl_shift_p()).with_platform(KeyPlatform::Other);
        assert_eq!(kbd.caps(), vec!["Ctrl", "Shift", "P"]);
        let all = Md3Kbd::new(KeyChord::new(KeyCode::F4).ctrl().alt().shift())
            .with_platform(KeyPlatform::Other);
        assert_eq!(all.caps(), vec!["Ctrl", "Alt", "Shift", "F4"]);
        let kbd = laid_out(kbd, Locale::EnUs);
        let texts: Vec<&str> = kbd.pieces.iter().map(|p| p.text).collect();
        assert_eq!(texts, vec!["Ctrl", "+", "Shift", "+", "P"]);
        assert_eq!(kbd.pieces.iter().filter(|p| p.cap).count(), 3);
    }

    #[test]
    fn kbd_mac_uses_symbols_in_mac_order() {
        let kbd = Md3Kbd::new(ctrl_shift_p()).with_platform(KeyPlatform::Mac);
        assert_eq!(kbd.caps(), vec!["⇧", "⌘", "P"]);
        let all = Md3Kbd::new(KeyChord::new(KeyCode::K).ctrl().alt().shift())
            .with_platform(KeyPlatform::Mac);
        assert_eq!(all.caps(), vec!["⌥", "⇧", "⌘", "K"]);
        // Same chord: ⌘K on macOS, Ctrl+K elsewhere.
        let cmd_k = KeyChord::new(KeyCode::K).ctrl();
        assert_eq!(
            Md3Kbd::new(cmd_k).with_platform(KeyPlatform::Mac).caps(),
            vec!["⌘", "K"]
        );
        assert_eq!(
            Md3Kbd::new(cmd_k).with_platform(KeyPlatform::Other).caps(),
            vec!["Ctrl", "K"]
        );
        let kbd = laid_out(kbd, Locale::EnUs);
        assert!(kbd.pieces.iter().all(|p| p.cap), "no separator on macOS");
        assert_eq!(kbd.pieces.len(), 3);
    }

    #[test]
    fn kbd_platform_defaults_to_the_thread_platform_at_layout() {
        let kbd = laid_out(Md3Kbd::new(ctrl_shift_p()), Locale::EnUs);
        assert_eq!(kbd.platform(), key_platform());
    }

    #[test]
    fn kbd_spoken_label_en_us() {
        let other = laid_out(
            Md3Kbd::new(ctrl_shift_p()).with_platform(KeyPlatform::Other),
            Locale::EnUs,
        );
        assert_eq!(other.spoken_label(), "Control plus Shift plus P");
        let mac = laid_out(
            Md3Kbd::new(ctrl_shift_p()).with_platform(KeyPlatform::Mac),
            Locale::EnUs,
        );
        assert_eq!(mac.spoken_label(), "Command plus Shift plus P");
        let alt = laid_out(
            Md3Kbd::new(KeyChord::new(KeyCode::F4).alt()).with_platform(KeyPlatform::Other),
            Locale::EnUs,
        );
        assert_eq!(alt.spoken_label(), "Alt plus F4");
        let option = laid_out(
            Md3Kbd::new(KeyChord::new(KeyCode::F4).alt()).with_platform(KeyPlatform::Mac),
            Locale::EnUs,
        );
        assert_eq!(option.spoken_label(), "Option plus F4");
        let rect = LayoutRect::new(0.0, 0.0, 80.0, 24.0);
        let node = other.accessibility_node(rect);
        assert_eq!(
            node.as_ref().map(|n| n.role),
            Some(AccessibilityRole::StaticText)
        );
        assert_eq!(
            node.and_then(|n| n.label),
            Some("Control plus Shift plus P".to_string())
        );
    }

    #[test]
    fn kbd_spoken_label_pt_br() {
        let other = laid_out(
            Md3Kbd::new(ctrl_shift_p()).with_platform(KeyPlatform::Other),
            Locale::PtBr,
        );
        assert_eq!(other.spoken_label(), "Control mais Shift mais P");
        let mac = laid_out(
            Md3Kbd::new(KeyChord::new(KeyCode::K).ctrl().alt()).with_platform(KeyPlatform::Mac),
            Locale::PtBr,
        );
        assert_eq!(mac.spoken_label(), "Comando mais Opção mais K");
    }

    #[test]
    fn kbd_parse_accepts_chords_and_reports_errors() {
        let kbd = Md3Kbd::parse("Ctrl+Shift+P").map(|k| k.chord());
        assert_eq!(kbd, Ok(ctrl_shift_p()));
        assert_eq!(
            Md3Kbd::parse("Ctrl+Shift").map(|k| k.chord()),
            Err(KeyChordError::MissingKey)
        );
        assert_eq!(
            Md3Kbd::parse("Ctrl+A+B").map(|k| k.chord()),
            Err(KeyChordError::TwoKeys)
        );
        assert_eq!(
            Md3Kbd::parse("Ctrl+Banana").map(|k| k.chord()),
            Err(KeyChordError::UnknownKey("Banana".to_string()))
        );
    }

    #[test]
    fn kbd_tick_is_false_and_rests() {
        let mut kbd = laid_out(Md3Kbd::new(ctrl_shift_p()), Locale::EnUs);
        assert!(!kbd.tick(0.016));
        // The scheduler settles a widget whose `tick` returned false.
        kbd.retained.flags().settle_tick();
        assert!(kbd.tick_idle());
        assert!(kbd.layout_clean());
    }

    #[test]
    fn kbd_follows_a_chord_signal() {
        let chord = Signal::new(ctrl_shift_p());
        let kbd = Md3Kbd::new(chord).with_platform(KeyPlatform::Other);
        let mut kbd = laid_out(kbd, Locale::EnUs);
        assert!(kbd.layout_clean());
        chord.set(KeyChord::new(KeyCode::K).ctrl());
        assert!(!kbd.layout_clean(), "a new chord marks the layout");
        let mut engine = LayoutEngine::new();
        kbd.layout(&mut engine, &CssContext::default());
        assert_eq!(kbd.caps(), vec!["Ctrl", "K"]);
    }

    #[test]
    fn kbd_caps_have_a_thicker_bottom_edge_and_mirror_in_rtl() {
        let kbd = laid_out(
            Md3Kbd::new(KeyChord::new(KeyCode::K).ctrl()).with_platform(KeyPlatform::Other),
            Locale::EnUs,
        );
        let theme = ThemeManager::default();
        let mut shapes = Vec::new();
        let rect = LayoutRect::new(10.0, 10.0, kbd.measured_width(), kbd.height);
        kbd.render(rect, rect, &theme, &mut shapes);
        // Two caps, each an edge and a face.
        assert_eq!(shapes.len(), 4);
        let edge = shapes[0].bounds;
        let face = shapes[1].bounds;
        assert!(
            (face[0] - edge[0] - md3_design::ComponentMetrics::MATERIAL3.kbd.edge).abs() < 0.01
        );
        assert!(
            (face[1] - edge[1] - md3_design::ComponentMetrics::MATERIAL3.kbd.edge).abs() < 0.01
        );
        let edge_bottom = edge[1] + edge[3];
        let face_bottom = face[1] + face[3];
        assert!(
            (edge_bottom - face_bottom - md3_design::ComponentMetrics::MATERIAL3.kbd.bottom_edge)
                .abs()
                < 0.01
        );
        let mut texts = Vec::new();
        kbd.render_text(rect, rect, &theme, &mut texts);
        assert_eq!(texts.len(), 3, "Ctrl, + and K");

        // RTL: the key comes first from the left.
        let mut rtl =
            Md3Kbd::new(KeyChord::new(KeyCode::K).ctrl()).with_platform(KeyPlatform::Other);
        let mut engine = LayoutEngine::new();
        let ctx =
            CssContext::default().with_direction(iron_engine_core::core::theme::TextDirection::Rtl);
        rtl.layout(&mut engine, &ctx);
        let first = rtl.pieces.iter().min_by(|a, b| a.x.total_cmp(&b.x));
        assert_eq!(first.map(|p| p.text), Some("K"));
    }
}
