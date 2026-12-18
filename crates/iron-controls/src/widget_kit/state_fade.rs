//! Animated change between the styles of two interaction states.
//!
//! The theme and the instance say what each state changes
//! ([`StatePatch`](md3_design::app_style::StatePatch)). A component keeps one
//! [`StateFade`], tells it the current [`InteractionState`] in `tick`, and in
//! `render` asks for the [`StateMix`] to paint: the styles of the state it
//! left and of the state it entered, with the progress between them.
//!
//! A component with no state patch (none in the theme for its slot, none on
//! the instance) pays one flag test: [`StateFade::mix`] returns
//! [`StateMix::NONE`] and the component paints what it always painted.

use iron_engine_core::core::animation::InteractiveTransition;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::css::values::CssContext;
use md3_design::app_style::{
    InteractionState, ResolvedSlot, ResolvedState, StyleOverride, StyleSlot,
};
use md3_design::color::Argb;
use md3_design::motion::SpringPreset;
use md3_design::tokens::CornerRadius4;

use super::expressive_support::with_opacity;
use super::state_layer::state_layer;
use super::style::OwnLook;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

/// Tracks the interaction state of one component and the progress of the
/// style change towards it.
#[derive(Debug, Clone, PartialEq)]
pub struct StateFade {
    from: InteractionState,
    to: InteractionState,
    /// Progress from `from` to `to`, `0..=1`.
    motion: InteractiveTransition,
    /// The slot or the instance has state patches.
    styled: bool,
    reduced: bool,
}

impl Default for StateFade {
    fn default() -> Self {
        Self {
            from: InteractionState::REST,
            to: InteractionState::REST,
            motion: InteractiveTransition::new(1.0, SpringPreset::FastEffects),
            styled: false,
            reduced: false,
        }
    }
}

impl StateFade {
    /// Call from `layout`: records whether `slot` has state patches in the
    /// theme of `ctx` or on the instance (`local`), and takes the motion of
    /// that theme. Returns `true` when the presence of patches changed, so
    /// the caller repaints.
    ///
    /// `state` gives the state the component is in; it is asked only when the
    /// first state patch appears, so the style starts settled on that state
    /// (a control laid out disabled or selected shows its patch at once).
    pub fn sync(
        &mut self,
        slot: StyleSlot,
        local: &StyleOverride,
        ctx: &CssContext,
        state: impl FnOnce() -> InteractionState,
    ) -> bool {
        // The fast-effects spring and the reduced-motion fade of the theme,
        // so a `ThemeScope` changes them in its subtree.
        self.motion.set_motion(&ctx.motion);
        let styled = ctx.styled_states.contains(slot) || !local.states.is_empty();
        let changed = styled != self.styled;
        self.styled = styled;
        if changed {
            let now = if styled {
                state()
            } else {
                InteractionState::REST
            };
            self.from = now;
            self.to = now;
            self.motion.finish();
        }
        changed
    }

    /// Whether the slot or the instance has state patches.
    pub fn is_styled(&self) -> bool {
        self.styled
    }

    /// Takes the fast-effects spring and the reduced-motion fade of
    /// `motion`. [`Self::sync`] does it with the motion of its context; this
    /// is for a component that does not call `sync`. `true` when something
    /// changed.
    #[inline]
    pub fn set_motion(&mut self, motion: &md3_design::MotionTokens) -> bool {
        self.motion.set_motion(motion)
    }

    /// Stiffness and damping ratio of the spring between two states.
    pub fn spring(&self) -> (f32, f32) {
        self.motion.spring()
    }

    /// Whether `tick` would change nothing now: no state patch, or the style
    /// already rests on `state` (asked only when there is a patch). For a
    /// component with its own `tick_idle`.
    #[inline]
    pub fn is_idle(&self, state: impl FnOnce() -> InteractionState) -> bool {
        !self.styled || (!self.motion.is_active() && self.to == state())
    }

    /// Under reduced motion the change takes the short fade (or the jump) of
    /// the reduced-motion policy instead of the spring.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced = reduced;
        self.motion.set_reduced_motion(reduced);
    }

    /// Call from `tick`; `state` gives the state the component is in and is
    /// asked only when there is a state patch. Returns `true` while the style
    /// is still changing (more frames are needed).
    ///
    /// A state change starts the progress at 0. Going back to the state just
    /// left, mid-way, reverses from where the progress is; any other change
    /// mid-way starts from the style of the state that was being entered.
    #[inline]
    pub fn tick(&mut self, state: impl FnOnce() -> InteractionState, dt: f32) -> bool {
        if !self.styled {
            return false;
        }
        self.tick_styled(state(), dt)
    }

    fn tick_styled(&mut self, state: InteractionState, dt: f32) -> bool {
        if state != self.to {
            let start = if state == self.from {
                1.0 - self.motion.value().clamp(0.0, 1.0)
            } else {
                0.0
            };
            self.from = self.to;
            self.to = state;
            // A new run from `start`, with the spring and the fade the
            // transition already took from the theme.
            self.motion.set_enabled(false);
            self.motion.set_target(start);
            self.motion.set_enabled(true);
            self.motion.set_reduced_motion(self.reduced);
            self.motion.set_target(1.0);
        }
        let active = self.motion.tick(dt);
        if active && self.motion.value() >= 1.0 - 1.0 / 510.0 {
            // Colors are 8-bit: the rest of the spring repeats the pixels.
            // This tick moved the style to its end: it still needs a frame.
            self.motion.finish();
            return true;
        }
        active
    }

    /// Ends the change at its target now.
    pub fn finish(&mut self) {
        self.from = self.to;
        self.motion.finish();
    }

    /// The state being entered (the last one given to [`Self::tick`]).
    pub fn state(&self) -> InteractionState {
        self.to
    }

    /// What to paint for `slot` on a box `height` dp tall. `live` gives the
    /// state the component is in now: it is asked only when there is a state
    /// patch, and used when the component is not ticking (a patch set after
    /// the last `layout`).
    #[inline]
    pub fn mix(
        &self,
        theme: &ThemeManager,
        slot: StyleSlot,
        local: &StyleOverride,
        height: f32,
        live: impl FnOnce() -> InteractionState,
    ) -> StateMix {
        if !self.styled && local.states.is_empty() {
            return StateMix::NONE;
        }
        self.mix_styled(theme, slot, local, height, live())
    }

    fn mix_styled(
        &self,
        theme: &ThemeManager,
        slot: StyleSlot,
        local: &StyleOverride,
        height: f32,
        live: InteractionState,
    ) -> StateMix {
        if !self.styled {
            return StateMix::settled(theme.state_style(slot, height, local, live));
        }
        let t = self.motion.value().clamp(0.0, 1.0);
        let to = theme.state_style(slot, height, local, self.to);
        let from = if t >= 1.0 || self.from == self.to {
            to
        } else {
            theme.state_style(slot, height, local, self.from)
        };
        StateMix::between(from, to, t)
    }
}

/// [`StateFade`] for a component with many interactive items (rows, tabs,
/// cells): one fade follows the item the pointer or the keyboard is on (the
/// hot item, named by a key `K`); every other item paints the settled style
/// of its own state (selected, disabled, rest).
///
/// When the hot item changes, the new one fades in from its resting style
/// and the one left behind goes to its settled style at once.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemFade<K> {
    hot: Option<K>,
    fade: StateFade,
}

impl<K> Default for ItemFade<K> {
    fn default() -> Self {
        Self {
            hot: None,
            fade: StateFade::default(),
        }
    }
}

impl<K: Copy + PartialEq> ItemFade<K> {
    /// Call from `layout`: see [`StateFade::sync`]. Returns `true` when the
    /// presence of state patches changed, so the caller repaints.
    pub fn sync(&mut self, slot: StyleSlot, local: &StyleOverride, ctx: &CssContext) -> bool {
        let changed = self
            .fade
            .sync(slot, &local.states_only(), ctx, || InteractionState::REST);
        if changed {
            self.hot = None;
        }
        changed
    }

    /// Whether the slot or the instance has state patches.
    pub fn is_styled(&self) -> bool {
        self.fade.is_styled()
    }

    /// See [`StateFade::set_reduced_motion`].
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.fade.set_reduced_motion(reduced);
    }

    /// Call from `tick`; `hot` gives the hot item and its state, or `None`
    /// when no item is hovered, pressed or focused, and is asked only when
    /// there is a state patch. Returns `true` while the style is changing.
    #[inline]
    pub fn tick(&mut self, hot: impl FnOnce() -> Option<(K, InteractionState)>, dt: f32) -> bool {
        if !self.fade.styled {
            return false;
        }
        self.tick_styled(hot(), dt)
    }

    fn tick_styled(&mut self, hot: Option<(K, InteractionState)>, dt: f32) -> bool {
        let Some((key, state)) = hot else {
            let had = self.hot.take().is_some();
            self.fade.from = InteractionState::REST;
            self.fade.to = InteractionState::REST;
            self.fade.motion.finish();
            // One more frame paints the item that was left.
            return had;
        };
        if self.hot != Some(key) {
            // A new item: it starts from what it paints with no pointer on it.
            let rest = state.hovered(false).pressed(false).focused(false);
            self.hot = Some(key);
            self.fade.from = rest;
            self.fade.to = rest;
            self.fade.motion.finish();
        }
        self.fade.tick_styled(state, dt)
    }

    /// What to paint for the item `key`, in `state`, on a box `height` dp
    /// tall: the fade for the hot item, the settled style of `state` for any
    /// other. `state` is asked only when there is a state patch.
    #[inline]
    pub fn mix(
        &self,
        theme: &ThemeManager,
        slot: StyleSlot,
        local: &StyleOverride,
        height: f32,
        key: K,
        state: impl FnOnce() -> InteractionState,
    ) -> StateMix {
        if !self.fade.styled && local.states.is_empty() {
            return StateMix::NONE;
        }
        // The resting fields of `local` belong to whatever the owner paints
        // with them; here they must not hide the theme's state patches.
        let local = &local.states_only();
        if self.fade.styled && self.hot == Some(key) {
            return self.fade.mix_styled(theme, slot, local, height, state());
        }
        StateMix::settled(theme.state_style(slot, height, local, state()))
    }
}

/// The styles of two states and the progress between them; see
/// [`StateFade::mix`]. Every method takes what the component would paint with
/// no state patch and returns what to paint.
///
/// With no state patch it is [`Self::NONE`], one pointer wide: a component
/// that has none pays one test per method. The two styles sit behind a `Box`
/// that exists only while a state with a patch shows; kept inline they made
/// every paint of every control copy them (measured: +15 ns on a 60 ns FAB).
#[derive(Debug, Clone, PartialEq)]
pub struct StateMix(Option<Box<Blend>>);

/// Two state styles, at least one of them not empty, and the progress.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Blend {
    from: ResolvedState,
    to: ResolvedState,
    t: f32,
}

impl StateMix {
    /// No state patch: every method returns its input.
    pub const NONE: Self = Self(None);

    /// The style of one state, with no change in progress.
    pub fn settled(state: ResolvedState) -> Self {
        Self::between(state, state, 1.0)
    }

    fn between(from: ResolvedState, to: ResolvedState, t: f32) -> Self {
        if from.is_empty() && to.is_empty() {
            return Self::NONE;
        }
        Self(Some(Box::new(Blend { from, to, t })))
    }

    /// Whether neither state changes anything.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// Writes fill, border, elevation and radii into `slot`. The elevation
    /// has discrete levels: it changes at the middle of the progress.
    #[inline]
    pub fn apply(&self, slot: &mut ResolvedSlot) {
        if let Some(blend) = &self.0 {
            blend.apply(slot);
        }
    }

    /// `own` with the fill, border, elevation, corners and content color the
    /// states set; `own` itself with no state patch.
    #[inline]
    pub fn over(&self, own: OwnLook) -> OwnLook {
        match &self.0 {
            None => own,
            Some(b) => b.over(own),
        }
    }

    /// The shape of a part that paints nothing at rest (a menu row, a text
    /// action, a header): the fill, border, elevation and corners the states
    /// set over the part's own `radii`. `layer` is the color and the opacity
    /// of the part's state layer before the state style, when the layer goes
    /// in the same primitive. `fade` is the opacity of the component. `None`
    /// when the part shows nothing.
    pub fn part(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        radii: [f32; 4],
        layer: Option<(Argb, f32)>,
        fade: f32,
    ) -> Option<GpuPrimitiveInstance> {
        let (layer_color, layer_opacity) = match layer {
            Some((color, opacity)) => (self.layer_color(color), self.layer_opacity(opacity)),
            None => (Argb::TRANSPARENT, 0.0),
        };
        let mut look = self.over(OwnLook::flat(Argb::TRANSPARENT, radii, layer_color));
        if !look.is_visible() && layer_opacity <= 0.0 {
            return None;
        }
        look.fill = with_opacity(look.fill, fade);
        look.border = look
            .border
            .map(|(color, width)| (with_opacity(color, fade), width));
        let mut part = look.shape(rect, clip);
        if layer_opacity > 0.0 {
            part.state_color = state_layer(layer_color, layer_opacity);
        }
        Some(part)
    }

    /// The content color: the state's explicit one, else the color that reads
    /// over the state's fill, else `base`.
    #[inline]
    pub fn content(&self, base: Argb) -> Argb {
        match &self.0 {
            None => base,
            Some(b) => b.pick(base, |s| s.content.or(s.fill.map(|f| f.1)), lerp_color),
        }
    }

    /// The state-layer color over `base`.
    #[inline]
    pub fn layer_color(&self, base: Argb) -> Argb {
        match &self.0 {
            None => base,
            Some(b) => b.pick(base, |s| s.layer_color, lerp_color),
        }
    }

    /// The state-layer opacity over `base` (the component's animated one).
    #[inline]
    pub fn layer_opacity(&self, base: f32) -> f32 {
        match &self.0 {
            None => base,
            Some(b) => b.pick(base, |s| s.layer_opacity, |a, b, t| a + (b - a) * t),
        }
    }
}

impl Blend {
    fn pick<T: Copy>(
        &self,
        base: T,
        field: impl Fn(&ResolvedState) -> Option<T>,
        lerp: impl Fn(T, T, f32) -> T,
    ) -> T {
        let (a, b) = (field(&self.from), field(&self.to));
        if a.is_none() && b.is_none() {
            return base;
        }
        let (a, b) = (a.unwrap_or(base), b.unwrap_or(base));
        if self.t >= 1.0 {
            b
        } else {
            lerp(a, b, self.t)
        }
    }

    fn over(&self, own: OwnLook) -> OwnLook {
        let [top_left, top_right, bottom_right, bottom_left] = own.radii;
        let radii = CornerRadius4 {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        };
        OwnLook {
            fill: self.pick(own.fill, |s| s.fill.map(|f| f.0), lerp_color),
            border: self.pick(own.border, |s| s.border, lerp_border),
            elevation: self.pick(
                own.elevation,
                |s| s.elevation,
                |a, b, t| if t >= 0.5 { b } else { a },
            ),
            radii: self.pick(radii, |s| s.radii, lerp_radii).to_array(),
            content: self.pick(
                own.content,
                |s| s.content.or(s.fill.map(|f| f.1)),
                lerp_color,
            ),
        }
    }

    fn apply(&self, slot: &mut ResolvedSlot) {
        slot.fill = self.pick(slot.fill, |s| s.fill.map(|f| f.0), lerp_color);
        slot.on_fill = self.pick(slot.on_fill, |s| s.fill.map(|f| f.1), lerp_color);
        slot.border = self.pick(slot.border, |s| s.border, lerp_border);
        slot.elevation = self.pick(
            slot.elevation,
            |s| s.elevation,
            |a, b, t| if t >= 0.5 { b } else { a },
        );
        if self.from.radii.is_some() || self.to.radii.is_some() {
            slot.radii = self.pick(slot.radii, |s| s.radii, lerp_radii);
            slot.radii_pressed = None;
        }
    }
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8
}

/// Straight (not premultiplied) sRGB mix: both ends are theme colors a few
/// frames apart, and the channel values in between are never shown still.
fn lerp_color(a: Argb, b: Argb, t: f32) -> Argb {
    Argb::from_argb(
        lerp_u8(a.a(), b.a(), t),
        lerp_u8(a.r(), b.r(), t),
        lerp_u8(a.g(), b.g(), t),
        lerp_u8(a.b(), b.b(), t),
    )
}

/// A missing border fades in from (and out to) the other end's color at zero
/// alpha and zero width.
fn lerp_border(a: Option<(Argb, f32)>, b: Option<(Argb, f32)>, t: f32) -> Option<(Argb, f32)> {
    let (a, b) = match (a, b) {
        (None, None) => return None,
        (Some(a), Some(b)) => (a, b),
        (Some(a), None) => (a, (a.0.with_alpha(0), 0.0)),
        (None, Some(b)) => ((b.0.with_alpha(0), 0.0), b),
    };
    Some((lerp_color(a.0, b.0, t), a.1 + (b.1 - a.1) * t))
}

fn lerp_radii(a: CornerRadius4, b: CornerRadius4, t: f32) -> CornerRadius4 {
    let m = |a: f32, b: f32| a + (b - a) * t;
    CornerRadius4 {
        top_left: m(a.top_left, b.top_left),
        top_right: m(a.top_right, b.top_right),
        bottom_right: m(a.bottom_right, b.bottom_right),
        bottom_left: m(a.bottom_left, b.bottom_left),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use md3_design::app_style::{FillRole, StateKind, StatePatch};
    use md3_design::tokens::Elevation;
    use md3_design::DesignConfig;

    const HOVER: InteractionState = InteractionState::REST.hovered(true);
    const PRESS: InteractionState = InteractionState::REST.pressed(true);

    fn styled_ctx(theme: &ThemeManager) -> CssContext {
        CssContext::new(800.0, 600.0).with_styled_states(theme.styled_state_slots())
    }

    #[test]
    fn with_no_patch_the_fade_never_asks_for_frames_and_changes_nothing() {
        let theme = ThemeManager::default();
        let mut fade = StateFade::default();
        assert!(!fade.sync(
            StyleSlot::Button,
            &StyleOverride::NONE,
            &styled_ctx(&theme),
            || InteractionState::REST
        ));
        assert!(!fade.tick(|| HOVER, 0.016));
        let mix = fade.mix(
            &theme,
            StyleSlot::Button,
            &StyleOverride::NONE,
            40.0,
            || HOVER,
        );
        assert_eq!(mix, StateMix::NONE);
        let rest = theme.slot(StyleSlot::Button, 40.0);
        let mut slot = rest;
        mix.apply(&mut slot);
        assert_eq!(slot, rest);
        assert_eq!(
            mix.content(Argb::from_rgb(1, 2, 3)),
            Argb::from_rgb(1, 2, 3)
        );
        assert_eq!(mix.layer_opacity(0.08), 0.08);
    }

    #[test]
    fn a_themed_hover_fades_in_reaches_the_target_and_fades_back() {
        let theme = ThemeManager::from_config(
            DesignConfig::default().with_slot_state(
                StyleSlot::Button,
                StateKind::Hovered,
                StatePatch::NONE
                    .fill(FillRole::Error)
                    .elevation(Elevation::Level3)
                    .layer_opacity(0.5),
            ),
        )
        .unwrap_or_default();
        let (rest, error) = (theme.slot(StyleSlot::Button, 40.0), theme.scheme().error);
        assert_ne!(rest.fill, error);
        let mut fade = StateFade::default();
        assert!(fade.sync(
            StyleSlot::Button,
            &StyleOverride::NONE,
            &styled_ctx(&theme),
            || InteractionState::REST
        ));
        let paint = |fade: &StateFade| {
            let mix = fade.mix(
                &theme,
                StyleSlot::Button,
                &StyleOverride::NONE,
                40.0,
                || HOVER,
            );
            let mut slot = rest;
            mix.apply(&mut slot);
            (slot, mix)
        };
        // First frame of the hover: on the way, not there yet.
        assert!(fade.tick(|| HOVER, 0.016));
        let (slot, mix) = paint(&fade);
        assert!(
            slot.fill != rest.fill && slot.fill != error,
            "{:?}",
            slot.fill
        );
        let opacity = mix.layer_opacity(0.08);
        assert!(opacity > 0.08 && opacity < 0.5, "{opacity}");
        // It settles on the patch and stops asking for frames.
        let mut frames = 0;
        while fade.tick(|| HOVER, 0.016) {
            frames += 1;
            assert!(frames < 200, "the fade never settles");
        }
        let (slot, mix) = paint(&fade);
        assert_eq!((slot.fill, slot.elevation), (error, Elevation::Level3));
        assert_eq!(slot.on_fill, theme.scheme().on_error);
        assert_eq!(mix.content(rest.on_fill), theme.scheme().on_error);
        assert_eq!(mix.layer_opacity(0.08), 0.5);
        // Leaving: back to the resting slot.
        assert!(fade.tick(|| InteractionState::REST, 0.016));
        while fade.tick(|| InteractionState::REST, 0.016) {}
        assert_eq!(paint(&fade).0, rest);
    }

    #[test]
    fn going_back_mid_way_reverses_from_where_it_is() {
        let local = StyleOverride::NONE
            .hovered(StatePatch::NONE.fill_color(Argb::from_rgb(200, 0, 0)))
            .pressed(StatePatch::NONE.fill_color(Argb::from_rgb(0, 0, 200)));
        let theme = ThemeManager::default();
        let mut fade = StateFade::default();
        assert!(fade.sync(StyleSlot::Card, &local, &styled_ctx(&theme), || {
            InteractionState::REST
        }));
        let red = |fade: &StateFade| {
            let mut slot = theme.slot(StyleSlot::Card, 80.0);
            slot.fill = Argb::from_rgb(0, 0, 0);
            fade.mix(&theme, StyleSlot::Card, &local, 80.0, || HOVER)
                .apply(&mut slot);
            slot.fill.r()
        };
        fade.tick(|| HOVER, 0.016);
        fade.tick(|| HOVER, 0.016);
        let mid = red(&fade);
        assert!(mid > 0 && mid < 200, "{mid}");
        // Leaving now starts from the same color, with no jump.
        fade.tick(|| InteractionState::REST, 0.0);
        assert!(red(&fade).abs_diff(mid) <= 1, "{} vs {mid}", red(&fade));
        // Reduced motion with the jump policy would end at once; the default
        // short fade still ends.
        fade.set_reduced_motion(true);
        fade.tick(|| PRESS, 0.016);
        let mut frames = 0;
        while fade.tick(|| PRESS, 0.016) {
            frames += 1;
            assert!(frames < 60, "the reduced fade never settles");
        }
        let mut slot = theme.slot(StyleSlot::Card, 80.0);
        fade.mix(&theme, StyleSlot::Card, &local, 80.0, || PRESS)
            .apply(&mut slot);
        assert_eq!(slot.fill, Argb::from_rgb(0, 0, 200));
    }

    #[test]
    fn the_hot_item_fades_and_the_others_are_settled() {
        let probe = Argb::from_rgb(1, 200, 99);
        let mut theme = ThemeManager::default();
        theme.set_slot_state(
            StyleSlot::MenuItem,
            StateKind::Hovered,
            StatePatch::NONE.fill_color(probe),
        );
        theme.set_slot_state(
            StyleSlot::MenuItem,
            StateKind::Selected,
            StatePatch::NONE.content(probe),
        );
        let none = StyleOverride::NONE;
        let mut fade = ItemFade::<usize>::default();
        // No patch known yet: nothing to do.
        assert!(!fade.tick(|| Some((0, HOVER)), 0.016));
        assert!(fade.sync(StyleSlot::MenuItem, &none, &styled_ctx(&theme)));
        let base = Argb::from_rgb(10, 10, 10);
        let fill = |fade: &ItemFade<usize>, key, state: InteractionState| {
            let mut slot = theme.slot(StyleSlot::MenuItem, 40.0);
            slot.fill = base;
            fade.mix(&theme, StyleSlot::MenuItem, &none, 40.0, key, || state)
                .apply(&mut slot);
            slot.fill
        };
        assert!(fade.tick(|| Some((2, HOVER)), 0.016));
        let first = fill(&fade, 2, HOVER);
        assert!(first != base && first != probe, "the hot item fades in");
        // Another item is not touched by the fade.
        assert_eq!(fill(&fade, 3, InteractionState::REST), base);
        // A selected item that is not hot has its settled content color.
        let selected = InteractionState::REST.selected(true);
        assert_eq!(
            fade.mix(&theme, StyleSlot::MenuItem, &none, 40.0, 5, || selected)
                .content(base),
            probe
        );
        while fade.tick(|| Some((2, HOVER)), 0.016) {}
        assert_eq!(fill(&fade, 2, HOVER), probe);
        // The pointer moves to another item: it starts from rest again.
        assert!(fade.tick(|| Some((3, HOVER)), 0.016));
        assert_ne!(fill(&fade, 3, HOVER), probe);
        assert_eq!(fill(&fade, 2, InteractionState::REST), base);
        // No hot item: one frame to repaint, then idle.
        assert!(fade.tick(|| None, 0.016));
        assert!(!fade.tick(|| None, 0.016));
    }

    #[test]
    fn a_border_fades_from_nothing_and_radii_move() {
        let from = ResolvedState::NONE;
        let to = ResolvedState {
            border: Some(Some((Argb::from_rgb(10, 20, 30), 4.0))),
            radii: Some(CornerRadius4::all(20.0)),
            ..ResolvedState::NONE
        };
        let mix = StateMix::between(from, to, 0.5);
        let mut slot = ThemeManager::default().slot(StyleSlot::Card, 80.0);
        assert_eq!((slot.border, slot.radii.to_array()), (None, [12.0; 4]));
        mix.apply(&mut slot);
        assert_eq!(slot.border.map(|b| (b.0.a(), b.1)), Some((128, 2.0)));
        assert_eq!(slot.radii.to_array(), [16.0; 4]);
        assert_eq!(slot.radii_pressed, None);
    }
}
