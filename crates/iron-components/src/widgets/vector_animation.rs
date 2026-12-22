//! Animations drawn in a design tool and played as vectors.
//!
//! [`VectorAnimation`] reads the JSON that motion design tools export (the
//! Lottie format): layers with keyframes, shapes, fills, strokes, gradients,
//! trims, one additive mask per layer and compositions inside compositions.
//! Text, images, mattes and effects are not drawn; [`VectorAnimation::unsupported`]
//! lists what a file has of them. [`Md3VectorAnimation`] plays one.
mod draw;
mod model;
mod value;

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use crate::prelude::*;
use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::prop::Watch;
use iron_engine_core::core::widget::tick_child;
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_core::scene::paint::{append_paint, PaintCommand};
use iron_engine_core::scene::{VectorHandle, VectorScene};

/// Why a file was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum VectorAnimationError {
    /// It is not JSON; says where.
    Json(String),
    /// A field the format asks for is not there.
    Missing(&'static str),
    /// A field has a value of another kind.
    Wrong(&'static str),
    /// It has no area, no frames or no frame rate.
    Empty,
    /// It has more layers and shapes than one animation may.
    TooLarge,
}

impl VectorAnimationError {
    /// The message in the language of `locale`
    /// (`animation_unavailable_template`). What is wrong with the file is said
    /// in English, for whoever made it.
    pub fn to_string_in(&self, locale: Locale) -> String {
        let detail = match self {
            Self::Json(error) => format!("not valid JSON: {error}"),
            Self::Missing(field) => format!("the field `{field}` is missing"),
            Self::Wrong(field) => format!("the field `{field}` has an unexpected value"),
            Self::Empty => "no area, no frames or no frame rate".to_owned(),
            Self::TooLarge => format!("more than {} layers and shapes", model::MAX_PARTS),
        };
        fill(
            UiStrings::of(locale).animation_unavailable_template,
            &[&detail],
        )
    }
}

impl fmt::Display for VectorAnimationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}

impl std::error::Error for VectorAnimationError {}

/// A vector animation, read and ready to draw. Clones share it.
#[derive(Debug, Clone)]
pub struct VectorAnimation(Arc<model::Animation>);

impl VectorAnimation {
    /// Reads the text of a file.
    pub fn parse(json: &str) -> Result<Self, VectorAnimationError> {
        model::Animation::read(json).map(|animation| Self(Arc::new(animation)))
    }

    /// Width and height it was drawn with, dp.
    pub fn size(&self) -> [f32; 2] {
        self.0.size
    }

    /// Seconds from the first frame to the last.
    pub fn duration(&self) -> f32 {
        let [first, last] = self.0.frames;
        (last - first) / self.0.rate
    }

    /// What the file has that is not drawn, each once.
    pub fn unsupported(&self) -> &[String] {
        &self.0.unsupported
    }

    /// The frame at `progress`, 0 to 1, fitted in the middle of `size` dp.
    /// `previous` hands its identity over, so the renderer reuses the buffers.
    pub fn scene(
        &self,
        progress: f32,
        size: [f32; 2],
        previous: Option<&VectorScene>,
    ) -> VectorScene {
        let [first, last] = self.0.frames;
        let progress = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        // The last frame itself is past the end of every layer.
        let frame = (first + (last - first) * progress).min(last - 0.01);
        draw::scene(&self.0, frame, size, previous)
    }
}

/// What the app asks, read by the watches.
#[derive(Debug)]
struct Asked {
    playing: Cell<bool>,
    progress: Cell<Option<f32>>,
}

/// Plays a [`VectorAnimation`] (see the [module](self)).
///
/// ```
/// use iron_components::widgets::{Md3VectorAnimation, VectorAnimation};
///
/// let file = r#"{"w":24,"h":24,"fr":30,"ip":0,"op":30,"layers":[]}"#;
/// let check = VectorAnimation::parse(file)?;
/// let icon = Md3VectorAnimation::new(&check)
///     .with_repeat(false)
///     .with_label("Saved");
/// # Ok::<(), iron_components::widgets::VectorAnimationError>(())
/// ```
///
/// It takes the size of the file until it is given a layout style, and
/// repeats until told otherwise. Each step draws a frame, only while it is on
/// the screen. Reduced motion shows one frame, the last.
#[derive(Debug)]
pub struct Md3VectorAnimation {
    inner: FlexContainer,
    animation: VectorAnimation,
    asked: Rc<Asked>,
    playing: Watch,
    /// It was asked to play at the last tick.
    played: bool,
    position: Watch,
    repeat: bool,
    speed: f32,
    label: Option<String>,
    /// How far it is, 0 to 1.
    progress: f32,
    reduced_motion: bool,
    /// It was drawn, so time may pass.
    painted: Cell<bool>,
    /// The last frame drawn, at which progress and size.
    drawn: RefCell<Option<(f32, [f32; 2], VectorHandle)>>,
}

impl Md3VectorAnimation {
    /// Plays `animation` from its first frame, again and again.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(animation: &VectorAnimation) -> Self {
        let [width, height] = animation.size();
        let mut inner = FlexContainer::col();
        inner.style = FlexDivStyle::col()
            .with_width(CssValue::Dp(width))
            .with_height(CssValue::Dp(height));
        Self {
            inner,
            animation: animation.clone(),
            asked: Rc::new(Asked {
                playing: Cell::new(true),
                progress: Cell::new(None),
            }),
            playing: Watch::new(|| {}),
            played: true,
            position: Watch::new(|| {}),
            repeat: true,
            speed: 1.0,
            label: None,
            progress: 0.0,
            reduced_motion: false,
            painted: Cell::new(false),
            drawn: RefCell::default(),
        }
    }

    fn watched(&self, read: impl Fn() + 'static) -> Watch {
        let watch = Watch::new(read);
        match self.inner.dirty_flags().cloned() {
            Some(flags) => watch.marking(flags, Dirty::TICK),
            None => watch,
        }
    }

    /// Plays and pauses (builder). One that ended starts over when it is
    /// asked to play again.
    #[must_use]
    pub fn with_playing(mut self, playing: impl Into<Prop<bool>>) -> Self {
        let playing = playing.into();
        self.asked
            .playing
            .set(playing.get_untracked().unwrap_or(false));
        let asked = self.asked.clone();
        self.playing = self.watched(move || {
            asked.playing.set(playing.try_get().unwrap_or(false));
        });
        self
    }

    /// Shows the frame at `progress`, 0 to 1, instead of playing: a scroll, a
    /// drag, a download (builder).
    #[must_use]
    pub fn with_progress(mut self, progress: impl Into<Prop<f32>>) -> Self {
        let progress = progress.into();
        let first = progress.get_untracked().unwrap_or(0.0);
        self.asked.progress.set(Some(first));
        self.progress = first;
        let asked = self.asked.clone();
        self.position = self.watched(move || {
            if let Some(progress) = progress.try_get() {
                asked.progress.set(Some(progress));
            }
        });
        self
    }

    /// Whether it starts over at the end (builder, default `true`).
    #[must_use]
    pub fn with_repeat(mut self, repeat: bool) -> Self {
        self.repeat = repeat;
        self
    }

    /// How many times as fast as the file says (builder, default 1).
    #[must_use]
    pub fn with_speed(mut self, speed: f32) -> Self {
        if speed.is_finite() {
            self.speed = speed.max(0.0);
        }
        self
    }

    /// What assistive technology reads for it (builder). Without one it is
    /// decorative.
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Sets the layout style of the box, in which the animation keeps its
    /// proportion (builder).
    #[must_use]
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.inner.style = style;
        self
    }

    /// How far it is, 0 to 1.
    pub fn progress(&self) -> f32 {
        match self.reduced_motion && self.asked.progress.get().is_none() {
            true => 1.0,
            false => self.progress,
        }
    }

    fn ended(&self) -> bool {
        !self.repeat && self.progress >= 1.0
    }

    fn runs(&self) -> bool {
        self.asked.playing.get()
            && self.asked.progress.get().is_none()
            && self.speed > 0.0
            && !self.reduced_motion
            && !self.ended()
            && self.painted.get()
    }

    fn advance(&mut self, dt: f32) -> bool {
        let before = self.progress();
        self.playing.take();
        self.position.take();
        let was_playing = std::mem::replace(&mut self.played, self.asked.playing.get());
        if self.asked.playing.get() && !was_playing && self.ended() {
            self.progress = 0.0;
        }
        if let Some(progress) = self.asked.progress.get() {
            self.progress = progress;
        } else if self.runs() && dt.is_finite() {
            let next = self.progress + dt.max(0.0) * self.speed / self.animation.duration();
            self.progress = match self.repeat {
                true => next.fract(),
                false => next.min(1.0),
            };
        }
        let moved = self.progress() != before;
        if moved {
            self.inner.mark_dirty(Dirty::PAINT);
        }
        moved
    }

    fn frame(&self, rect: LayoutRect, clip: LayoutRect) -> Option<PaintCommand> {
        let (progress, size) = (self.progress(), [rect.width, rect.height]);
        let mut drawn = self.drawn.borrow_mut();
        let same = |(at, of, _): &(f32, [f32; 2], VectorHandle)| *at == progress && *of == size;
        if !drawn.as_ref().is_some_and(same) {
            let previous = drawn.as_ref().map(|(_, _, scene)| scene.scene());
            let scene = self.animation.scene(progress, size, previous);
            *drawn = Some((progress, size, scene.into_handle()));
        }
        drawn.as_ref()?.2.paint_command(rect, clip)
    }
}

impl Widget for Md3VectorAnimation {
    iron_engine_core::delegate_widget! {
        inner;
        fn requires_ordered_paint(&self) -> bool {
            true
        }
        fn paints_self(&self) -> bool {
            true
        }
        fn ordered_paint(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            primitives: &[iron_engine_core::scene::GpuPrimitiveInstance],
            text: &[iron_engine_core::core::widget::TextDrawCommand],
            overlay: bool,
            out: &mut Vec<PaintCommand>,
        ) {
            let _ = theme;
            if !overlay {
                self.painted.set(true);
                out.extend(self.frame(rect, clip));
            }
            append_paint(out, primitives, text);
        }
        fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
            let label = self.label.clone()?;
            let node = AccessibleNode::new(self.inner.id(), AccessibilityRole::Image, rect);
            Some(node.with_label(label))
        }
        fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
            self.playing.set_wake(wake.clone());
            self.position.set_wake(wake.clone());
            self.inner.set_wakeup_notifier(wake);
        }
        fn set_reduced_motion(&mut self, reduced: bool) {
            if self.reduced_motion != reduced {
                self.reduced_motion = reduced;
                self.inner.mark_dirty(Dirty::PAINT);
            }
            self.inner.set_reduced_motion(reduced);
        }
        fn tick_idle(&self) -> bool {
            !self.playing.is_pending()
                && !self.position.is_pending()
                && !self.runs()
                && self.inner.tick_idle()
        }
        fn tick(&mut self, dt: f32) -> bool {
            let moved = self.advance(dt);
            let more = self.runs();
            tick_child(&mut self.inner, dt) || moved || more
        }
    }
}
