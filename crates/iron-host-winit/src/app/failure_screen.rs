//! The error screen shown when the GPU cannot be recovered.
//!
//! [`GpuRecoveryStatus::Exhausted`](crate::GpuRecoveryStatus::Exhausted)
//! (a validation fault, or every recovery attempt used up) used to leave the
//! window black: the host had discarded the GPU generation and drew nothing.
//! The screen is drawn on the CPU with [`Canvas2D`] and handed to the
//! platform with [`NativeWindowQueries::present_pixels`] (GDI on Windows,
//! `ANativeWindow_lock` on Android): a title, one sentence and a "Try again"
//! button that retries GPU initialization in the same process, so the app
//! keeps its state.
//!
//! It is drawn on `RedrawRequested` only. The host loop asks for a redraw when
//! the screen first shows and when the size, scale, theme or locale it was
//! drawn for changes; at rest it does no work. While it shows, input goes to
//! the button alone and never reaches the widget tree.

use super::*;
use crate::platform::NativeWindowQueries;
use iron_engine_core::scene::canvas::{
    Canvas2D, CanvasColor, CanvasFont, CanvasText, TextBaseline,
};
use iron_engine_core::text::atlas::GlyphAtlas;

/// Side margin and the widest the text column gets, in dp.
const MARGIN: f32 = 24.0;
const MAX_COLUMN: f32 = 560.0;
/// Title (M3 headline small), body (body large) and button label (label large).
const TITLE: (f32, f32, u16) = (24.0, 32.0, 400);
const BODY: (f32, f32, u16) = (16.0, 24.0, 400);
const LABEL: (f32, u16) = (14.0, 500);
const TITLE_GAP: f32 = 16.0;
const BUTTON_GAP: f32 = 32.0;
/// The button is a full touch target tall, with M3's 24 dp side padding.
const BUTTON_HEIGHT: f32 = 48.0;
const BUTTON_PADDING: f32 = 24.0;

/// The three texts of the screen, in the app's locale.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FailureTexts<'a> {
    pub(crate) title: &'a str,
    pub(crate) body: &'a str,
    pub(crate) retry: &'a str,
}

impl FailureTexts<'static> {
    pub(crate) fn of(strings: &'static iron_engine_core::locale::UiStrings) -> Self {
        Self {
            title: strings.gpu_failure_title,
            body: strings.gpu_failure_body,
            retry: strings.gpu_failure_retry,
        }
    }
}

/// One line of text and its box, in dp.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TextLine {
    pub(crate) text: String,
    pub(crate) rect: LayoutRect,
    pub(crate) size: f32,
    pub(crate) weight: u16,
}

/// Where everything goes on a window, in dp.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FailureLayout {
    /// Window size in dp.
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) title: Vec<TextLine>,
    pub(crate) body: Vec<TextLine>,
    pub(crate) button: LayoutRect,
    pub(crate) label: TextLine,
}

/// Breaks `text` into lines no wider than `max` (by words; a word wider
/// than a line, or a script without spaces, by characters).
fn wrap(text: &str, max: f32, measure: &mut dyn FnMut(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let candidate = if line.is_empty() {
            word.to_owned()
        } else {
            format!("{line} {word}")
        };
        if measure(&candidate) <= max {
            line = candidate;
            continue;
        }
        if !line.is_empty() {
            lines.push(std::mem::take(&mut line));
        }
        if measure(word) <= max {
            line = word.to_owned();
            continue;
        }
        for ch in word.chars() {
            let mut candidate = line.clone();
            candidate.push(ch);
            if !line.is_empty() && measure(&candidate) > max {
                lines.push(std::mem::replace(&mut line, ch.to_string()));
            } else {
                line = candidate;
            }
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Lays the screen out on a window of `width_px` × `height_px` physical
/// pixels at `scale` pixels per dp: a centered column with the title, the
/// sentence and the button. `measure(text, size, weight)` is the width of a
/// text in dp.
pub(crate) fn layout_failure_screen(
    width_px: u32,
    height_px: u32,
    scale: f32,
    texts: FailureTexts<'_>,
    measure: &mut dyn FnMut(&str, f32, u16) -> f32,
) -> FailureLayout {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let width = width_px.max(1) as f32 / scale;
    let height = height_px.max(1) as f32 / scale;
    let column = (width - 2.0 * MARGIN).clamp(1.0, MAX_COLUMN);
    let center = width / 2.0;
    let mut block = |text: &str, (size, line_height, weight): (f32, f32, u16)| {
        wrap(text, column, &mut |t| measure(t, size, weight))
            .into_iter()
            .map(|text| {
                let w = measure(&text, size, weight).min(column);
                TextLine {
                    text,
                    rect: LayoutRect::new(center - w / 2.0, 0.0, w, line_height),
                    size,
                    weight,
                }
            })
            .collect::<Vec<_>>()
    };
    let mut title = block(texts.title, TITLE);
    let mut body = block(texts.body, BODY);
    let label_width = measure(texts.retry, LABEL.0, LABEL.1).min(column - 2.0 * BUTTON_PADDING);
    let button_width =
        (label_width + 2.0 * BUTTON_PADDING).clamp(BUTTON_HEIGHT, column.max(BUTTON_HEIGHT));
    let lines_height = |lines: &[TextLine]| lines.iter().map(|l| l.rect.height).sum::<f32>();
    let total = lines_height(&title) + TITLE_GAP + lines_height(&body) + BUTTON_GAP + BUTTON_HEIGHT;
    // Centered; a window too short for the column starts at the margin.
    let mut y = ((height - total) / 2.0).max(MARGIN.min(height / 8.0));
    for line in title.iter_mut() {
        line.rect.y = y;
        y += line.rect.height;
    }
    y += TITLE_GAP;
    for line in body.iter_mut() {
        line.rect.y = y;
        y += line.rect.height;
    }
    y += BUTTON_GAP;
    let button = LayoutRect::new(center - button_width / 2.0, y, button_width, BUTTON_HEIGHT);
    let label = TextLine {
        text: texts.retry.to_owned(),
        rect: LayoutRect::new(
            center - label_width / 2.0,
            y + (BUTTON_HEIGHT - 20.0) / 2.0,
            label_width,
            20.0,
        ),
        size: LABEL.0,
        weight: LABEL.1,
    };
    FailureLayout {
        width,
        height,
        title,
        body,
        button,
        label,
    }
}

/// Theme colors of the screen.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FailureColors {
    pub(crate) surface: CanvasColor,
    pub(crate) on_surface: CanvasColor,
    pub(crate) on_surface_variant: CanvasColor,
    pub(crate) primary: CanvasColor,
    pub(crate) on_primary: CanvasColor,
}

impl FailureColors {
    pub(crate) fn of(theme: &ThemeManager) -> Self {
        let scheme = theme.scheme();
        let color = |argb: md3_design::color::Argb| CanvasColor::from_argb(argb.0 | 0xFF00_0000);
        Self {
            surface: color(scheme.surface),
            on_surface: color(scheme.on_surface),
            on_surface_variant: color(scheme.on_surface_variant),
            primary: color(scheme.primary),
            on_primary: color(scheme.on_primary),
        }
    }
}

/// Text engine of the screen, created the first time the screen shows.
pub(crate) struct FailureText {
    atlas: GlyphAtlas,
    canvas: CanvasText,
}

impl FailureText {
    pub(crate) fn new() -> Self {
        Self {
            atlas: GlyphAtlas::new(1),
            canvas: CanvasText::new(),
        }
    }

    /// Width in dp of `text` at `size` and `weight`.
    pub(crate) fn measure(&mut self, text: &str, size: f32, weight: u16) -> f32 {
        let mut probe = Canvas2D::new(1.0, 1.0, 1.0);
        probe.state_mut().font = CanvasFont { size, weight };
        probe.measure_text(&mut self.atlas, text).width
    }
}

/// Draws `layout` into exactly `width_px` × `height_px` opaque RGBA pixels
/// (rows top to bottom).
pub(crate) fn render_failure_screen(
    layout: &FailureLayout,
    width_px: u32,
    height_px: u32,
    scale: f32,
    colors: FailureColors,
    text: &mut FailureText,
) -> Vec<u8> {
    let mut canvas = Canvas2D::new(layout.width, layout.height, scale);
    canvas.clear(colors.surface);
    let mut line = |canvas: &mut Canvas2D, l: &TextLine, color: CanvasColor| {
        canvas.set_fill(color);
        let state = canvas.state_mut();
        state.font = CanvasFont {
            size: l.size,
            weight: l.weight,
        };
        state.text_baseline = TextBaseline::Middle;
        canvas.fill_text(
            &mut text.canvas,
            &mut text.atlas,
            &l.text,
            l.rect.x,
            l.rect.y + l.rect.height / 2.0,
        );
    };
    for l in &layout.title {
        line(&mut canvas, l, colors.on_surface);
    }
    for l in &layout.body {
        line(&mut canvas, l, colors.on_surface_variant);
    }
    // A pill: M3 filled buttons have fully rounded corners.
    let b = layout.button;
    let r = b.height / 2.0;
    canvas.fill_rect(
        LayoutRect::new(b.x + r, b.y, (b.width - 2.0 * r).max(0.0), b.height),
        colors.primary,
    );
    canvas.fill_circle(b.x + r, b.y + r, r, colors.primary);
    canvas.fill_circle(b.x + b.width - r, b.y + r, r, colors.primary);
    line(&mut canvas, &layout.label, colors.on_primary);
    // The canvas rounds its size up; the window wants its exact size.
    let (cw, ch) = canvas.size_px();
    let (w, h) = (width_px as usize, height_px as usize);
    let fill = [colors.surface.r, colors.surface.g, colors.surface.b, 255];
    let mut out = Vec::with_capacity(w * h * 4);
    let pixels = canvas.pixels();
    for y in 0..h {
        let row = (y < ch as usize)
            .then(|| pixels.get(y * cw as usize * 4..(y + 1) * cw as usize * 4))
            .flatten()
            .unwrap_or(&[]);
        let copied = row.len().min(w * 4);
        out.extend(row.iter().take(copied));
        for _ in copied / 4..w {
            out.extend_from_slice(&fill);
        }
    }
    // Opaque everywhere (the background is), so premultiplied is straight.
    for px in out.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
    out
}

/// What the screen was last drawn for: size, scale, theme (and locale).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FailureKey {
    size: [u32; 2],
    scale_bits: u32,
    theme_revision: u64,
}

/// State of the error screen in the host.
#[derive(Default)]
pub(crate) struct FailureScreen {
    text: Option<FailureText>,
    /// Layout of the last frame, for the button's hit test.
    pub(super) layout: Option<FailureLayout>,
    pub(super) drawn: Option<FailureKey>,
    /// The cursor in physical pixels (the widget tree does not see it).
    cursor: Option<PhysicalPoint>,
    /// This showing was reported to telemetry and the log.
    reported: bool,
    /// A failed present was logged (once per showing).
    present_failed: bool,
    /// Pixels are over the window and must be taken away when the GPU
    /// comes back (`end_present_pixels`).
    on_window: bool,
}

impl FailureScreen {
    /// The text engine and the layout are kept between showings; the rest
    /// starts again.
    fn reset(&mut self) {
        self.layout = None;
        self.drawn = None;
        self.cursor = None;
        self.reported = false;
        self.present_failed = false;
    }
}

/// The line logged, sent to telemetry and to the failure observer: the
/// recovery state and, when the GPU API gave one, its message (the wgpu
/// validation error names the command and the resources).
pub(super) fn failure_detail(
    snapshot: &crate::GpuRecoverySnapshot,
    message: Option<String>,
) -> String {
    let mut detail = format!(
        "generation {}, attempts {}, last fault {:?}",
        snapshot.generation, snapshot.attempts, snapshot.last_fault
    );
    if let Some(message) = message {
        detail.push_str(": ");
        detail.push_str(&message);
    }
    detail
}

/// Told once, with the detail text, when the GPU cannot be recovered.
/// The web host shows a notice on the page with it, where the native error
/// screen cannot be drawn.
pub type GpuFailureObserver = Box<dyn FnMut(&str)>;

impl WinitApp {
    /// Installs the observer told when the GPU cannot be recovered. It runs on
    /// the host loop, once per failure, right where the native error screen
    /// would show.
    pub fn with_gpu_failure_observer(mut self, observer: GpuFailureObserver) -> Self {
        self.gpu_failure_observer = Some(observer);
        self
    }

    /// The GPU cannot be recovered and the main window is there to say so.
    pub(super) fn failure_screen_showing(&self) -> bool {
        self.main_window_id.is_some()
            && !self.lifecycle.is_suspended()
            && self.gpu_recovery.snapshot().status == crate::GpuRecoveryStatus::Exhausted
    }

    fn failure_key(&self) -> FailureKey {
        FailureKey {
            size: [self.width, self.height],
            scale_bits: self.scale_factor.to_bits(),
            theme_revision: self.theme_manager.revision(),
        }
    }

    fn report_failure_screen(&mut self) {
        if std::mem::replace(&mut self.failure_screen.reported, true) {
            return;
        }
        let snapshot = self.gpu_recovery.snapshot();
        let detail = failure_detail(&snapshot, self.gpu_recovery.last_fault_detail());
        self.telemetry_issue(
            iron_engine_core::core::telemetry::Severity::Critical,
            "gpu_failure_screen",
            &detail,
        );
        log_warn!("[iron-engine-ui] GPU unrecoverable, error screen shown: {detail}");
        if let Some(observer) = &mut self.gpu_failure_observer {
            observer(&detail);
        }
    }

    /// Once per loop iteration: asks for a redraw when the screen first shows
    /// or when what it was drawn for changed. Compares only, at rest.
    pub(super) fn watch_failure_screen(&mut self, windows: &dyn NativeWindowQueries) {
        if !self.failure_screen_showing() {
            if self.failure_screen.reported || self.failure_screen.on_window {
                self.end_failure_screen(windows);
            }
            return;
        }
        self.report_failure_screen();
        if self.failure_screen.drawn != Some(self.failure_key()) {
            if let Some(win) = &self.window {
                request_redraw(win.as_ref(), &self.diagnostics);
            }
        }
    }

    /// Draws the screen and hands it to `windows`. Counts as drawn even when
    /// the platform refuses it, so a failing present does not loop.
    pub(super) fn present_failure_screen(&mut self, windows: &dyn NativeWindowQueries) {
        self.report_failure_screen();
        let key = self.failure_key();
        let (width, height) = (self.width.max(1), self.height.max(1));
        let scale = self.scale_factor;
        let texts = FailureTexts::of(iron_engine_core::locale::UiStrings::of_theme(
            &self.theme_manager,
        ));
        let colors = FailureColors::of(&self.theme_manager);
        let text = self
            .failure_screen
            .text
            .get_or_insert_with(FailureText::new);
        let layout = layout_failure_screen(width, height, scale, texts, &mut |t, size, weight| {
            text.measure(t, size, weight)
        });
        let rgba = render_failure_screen(&layout, width, height, scale, colors, text);
        self.failure_screen.layout = Some(layout);
        self.failure_screen.drawn = Some(key);
        // The window no longer shows the last GPU frame.
        self.main_presented = None;
        if let Some(id) = self.main_window_id {
            super::scene::take_host_redraw(id);
        }
        match windows.present_pixels(self.failure_window_handle(), width, height, &rgba) {
            Ok(()) => self.failure_screen.on_window = true,
            Err(error) => {
                if !std::mem::replace(&mut self.failure_screen.present_failed, true) {
                    log_warn!("[iron-engine-ui] Cannot show the GPU error screen: {error}");
                }
            }
        }
    }

    /// Native handle of the main window (`0` where the platform has one
    /// window and no handle, as on Android).
    fn failure_window_handle(&self) -> isize {
        self.window
            .as_ref()
            .and_then(|w| crate::native_queries::window_handle(w))
            .unwrap_or(0)
    }

    /// The screen goes away: its pixels leave the window, which goes back
    /// to the GPU.
    fn end_failure_screen(&mut self, windows: &dyn NativeWindowQueries) {
        if std::mem::take(&mut self.failure_screen.on_window) {
            if let Err(error) = windows.end_present_pixels(self.failure_window_handle()) {
                log_warn!("[iron-engine-ui] Cannot remove the GPU error screen: {error}");
            }
        }
        self.failure_screen.reset();
    }

    /// The "Try again" of the screen: a new GPU generation in this process.
    fn failure_screen_retry(&mut self, windows: &dyn NativeWindowQueries) {
        if self.retry_gpu_recovery() {
            log_info!("[iron-engine-ui] GPU retry asked from the error screen");
            self.end_failure_screen(windows);
        }
    }

    fn failure_button_at(&self, point: PhysicalPoint) -> bool {
        let scale = if self.scale_factor > 0.0 {
            self.scale_factor
        } else {
            1.0
        };
        self.failure_screen
            .layout
            .as_ref()
            .is_some_and(|l| l.button.contains_point(point.x / scale, point.y / scale))
    }

    /// An event of the main window while the screen shows: the redraw draws
    /// it, the button takes a press, a touch, Enter or Space, and every other
    /// input stops here. `false` (not taken) when the screen is not showing
    /// or for window events the host still handles (size, scale, close).
    pub(super) fn failure_screen_event(
        &mut self,
        event: &WindowEvent,
        windows: &dyn NativeWindowQueries,
    ) -> bool {
        if !self.failure_screen_showing() {
            return false;
        }
        match event {
            WindowEvent::RedrawRequested => {
                self.present_failure_screen(windows);
                true
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.failure_screen.cursor =
                    Some(PhysicalPoint::new(position.x as f32, position.y as f32));
                true
            }
            WindowEvent::CursorLeft { .. } => {
                self.failure_screen.cursor = None;
                true
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if self
                    .failure_screen
                    .cursor
                    .is_some_and(|p| self.failure_button_at(p))
                {
                    self.failure_screen_retry(windows);
                }
                true
            }
            WindowEvent::Touch(touch) => {
                let point = PhysicalPoint::new(touch.location.x as f32, touch.location.y as f32);
                if touch.phase == winit::event::TouchPhase::Started && self.failure_button_at(point)
                {
                    self.failure_screen_retry(windows);
                }
                true
            }
            WindowEvent::KeyboardInput { event: key, .. } => {
                if key.state == ElementState::Pressed
                    && !key.repeat
                    && failure_retry_key(&key.logical_key)
                {
                    self.failure_screen_retry(windows);
                }
                true
            }
            WindowEvent::CursorEntered { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::ModifiersChanged(_)
            | WindowEvent::Ime(_)
            | WindowEvent::Focused(_)
            | WindowEvent::PinchGesture { .. }
            | WindowEvent::PanGesture { .. }
            | WindowEvent::RotationGesture { .. }
            | WindowEvent::DoubleTapGesture { .. }
            | WindowEvent::TouchpadPressure { .. }
            | WindowEvent::AxisMotion { .. }
            | WindowEvent::HoveredFile(_)
            | WindowEvent::HoveredFileCancelled
            | WindowEvent::HoveredFileMoved(_)
            | WindowEvent::DroppedFile(_) => true,
            _ => false,
        }
    }
}

/// Enter and Space press the screen's only button.
pub(super) fn failure_retry_key(key: &winit::keyboard::Key) -> bool {
    use winit::keyboard::{Key, NamedKey};
    matches!(key, Key::Named(NamedKey::Enter | NamedKey::Space))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// About 0.55 em per character, like a sans-serif.
    fn measure(text: &str, size: f32, _weight: u16) -> f32 {
        text.chars().count() as f32 * size * 0.55
    }

    fn inside(rect: LayoutRect, layout: &FailureLayout) -> bool {
        rect.x >= 0.0
            && rect.y >= 0.0
            && rect.x + rect.width <= layout.width + 1e-3
            && rect.y + rect.height <= layout.height + 1e-3
    }

    fn check(width: u32, height: u32, scale: f32) {
        for locale in [
            iron_engine_core::locale::Locale::PtBr,
            iron_engine_core::locale::Locale::EnUs,
            iron_engine_core::locale::Locale::DeDe,
            iron_engine_core::locale::Locale::JaJp,
        ] {
            let texts = FailureTexts::of(iron_engine_core::locale::UiStrings::of(locale));
            let layout = layout_failure_screen(width, height, scale, texts, &mut measure);
            assert!((layout.width - width as f32 / scale).abs() < 1e-3);
            assert!(!layout.title.is_empty() && !layout.body.is_empty());
            for line in layout.title.iter().chain(&layout.body) {
                assert!(inside(line.rect, &layout), "{locale:?}: {line:?}");
            }
            assert!(inside(layout.button, &layout), "{locale:?}: button");
            assert!(inside(layout.label.rect, &layout), "{locale:?}: label");
            assert!(layout.button.height >= 48.0, "a whole touch target");
            assert!(layout.button.width >= layout.label.rect.width);
            let title_bottom = layout
                .title
                .iter()
                .map(|l| l.rect.y + l.rect.height)
                .fold(0.0, f32::max);
            let body_top = layout
                .body
                .iter()
                .map(|l| l.rect.y)
                .fold(f32::MAX, f32::min);
            let body_bottom = layout
                .body
                .iter()
                .map(|l| l.rect.y + l.rect.height)
                .fold(0.0, f32::max);
            assert!(
                title_bottom <= body_top && body_bottom <= layout.button.y,
                "in order"
            );
        }
    }

    #[test]
    fn a_phone_window_wraps_the_texts_inside_it() {
        // 360 x 640 dp at 3x.
        check(1080, 1920, 3.0);
        let texts = FailureTexts::of(iron_engine_core::locale::UiStrings::of(
            iron_engine_core::locale::Locale::PtBr,
        ));
        let layout = layout_failure_screen(1080, 1920, 3.0, texts, &mut measure);
        assert!(layout.title.len() >= 2, "the title wraps at 360 dp");
        assert!(layout.body.len() >= 2, "the sentence wraps at 360 dp");
    }

    #[test]
    fn a_4k_window_keeps_a_readable_column() {
        // 2560 x 1440 dp at 1.5x.
        check(3840, 2160, 1.5);
        let texts = FailureTexts::of(iron_engine_core::locale::UiStrings::of(
            iron_engine_core::locale::Locale::EnUs,
        ));
        let layout = layout_failure_screen(3840, 2160, 1.5, texts, &mut measure);
        for line in layout.title.iter().chain(&layout.body) {
            assert!(line.rect.width <= MAX_COLUMN);
        }
        let center = layout.button.x + layout.button.width / 2.0;
        assert!((center - layout.width / 2.0).abs() < 1e-3, "centered");
    }

    #[test]
    fn words_wider_than_a_line_break_by_character() {
        let mut m = |t: &str| t.chars().count() as f32;
        assert_eq!(wrap("ab cd ef", 5.0, &mut m), ["ab cd", "ef"]);
        assert_eq!(wrap("abcdefg", 3.0, &mut m), ["abc", "def", "g"]);
        assert!(wrap("", 3.0, &mut m).is_empty());
    }

    #[test]
    fn enter_and_space_press_the_button() {
        use winit::keyboard::{Key, NamedKey};
        assert!(failure_retry_key(&Key::Named(NamedKey::Enter)));
        assert!(failure_retry_key(&Key::Named(NamedKey::Space)));
        assert!(!failure_retry_key(&Key::Named(NamedKey::Escape)));
        assert!(!failure_retry_key(&Key::Character("a".into())));
    }
}
