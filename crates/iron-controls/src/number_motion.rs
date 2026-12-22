//! Numbers that roll when they change.
//!
//! [`Md3NumberMotion`] wraps any component that shows a number (a text, a
//! badge, a button with a count) and rolls only the digits that changed: up
//! when the value grows, down when it shrinks. The component itself does not
//! change, so its layout, its color and what assistive technology reads are
//! the ones of the final value from the first frame.
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ops::Range;
use std::rc::Rc;

use iron_engine_core::core::animation::SpringTrack;
use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::prop::Watch;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{tick_child, TextDrawCommand, Widget};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::layout::{LayoutEngine, LayoutRect, NodeId};
use iron_engine_core::text::layout::TextLayout;
use md3_design::motion::SpringPreset;
use md3_design::MotionTokens;

use crate::text_motion::LineGlyphs;

/// Height of one digit of the reel, in em.
const STEP_EM: f32 = 1.2;
/// Ticks a change waits for a paint before it is forgotten.
const PATIENCE: u8 = 3;

/// The digits that pass through one place of a number.
#[derive(Debug)]
struct Reel {
    /// Which text of the component, in paint order.
    line: usize,
    /// Which digit of it, counted from the right.
    place: usize,
    digits: VecDeque<char>,
    /// Position of the first of `digits`.
    base: i32,
    at: SpringTrack,
}

impl Reel {
    /// Sends the reel to `digit`, from wherever it is.
    fn turn(&mut self, digit: char, up: bool, target: i32) -> i32 {
        let keep = usize::try_from(target - self.base).unwrap_or(0);
        if up {
            self.digits.truncate(keep + 1);
            self.digits.push_back(digit);
        } else {
            self.digits.drain(..keep.min(self.digits.len()));
            self.digits.push_front(digit);
            self.base = target - 1;
        }
        let target = if up { target + 1 } else { target - 1 };
        self.at.set_target(target as f32);
        target
    }

    /// Forgets the digits that are out of sight.
    fn trim(&mut self) {
        let at = self.at.value();
        while self.digits.len() > 2 && ((self.base + 1) as f32) < at.floor() {
            self.digits.pop_front();
            self.base += 1;
        }
        while self.digits.len() > 2 && (self.base + self.digits.len() as i32 - 2) as f32 > at.ceil()
        {
            self.digits.pop_back();
        }
    }
}

/// What the last paint showed and what moves over it.
#[derive(Debug, Default)]
struct Reels {
    texts: Vec<String>,
    list: Vec<(Reel, i32)>,
}

/// Byte ranges of the digits of `text`, from the right.
fn digits_of(text: &str) -> Vec<(Range<usize>, char)> {
    text.char_indices()
        .rev()
        .filter(|(_, c)| c.is_numeric())
        .map(|(at, c)| (at..at + c.len_utf8(), c))
        .collect()
}

impl Reels {
    /// Takes the texts of this paint. `change` is the direction of a change
    /// of the value; without one, a new text just appears.
    fn sync(&mut self, now: &[TextDrawCommand], change: Option<bool>, motion: &MotionTokens) {
        if self.texts.len() != now.len() {
            self.list.clear();
            self.texts = now.iter().map(|c| c.text.to_string()).collect();
            return;
        }
        for (line, (old, command)) in self.texts.iter_mut().zip(now).enumerate() {
            let new: &str = &command.text;
            if old == new {
                continue;
            }
            let Some(up) = change else {
                self.list.retain(|(reel, _)| reel.line != line);
                *old = new.to_owned();
                continue;
            };
            let (before, after) = (digits_of(old), digits_of(new));
            self.list
                .retain(|(reel, _)| reel.line != line || reel.place < after.len());
            for (place, (_, digit)) in after.iter().enumerate() {
                let was = before.get(place).map_or(' ', |(_, c)| *c);
                if was == *digit {
                    continue;
                }
                let turning = self
                    .list
                    .iter_mut()
                    .find(|(reel, _)| reel.line == line && reel.place == place);
                if let Some((reel, target)) = turning {
                    *target = reel.turn(*digit, up, *target);
                    continue;
                }
                let mut reel = Reel {
                    line,
                    place,
                    digits: VecDeque::from([was]),
                    base: 0,
                    at: SpringTrack::new(0.0, SpringPreset::DefaultSpatial).with_motion(motion),
                };
                let target = reel.turn(*digit, up, 0);
                self.list.push((reel, target));
            }
            *old = new.to_owned();
        }
    }

    /// Paints `command` with the reels of its digits.
    fn paint(&self, line: usize, command: TextDrawCommand, out: &mut Vec<TextDrawCommand>) {
        let reel = |place: usize| {
            self.list
                .iter()
                .map(|(reel, _)| reel)
                .find(|reel| reel.line == line && reel.place == place)
        };
        let text: &str = &command.text;
        let digits = digits_of(text);
        if !(0..digits.len()).any(|place| reel(place).is_some()) {
            return out.push(command);
        }
        let font = command.effects.font();
        let layout = TextLayout::shape_with(text, command.size_pt, command.weight, &font);
        // Right-to-left runs and justified lines are not cut in pieces.
        if command.effects.word_spacing != 0.0 || layout.glyphs.iter().any(|g| g.rtl) {
            return out.push(command);
        }
        let glyphs = LineGlyphs::new(&layout);
        let mut piece = |range: Range<usize>| {
            let (Some(words), (Some(x), _)) = (text.get(range.clone()), glyphs.extent(&range))
            else {
                return;
            };
            out.push(TextDrawCommand {
                text: words.to_owned().into(),
                x: command.x + x,
                ..command.clone()
            });
        };
        let mut from = 0;
        for (place, (range, _)) in digits.iter().enumerate().rev() {
            if reel(place).is_some() {
                if from < range.start {
                    piece(from..range.start);
                }
                from = range.end;
            }
        }
        if from < text.len() {
            piece(from..text.len());
        }
        let size = command.size_pt as f32;
        let [cx, cy, cw, ch] = command.clip_bounds;
        let band = LayoutRect::new(cx, cy, cw, ch).intersect(LayoutRect::new(
            cx,
            command.baseline_y - size,
            cw,
            size * 1.3,
        ));
        for (place, (range, _)) in digits.iter().enumerate() {
            let (Some(reel), (Some(x), width)) = (reel(place), glyphs.extent(range)) else {
                continue;
            };
            for (i, digit) in reel.digits.iter().enumerate() {
                let away = (reel.base + i as i32) as f32 - reel.at.value();
                if away.abs() >= 1.0 || *digit == ' ' {
                    continue;
                }
                let shown = digit.to_string();
                let own =
                    TextLayout::shape_with(&shown, command.size_pt, command.weight, &font).width;
                let mut color = command.color;
                color[3] *= 1.0 - away.abs();
                out.push(TextDrawCommand {
                    text: shown.into(),
                    x: command.x + x + (width - own) * 0.5,
                    baseline_y: command.baseline_y + away * size * STEP_EM,
                    color,
                    clip_bounds: band.to_array(),
                    ..command.clone()
                });
            }
        }
    }
}

/// A component whose digits roll when a value changes (see the
/// [module](self)). Reduced motion shows the new number at once.
#[derive(Debug)]
pub struct Md3NumberMotion<W> {
    inner: W,
    watch: Watch,
    /// Direction of a change the watch saw and the tick has not.
    seen: Rc<Cell<Option<bool>>>,
    /// The same, waiting for a paint, and the ticks it waited.
    change: Cell<Option<(bool, u8)>>,
    reels: RefCell<Reels>,
    motion: MotionTokens,
}

impl<W: Widget> Md3NumberMotion<W> {
    /// Rolls the digits of `inner` each time the value `read` returns
    /// changes. Signals, props and computeds read inside are tracked.
    pub fn new<T: PartialOrd + 'static>(inner: W, read: impl Fn() -> T + 'static) -> Self {
        let seen = Rc::new(Cell::new(None));
        let (found, last) = (seen.clone(), RefCell::new(None::<T>));
        let watch = Watch::new(move || {
            let next = read();
            let mut last = last.borrow_mut();
            if let Some(last) = last.as_ref().filter(|last| **last != next) {
                found.set(Some(next > *last));
            }
            *last = Some(next);
        });
        let watch = match inner.dirty_flags().cloned() {
            Some(flags) => watch.marking(flags, Dirty::TICK),
            None => watch,
        };
        Self {
            inner,
            watch,
            seen,
            change: Cell::new(None),
            reels: RefCell::default(),
            motion: MotionTokens::default(),
        }
    }

    /// The wrapped component.
    pub fn inner(&self) -> &W {
        &self.inner
    }

    /// The wrapped component, to change it.
    pub fn inner_mut(&mut self) -> &mut W {
        &mut self.inner
    }

    /// Digits that are rolling.
    pub fn rolling(&self) -> usize {
        self.reels.borrow().list.len()
    }

    fn advance(&mut self, dt: f32) -> bool {
        if self.watch.take() {
            if let Some(up) = self.seen.take().filter(|_| !self.motion.reduced) {
                self.change.set(Some((up, 0)));
            }
        }
        let waiting = self.change.get();
        self.change
            .set(waiting.and_then(|(up, age)| (age < PATIENCE).then_some((up, age + 1))));
        let reels = self.reels.get_mut();
        let moved = !reels.list.is_empty();
        if self.motion.reduced {
            reels.list.clear();
        }
        reels.list.retain_mut(|(reel, _)| {
            reel.at.tick(dt);
            reel.trim();
            reel.at.is_active()
        });
        moved || waiting.is_some()
    }
}

impl<W: Widget + 'static> Widget for Md3NumberMotion<W> {
    iron_engine_core::delegate_widget! {
        inner;
        fn retained_layout(&self) -> bool {
            self.inner.retained_layout()
        }
        fn layout_clean(&self) -> bool {
            self.inner.layout_clean()
        }
        fn retains_paint(&self) -> bool {
            self.inner.retains_paint()
        }
        fn paint_subtree_cacheable(&self) -> bool {
            self.inner.paint_subtree_cacheable()
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            if self.motion != ctx.motion {
                self.motion = ctx.motion;
                for (reel, _) in &mut self.reels.get_mut().list {
                    reel.at.set_motion(&ctx.motion);
                }
            }
            self.inner.laid_out(engine, ctx)
        }
        fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
            self.watch.set_wake(wake.clone());
            self.inner.set_wakeup_notifier(wake);
        }
        fn tick_idle(&self) -> bool {
            !self.watch.is_pending()
                && self.change.get().is_none()
                && self.reels.borrow().list.is_empty()
                && self.inner.tick_idle()
        }
        fn tick(&mut self, dt: f32) -> bool {
            let inner = tick_child(&mut self.inner, dt);
            let moved = self.advance(dt);
            if moved {
                self.inner.mark_dirty(Dirty::PAINT);
            }
            inner || moved
        }
        fn render_text(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<TextDrawCommand>,
        ) {
            let first = out.len();
            self.inner.render_text(rect, clip, theme, out);
            let mut reels = self.reels.borrow_mut();
            let change = self.change.take().map(|(up, _)| up);
            reels.sync(out.get(first..).unwrap_or_default(), change, &self.motion);
            if reels.list.is_empty() {
                return;
            }
            for (line, command) in out.split_off(first).into_iter().enumerate() {
                reels.paint(line, command, out);
            }
        }
    }
}
