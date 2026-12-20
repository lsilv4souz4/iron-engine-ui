//! Style by interaction state: what a slot changes while hovered, focused,
//! pressed, dragged, disabled, selected or in error.
//!
//! A [`StatePatch`] holds the fields one state changes. The theme keeps them
//! per group and per slot ([`StyleSheet::with_group_state`],
//! [`StyleSheet::with_slot_state`]); one component instance keeps its own in
//! [`StyleOverride::states`]. With no patch anywhere a component paints what
//! it painted before this module existed.
//!
//! Order, lowest to highest:
//!
//! 1. Layers, as for the resting style: group, slot, enclosing `ThemeScope`s,
//!    instance. A resting field set by a higher layer hides the same field of
//!    a state patch of a lower layer (an instance's own fill is not replaced
//!    by the theme's hover fill).
//! 2. Inside one layer the state patch wins over the resting value.
//! 3. When several states hold at once the patches apply in the order of
//!    [`StateKind::ALL`]: selected, error, hovered, focused, dragged, pressed,
//!    disabled. A later one wins field by field.
//! 4. The accessibility filter runs last: under high contrast and forced
//!    colors the fill, content, border and layer colors of every state patch
//!    are ignored; corners, elevation and layer opacity stay.
//!
//! ```
//! use md3_design::app_style::{
//!     FillRole, InteractionState, StateKind, StatePatch, StyleOverride, StyleSlot,
//! };
//! use md3_design::{DesignConfig, ThemeManager};
//!
//! let config = DesignConfig::default().with_slot_state(
//!     StyleSlot::Card,
//!     StateKind::Hovered,
//!     StatePatch::NONE.fill(FillRole::PrimaryContainer),
//! );
//! let theme = ThemeManager::from_config(config).unwrap();
//! let rest = theme.slot(StyleSlot::Card, 80.0);
//! let hovered = InteractionState::REST.hovered(true);
//! let (card, _) = theme.slot_state(StyleSlot::Card, 80.0, &StyleOverride::NONE, hovered);
//! assert_eq!(card.fill, theme.scheme().primary_container);
//! assert_ne!(card.fill, rest.fill);
//! ```

use super::{
    explicit_radii, BorderRole, FillRole, ResolvedSlot, SlotEnv, SlotSet, StyleOverride, StyleSlot,
    SurfaceGroup, SurfacePatch, GROUP_COUNT, SLOT_COUNT,
};
use crate::color::{Argb, DynamicScheme};
use crate::color_role::ColorRole;
use crate::shape::CornerSides;
use crate::tokens::{sane_dp, CornerRadius4, CornerRole, ElevationLevel};

/// One interaction state a style can answer to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StateKind {
    /// Selected, checked or on.
    Selected,
    /// Invalid value.
    Error,
    /// The pointer is over the component.
    Hovered,
    /// Keyboard focus that shows (focus-visible).
    Focused,
    /// Being dragged.
    Dragged,
    /// Being pressed.
    Pressed,
    /// Disabled.
    Disabled,
}

/// Number of [`StateKind`]s.
const KIND_COUNT: usize = StateKind::ALL.len();

impl StateKind {
    /// Every kind, in the order the patches apply (a later one wins).
    pub const ALL: [StateKind; 7] = [
        Self::Selected,
        Self::Error,
        Self::Hovered,
        Self::Focused,
        Self::Dragged,
        Self::Pressed,
        Self::Disabled,
    ];
    const fn index(self) -> usize {
        self as usize
    }
    const fn bit(self) -> u8 {
        1 << self.index()
    }
}

/// The set of states a component is in. [`Self::REST`] is none of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct InteractionState(u8);

impl InteractionState {
    /// No state: the resting look.
    pub const REST: Self = Self(0);
    /// This set with `kind` in or out.
    #[must_use]
    pub const fn with(self, kind: StateKind, on: bool) -> Self {
        if on {
            Self(self.0 | kind.bit())
        } else {
            Self(self.0 & !kind.bit())
        }
    }
    /// Sets [`StateKind::Hovered`].
    #[must_use]
    pub const fn hovered(self, on: bool) -> Self {
        self.with(StateKind::Hovered, on)
    }
    /// Sets [`StateKind::Focused`]. Pass focus that shows (focus-visible).
    #[must_use]
    pub const fn focused(self, on: bool) -> Self {
        self.with(StateKind::Focused, on)
    }
    /// Sets [`StateKind::Pressed`].
    #[must_use]
    pub const fn pressed(self, on: bool) -> Self {
        self.with(StateKind::Pressed, on)
    }
    /// Sets [`StateKind::Dragged`].
    #[must_use]
    pub const fn dragged(self, on: bool) -> Self {
        self.with(StateKind::Dragged, on)
    }
    /// Sets [`StateKind::Disabled`].
    #[must_use]
    pub const fn disabled(self, on: bool) -> Self {
        self.with(StateKind::Disabled, on)
    }
    /// Sets [`StateKind::Selected`].
    #[must_use]
    pub const fn selected(self, on: bool) -> Self {
        self.with(StateKind::Selected, on)
    }
    /// Sets [`StateKind::Error`].
    #[must_use]
    pub const fn error(self, on: bool) -> Self {
        self.with(StateKind::Error, on)
    }
    /// Whether `kind` is in the set.
    pub const fn has(self, kind: StateKind) -> bool {
        self.0 & kind.bit() != 0
    }
    /// Whether no state is set.
    pub const fn is_rest(self) -> bool {
        self.0 == 0
    }
}

/// A content or state-layer color: a role of the scheme, or an explicit color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateColor {
    /// A role of the scheme; follows theme changes.
    Role(ColorRole),
    /// An explicit color outside the scheme.
    Custom(Argb),
}

impl StateColor {
    /// The color in `scheme`.
    pub fn color(self, scheme: &DynamicScheme) -> Argb {
        match self {
            Self::Role(role) => role.color(scheme),
            Self::Custom(color) => color,
        }
    }
}

impl From<ColorRole> for StateColor {
    fn from(role: ColorRole) -> Self {
        Self::Role(role)
    }
}

impl From<Argb> for StateColor {
    fn from(color: Argb) -> Self {
        Self::Custom(color)
    }
}

/// What one state changes; every field `None` keeps what the component
/// paints in that state today.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StatePatch {
    /// Fill role. The content color follows it unless [`Self::content`] is set.
    pub fill: Option<FillRole>,
    /// Text and icon color.
    pub content: Option<StateColor>,
    /// Border role and width in dp (`0` = no border).
    pub border: Option<(BorderRole, f32)>,
    /// Elevation level.
    pub elevation: Option<ElevationLevel>,
    /// Corner role.
    pub corner: Option<CornerRole>,
    /// Explicit radii in dp; wins over [`Self::corner`]. Given left to right
    /// (mirrored in RTL); the slot's sides still decide which corners round.
    pub radii: Option<CornerRadius4>,
    /// Color of the state layer (the hover, focus and press tint).
    pub layer_color: Option<StateColor>,
    /// Opacity of the state layer, `0..=1`.
    pub layer_opacity: Option<f32>,
}

impl StatePatch {
    /// Nothing changed.
    pub const NONE: Self = Self {
        fill: None,
        content: None,
        border: None,
        elevation: None,
        corner: None,
        radii: None,
        layer_color: None,
        layer_opacity: None,
    };
    /// Fill role.
    #[must_use]
    pub fn fill(mut self, role: FillRole) -> Self {
        self.fill = Some(role);
        self
    }
    /// An explicit fill color outside the scheme.
    #[must_use]
    pub fn fill_color(self, color: Argb) -> Self {
        self.fill(FillRole::Custom(color))
    }
    /// Text and icon color: a [`ColorRole`] or an [`Argb`].
    #[must_use]
    pub fn content(mut self, color: impl Into<StateColor>) -> Self {
        self.content = Some(color.into());
        self
    }
    /// Border role and width in dp (`0` = no border).
    #[must_use]
    pub fn border(mut self, role: BorderRole, width: f32) -> Self {
        self.border = Some((role, width));
        self
    }
    /// An explicit border color, `width` dp wide.
    #[must_use]
    pub fn border_color(self, color: Argb, width: f32) -> Self {
        self.border(BorderRole::Custom(color), width)
    }
    /// Elevation level.
    #[must_use]
    pub fn elevation(mut self, level: ElevationLevel) -> Self {
        self.elevation = Some(level);
        self
    }
    /// Corner role.
    #[must_use]
    pub fn corner(mut self, role: CornerRole) -> Self {
        self.corner = Some(role);
        self
    }
    /// Explicit radii in dp; wins over [`Self::corner`].
    #[must_use]
    pub fn radii(mut self, radii: CornerRadius4) -> Self {
        self.radii = Some(radii);
        self
    }
    /// State-layer color: a [`ColorRole`] or an [`Argb`].
    #[must_use]
    pub fn layer_color(mut self, color: impl Into<StateColor>) -> Self {
        self.layer_color = Some(color.into());
        self
    }
    /// State-layer opacity; clamped to `0..=1`, a value that is not finite is
    /// ignored.
    #[must_use]
    pub fn layer_opacity(mut self, opacity: f32) -> Self {
        self.layer_opacity = opacity.is_finite().then(|| opacity.clamp(0.0, 1.0));
        self
    }
    /// Whether nothing is set.
    pub fn is_empty(&self) -> bool {
        *self == Self::NONE
    }
    /// This patch over `base`: fields set here win.
    #[must_use]
    pub fn over(self, base: Self) -> Self {
        // A corner role set here replaces explicit radii of `base`, as the
        // corner of a `StyleOverride` replaces the slot's.
        let radii = match (self.radii, self.corner) {
            (Some(r), _) => Some(r),
            (None, Some(_)) => None,
            (None, None) => base.radii,
        };
        Self {
            fill: self.fill.or(base.fill),
            content: self.content.or(base.content),
            border: self.border.or(base.border),
            elevation: self.elevation.or(base.elevation),
            corner: self.corner.or(base.corner),
            radii,
            layer_color: self.layer_color.or(base.layer_color),
            layer_opacity: self.layer_opacity.or(base.layer_opacity),
        }
    }
    /// This patch without the fields `mask` sets. Corner and radii count as
    /// one field, and so do fill and content: a layer that sets its own fill
    /// keeps the content color that reads over it.
    fn without(self, mask: Self) -> Self {
        let shape = mask.corner.is_some() || mask.radii.is_some();
        let fill = mask.fill.is_some();
        Self {
            fill: self.fill.filter(|_| !fill),
            content: self.content.filter(|_| !fill && mask.content.is_none()),
            border: self.border.filter(|_| mask.border.is_none()),
            elevation: self.elevation.filter(|_| mask.elevation.is_none()),
            corner: self.corner.filter(|_| !shape),
            radii: self.radii.filter(|_| !shape),
            layer_color: self.layer_color.filter(|_| mask.layer_color.is_none()),
            layer_opacity: self.layer_opacity.filter(|_| mask.layer_opacity.is_none()),
        }
    }
    /// The colors dropped (high contrast and forced colors).
    fn plain(self) -> Self {
        Self {
            fill: None,
            content: None,
            border: None,
            layer_color: None,
            ..self
        }
    }
    /// The fields a resting surface patch and corner set, as a mask for
    /// [`Self::without`].
    fn mask_of(surface: SurfacePatch, corner: bool) -> Self {
        Self {
            fill: surface.fill,
            border: (surface.border.is_some() || surface.border_width.is_some())
                .then_some((BorderRole::Transparent, 0.0)),
            elevation: surface.elevation,
            corner: corner.then_some(CornerRole::None),
            ..Self::NONE
        }
    }
    /// The fields the resting part of an instance override sets.
    fn mask_of_override(local: &StyleOverride) -> Self {
        Self {
            fill: local.fill,
            border: local.border,
            elevation: local.elevation,
            corner: local.corner,
            radii: local.radii,
            ..Self::NONE
        }
    }
}

/// One [`StatePatch`] per [`StateKind`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StateStyles {
    /// Bit per kind whose patch is not empty.
    set: u8,
    patches: [StatePatch; KIND_COUNT],
}

impl Default for StateStyles {
    fn default() -> Self {
        Self::NONE
    }
}

// Indices are `StateKind` discriminants over a table of `KIND_COUNT` entries.
#[allow(clippy::indexing_slicing)]
impl StateStyles {
    /// No state changes anything.
    pub const NONE: Self = Self {
        set: 0,
        patches: [StatePatch::NONE; KIND_COUNT],
    };
    /// The patch of `kind`.
    pub fn get(&self, kind: StateKind) -> StatePatch {
        self.patches[kind.index()]
    }
    /// `patch` merged over the one `kind` already has.
    #[must_use]
    pub fn with(mut self, kind: StateKind, patch: StatePatch) -> Self {
        let i = kind.index();
        self.put(i, patch.over(self.patches[i]));
        self
    }
    fn put(&mut self, i: usize, patch: StatePatch) {
        self.patches[i] = patch;
        if patch.is_empty() {
            self.set &= !(1 << i);
        } else {
            self.set |= 1 << i;
        }
    }
    /// Whether no kind has a patch.
    pub const fn is_empty(&self) -> bool {
        self.set == 0
    }
    /// These styles over `base`, kind by kind.
    #[must_use]
    pub fn over(self, base: Self) -> Self {
        if self.set == 0 {
            return base;
        }
        let mut out = base;
        for i in 0..KIND_COUNT {
            if self.set & (1 << i) != 0 {
                out.put(i, self.patches[i].over(base.patches[i]));
            }
        }
        out
    }
    fn map(self, f: impl Fn(StatePatch) -> StatePatch) -> Self {
        let mut out = self;
        for i in 0..KIND_COUNT {
            if self.set & (1 << i) != 0 {
                out.put(i, f(self.patches[i]));
            }
        }
        out
    }
    /// The one patch `state` adds up to: the patches of the kinds in `state`,
    /// in the order of [`StateKind::ALL`], a later one over an earlier one.
    pub fn merged_for(&self, state: InteractionState) -> StatePatch {
        let hit = self.set & state.0;
        if hit == 0 {
            return StatePatch::NONE;
        }
        let mut out = StatePatch::NONE;
        for (i, patch) in self.patches.iter().enumerate() {
            if hit & (1 << i) != 0 {
                out = patch.over(out);
            }
        }
        out
    }
}

impl StyleOverride {
    /// A patch for one state of this instance, merged over an earlier one.
    #[must_use]
    pub fn state(mut self, kind: StateKind, patch: StatePatch) -> Self {
        self.states = self.states.with(kind, patch);
        self
    }
    /// What changes while the pointer is over the component.
    #[must_use]
    pub fn hovered(self, patch: StatePatch) -> Self {
        self.state(StateKind::Hovered, patch)
    }
    /// What changes while keyboard focus shows.
    #[must_use]
    pub fn focused(self, patch: StatePatch) -> Self {
        self.state(StateKind::Focused, patch)
    }
    /// What changes while pressed.
    #[must_use]
    pub fn pressed(self, patch: StatePatch) -> Self {
        self.state(StateKind::Pressed, patch)
    }
    /// What changes while dragged.
    #[must_use]
    pub fn dragged(self, patch: StatePatch) -> Self {
        self.state(StateKind::Dragged, patch)
    }
    /// What changes while disabled.
    #[must_use]
    pub fn disabled(self, patch: StatePatch) -> Self {
        self.state(StateKind::Disabled, patch)
    }
    /// What changes while selected, checked or on.
    #[must_use]
    pub fn selected(self, patch: StatePatch) -> Self {
        self.state(StateKind::Selected, patch)
    }
    /// What changes while the value is invalid.
    #[must_use]
    pub fn error(self, patch: StatePatch) -> Self {
        self.state(StateKind::Error, patch)
    }
}

/// The state patches of a [`StyleSheet`](super::StyleSheet): per group and per
/// slot. Kept behind an `Arc`, and absent while no state patch exists.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct StateSheet {
    groups: [StateStyles; GROUP_COUNT],
    slots: [StateStyles; SLOT_COUNT],
}

// Indices are enum discriminants over tables of the same length.
#[allow(clippy::indexing_slicing)]
impl StateSheet {
    pub(super) fn empty() -> Self {
        Self {
            groups: [StateStyles::NONE; GROUP_COUNT],
            slots: [StateStyles::NONE; SLOT_COUNT],
        }
    }
    pub(super) fn is_empty(&self) -> bool {
        self.groups.iter().all(StateStyles::is_empty)
            && self.slots.iter().all(StateStyles::is_empty)
    }
    pub(super) fn patch_group(&mut self, group: SurfaceGroup, kind: StateKind, patch: StatePatch) {
        let g = &mut self.groups[group.index()];
        *g = g.with(kind, patch);
    }
    pub(super) fn patch_slot(&mut self, slot: StyleSlot, kind: StateKind, patch: StatePatch) {
        let s = &mut self.slots[slot.index()];
        *s = s.with(kind, patch);
    }
    /// Group then slot.
    pub(super) fn of(&self, slot: StyleSlot) -> StateStyles {
        self.slots[slot.index()].over(self.groups[slot.group().index()])
    }
    /// `other` over this sheet, with the same order as the resting patches:
    /// `other`'s resting group and slot patches (`rest_groups`, `rest_slot`)
    /// hide the fields they set in this sheet's state patches, and `other`'s
    /// group state patches hide them in this sheet's slot state patches.
    pub(super) fn merge(
        &mut self,
        other: Option<&StateSheet>,
        rest_groups: &[SurfacePatch; GROUP_COUNT],
        rest_slot: impl Fn(usize) -> (SurfacePatch, bool),
    ) {
        for (g, mine) in self.groups.iter_mut().enumerate() {
            let mask = StatePatch::mask_of(rest_groups[g], false);
            *mine = mine.map(|p| p.without(mask));
            if let Some(o) = other {
                *mine = o.groups[g].over(*mine);
            }
        }
        for (i, mine) in self.slots.iter_mut().enumerate() {
            let g = StyleSlot::ALL[i].group().index();
            let (surface, corner) = rest_slot(i);
            let mask = StatePatch::mask_of(surface.over(rest_groups[g]), corner);
            let theirs_group = other.map_or(StateStyles::NONE, |o| o.groups[g]);
            for kind in StateKind::ALL {
                let k = kind.index();
                if mine.set & (1 << k) != 0 {
                    let p = mine.patches[k]
                        .without(mask)
                        .without(theirs_group.patches[k]);
                    mine.put(k, p);
                }
            }
            if let Some(o) = other {
                *mine = o.slots[i].over(*mine);
            }
        }
    }
}

/// The state styles of every slot, merged (group then slot) for the two
/// accessibility cases that matter: colors kept, colors dropped.
#[derive(Debug, PartialEq)]
pub(super) struct StateTables {
    /// `[colors kept, colors dropped]`.
    tables: [[StateStyles; SLOT_COUNT]; 2],
    /// Slots with at least one state patch.
    styled: SlotSet,
}

// Indices are enum discriminants over tables of the same length.
#[allow(clippy::indexing_slicing)]
impl StateTables {
    pub(super) fn new(sheet: &StateSheet) -> Self {
        let full: [StateStyles; SLOT_COUNT] = std::array::from_fn(|i| sheet.of(StyleSlot::ALL[i]));
        let plain = full.map(|s| s.map(StatePatch::plain));
        let mut styled = SlotSet::EMPTY;
        for (i, s) in full.iter().enumerate() {
            if !s.is_empty() {
                styled.insert(StyleSlot::ALL[i]);
            }
        }
        Self {
            tables: [full, plain],
            styled,
        }
    }
    pub(super) fn styled(&self) -> SlotSet {
        self.styled
    }
    pub(super) fn of(&self, slot: StyleSlot, plain: bool) -> &StateStyles {
        &self.tables[usize::from(plain)][slot.index()]
    }
}

/// The patch `state` adds up to for one instance: the theme's (`theme`), minus
/// what the instance's resting override sets, under the instance's own.
pub(super) fn patch_for(
    theme: Option<&StateStyles>,
    local: &StyleOverride,
    state: InteractionState,
    plain: bool,
) -> StatePatch {
    if state.is_rest() {
        return StatePatch::NONE;
    }
    let themed = theme.map_or(StatePatch::NONE, |t| t.merged_for(state));
    let mut own = local.states.merged_for(state);
    if themed.is_empty() && own.is_empty() {
        return StatePatch::NONE;
    }
    if plain {
        own = own.plain();
    }
    own.over(themed.without(StatePatch::mask_of_override(local)))
}

/// A state patch with the colors and radii looked up: what the state changes
/// in the paint. `None` in a field keeps what the component paints.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ResolvedState {
    /// Fill color and the color that reads over it.
    pub fill: Option<(Argb, Argb)>,
    /// Text and icon color.
    pub content: Option<Argb>,
    /// Border: `Some(None)` removes it.
    pub border: Option<Option<(Argb, f32)>>,
    /// Elevation level.
    pub elevation: Option<ElevationLevel>,
    /// Corner radii in dp.
    pub radii: Option<CornerRadius4>,
    /// State-layer color.
    pub layer_color: Option<Argb>,
    /// State-layer opacity, `0..=1`.
    pub layer_opacity: Option<f32>,
}

impl ResolvedState {
    /// The state changes nothing.
    pub const NONE: Self = Self {
        fill: None,
        content: None,
        border: None,
        elevation: None,
        radii: None,
        layer_color: None,
        layer_opacity: None,
    };
    /// Whether the state changes nothing.
    pub fn is_empty(&self) -> bool {
        *self == Self::NONE
    }
    /// Writes the fill, border, elevation and radii this state sets into
    /// `slot`. The content and layer fields are read by the caller
    /// ([`Self::content_over`], [`Self::layer_color`], [`Self::layer_opacity`]).
    pub fn apply(&self, slot: &mut ResolvedSlot) {
        if let Some((fill, on_fill)) = self.fill {
            slot.fill = fill;
            slot.on_fill = on_fill;
        }
        if let Some(border) = self.border {
            slot.border = border;
        }
        if let Some(level) = self.elevation {
            slot.elevation = level;
        }
        if let Some(radii) = self.radii {
            slot.radii = radii;
            slot.radii_pressed = None;
        }
    }
    /// The content color in this state: the explicit one, else the color that
    /// reads over this state's fill, else `fallback` (what the component
    /// would use).
    pub fn content_over(&self, fallback: Argb) -> Argb {
        self.content.or(self.fill.map(|f| f.1)).unwrap_or(fallback)
    }
    pub(super) fn of(
        patch: StatePatch,
        sides: CornerSides,
        height: f32,
        env: &SlotEnv<'_>,
    ) -> Self {
        if patch.is_empty() {
            return Self::NONE;
        }
        let scheme = env.scheme;
        let radii = match (patch.radii, patch.corner) {
            (Some(explicit), _) => Some(explicit_radii(explicit, sides, env.rtl)),
            (None, Some(role)) => Some(env.shape.radii_dir(role, sides, height, env.rtl)),
            (None, None) => None,
        };
        Self {
            fill: patch
                .fill
                .map(|role| (role.color(scheme), role.on_color(scheme))),
            content: patch.content.map(|c| c.color(scheme)),
            border: patch.border.map(|(role, width)| {
                let width = sane_dp(width, 0.0);
                (width > 0.0 && role != BorderRole::Transparent)
                    .then(|| (role.color(scheme), width))
            }),
            elevation: patch.elevation,
            radii,
            layer_color: patch.layer_color.map(|c| c.color(scheme)),
            layer_opacity: patch.layer_opacity,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{SlotPatch, StyleSheet};
    use super::*;
    use crate::color::scheme::ContrastLevel;
    use crate::tokens::Elevation;
    use crate::{DesignConfig, ThemeManager, ThemeOverride};

    const HOVER: InteractionState = InteractionState::REST.hovered(true);
    const PRESS: InteractionState = InteractionState::REST.pressed(true);

    fn themed(config: DesignConfig) -> ThemeManager {
        ThemeManager::from_config(config).unwrap_or_default()
    }

    #[test]
    fn with_no_patch_every_slot_resolves_as_at_rest() {
        let theme = ThemeManager::default();
        let every = StateKind::ALL
            .iter()
            .fold(InteractionState::REST, |s, &k| s.with(k, true));
        for &slot in StyleSlot::ALL {
            for state in [HOVER, PRESS, every] {
                let (resolved, changes) = theme.slot_state(slot, 40.0, &StyleOverride::NONE, state);
                assert_eq!(resolved, theme.slot(slot, 40.0), "{slot:?}");
                assert!(changes.is_empty(), "{slot:?}");
            }
        }
    }

    #[test]
    fn a_slot_patch_wins_over_the_group_patch_field_by_field() {
        let theme = themed(
            DesignConfig::default()
                .with_group_state(
                    SurfaceGroup::Control,
                    StateKind::Hovered,
                    StatePatch::NONE
                        .fill(FillRole::Tertiary)
                        .elevation(Elevation::Level3),
                )
                .with_slot_state(
                    StyleSlot::Button,
                    StateKind::Hovered,
                    StatePatch::NONE.fill(FillRole::Error),
                ),
        );
        let scheme = *theme.scheme();
        let s = theme.state_style(StyleSlot::Button, 40.0, &StyleOverride::NONE, HOVER);
        assert_eq!(s.fill, Some((scheme.error, scheme.on_error)));
        assert_eq!(s.elevation, Some(Elevation::Level3));
        assert_eq!(s.content_over(scheme.primary), scheme.on_error);
        // Another slot of the group gets the group's fill; another state, nothing.
        let chip = theme.state_style(StyleSlot::Chip, 32.0, &StyleOverride::NONE, HOVER);
        assert_eq!(chip.fill.map(|f| f.0), Some(scheme.tertiary));
        assert!(theme
            .state_style(StyleSlot::Button, 40.0, &StyleOverride::NONE, PRESS)
            .is_empty());
        // A slot of another group is untouched.
        assert!(theme
            .state_style(StyleSlot::Card, 80.0, &StyleOverride::NONE, HOVER)
            .is_empty());
    }

    #[test]
    fn the_instance_wins_and_its_resting_fields_hide_the_themes_state() {
        let theme = themed(
            DesignConfig::default().with_slot_state(
                StyleSlot::Button,
                StateKind::Hovered,
                StatePatch::NONE
                    .fill(FillRole::Tertiary)
                    .content(ColorRole::Outline)
                    .elevation(Elevation::Level4),
            ),
        );
        let scheme = *theme.scheme();
        // The instance's own hover patch wins field by field.
        let local = StyleOverride::NONE.hovered(StatePatch::NONE.fill(FillRole::Error));
        let s = theme.state_style(StyleSlot::Button, 40.0, &local, HOVER);
        assert_eq!(s.fill.map(|f| f.0), Some(scheme.error));
        assert_eq!(s.elevation, Some(Elevation::Level4));
        // A resting fill of the instance is not replaced by the theme's hover
        // fill, and the theme's content for that fill goes with it; the
        // elevation, which the instance did not set, still applies.
        let local = StyleOverride::NONE.fill(FillRole::Primary);
        let (slot, s) = theme.slot_state(StyleSlot::Button, 40.0, &local, HOVER);
        assert_eq!(slot.fill, scheme.primary);
        assert_eq!((s.fill, s.content), (None, None));
        assert_eq!(slot.elevation, Elevation::Level4);
    }

    #[test]
    fn several_states_apply_in_the_documented_order() {
        let local = StyleOverride::NONE
            .selected(
                StatePatch::NONE
                    .fill(FillRole::SecondaryContainer)
                    .elevation(Elevation::Level1),
            )
            .hovered(StatePatch::NONE.elevation(Elevation::Level2))
            .pressed(StatePatch::NONE.elevation(Elevation::Level3))
            .disabled(StatePatch::NONE.fill(FillRole::SurfaceVariant));
        let theme = ThemeManager::default();
        let scheme = *theme.scheme();
        let at = |state| theme.state_style(StyleSlot::Chip, 32.0, &local, state);
        let selected = InteractionState::REST.selected(true);
        assert_eq!(at(selected).elevation, Some(Elevation::Level1));
        // Hover over selected: the fill of selected stays, hover's elevation wins.
        let s = at(selected.hovered(true));
        assert_eq!(s.fill.map(|f| f.0), Some(scheme.secondary_container));
        assert_eq!(s.elevation, Some(Elevation::Level2));
        // Pressed wins over hovered; disabled wins over everything it sets.
        assert_eq!(
            at(selected.hovered(true).pressed(true)).elevation,
            Some(Elevation::Level3)
        );
        let s = at(selected.hovered(true).pressed(true).disabled(true));
        assert_eq!(s.fill.map(|f| f.0), Some(scheme.surface_variant));
    }

    #[test]
    fn high_contrast_drops_state_colors_and_keeps_shape_and_elevation() {
        let patch = StatePatch::NONE
            .fill(FillRole::Error)
            .content(ColorRole::OnError)
            .border(BorderRole::Primary, 2.0)
            .layer_color(ColorRole::Primary)
            .layer_opacity(0.3)
            .corner(CornerRole::Small)
            .elevation(Elevation::Level2);
        let mut theme = themed(DesignConfig::default().with_slot_state(
            StyleSlot::Card,
            StateKind::Hovered,
            patch,
        ));
        let local = StyleOverride::NONE.pressed(patch);
        theme.set_contrast(ContrastLevel::High);
        for (local, state) in [(StyleOverride::NONE, HOVER), (local, PRESS)] {
            let s = theme.state_style(StyleSlot::Card, 80.0, &local, state);
            assert_eq!(
                (s.fill, s.content, s.border, s.layer_color),
                (None, None, None, None)
            );
            assert_eq!(s.elevation, Some(Elevation::Level2));
            assert_eq!(s.layer_opacity, Some(0.3));
            assert_eq!(s.radii.map(CornerRadius4::to_array), Some([8.0; 4]));
        }
    }

    #[test]
    fn corners_resolve_like_the_resting_ones() {
        let mut theme = ThemeManager::default();
        let full = StyleOverride::NONE.pressed(StatePatch::NONE.corner(CornerRole::Full));
        let s = theme.state_style(StyleSlot::Card, 80.0, &full, PRESS);
        assert_eq!(s.radii.map(CornerRadius4::to_array), Some([40.0; 4]));
        let explicit = CornerRadius4 {
            top_left: 1.0,
            top_right: 2.0,
            bottom_right: 3.0,
            bottom_left: 4.0,
        };
        let local = StyleOverride::NONE.pressed(StatePatch::NONE.radii(explicit));
        let (slot, _) = theme.slot_state(StyleSlot::Card, 80.0, &local, PRESS);
        assert_eq!(slot.radii.to_array(), [1.0, 2.0, 3.0, 4.0]);
        theme.set_text_direction(crate::TextDirection::Rtl);
        let (slot, _) = theme.slot_state(StyleSlot::Card, 80.0, &local, PRESS);
        assert_eq!(slot.radii.to_array(), [2.0, 1.0, 4.0, 3.0]);
        // A corner role set later replaces explicit radii set before.
        let p = StatePatch::NONE
            .corner(CornerRole::Small)
            .over(StatePatch::NONE.radii(explicit));
        assert_eq!((p.corner, p.radii), (Some(CornerRole::Small), None));
    }

    #[test]
    fn a_zero_or_transparent_border_removes_the_border() {
        let theme = ThemeManager::default();
        let local = StyleOverride::NONE
            .hovered(StatePatch::NONE.border(BorderRole::Primary, 0.0))
            .pressed(StatePatch::NONE.border(BorderRole::Primary, f32::NAN));
        let (slot, s) = theme.slot_state(StyleSlot::CardOutlined, 80.0, &local, HOVER);
        assert_eq!((s.border, slot.border), (Some(None), None));
        let s = theme.state_style(StyleSlot::CardOutlined, 80.0, &local, PRESS);
        assert_eq!(s.border, Some(None));
        assert_eq!(StatePatch::NONE.layer_opacity(f32::NAN).layer_opacity, None);
        assert_eq!(StatePatch::NONE.layer_opacity(7.0).layer_opacity, Some(1.0));
    }

    #[test]
    fn a_scope_merges_over_the_app_like_the_resting_patches() {
        let hover_fill = |role| StatePatch::NONE.fill(role).elevation(Elevation::Level2);
        let app = StyleSheet::material3()
            .with_slot_state(
                StyleSlot::Button,
                StateKind::Hovered,
                hover_fill(FillRole::Error),
            )
            .with_slot_state(
                StyleSlot::Chip,
                StateKind::Hovered,
                hover_fill(FillRole::Error),
            );
        // A scope's group state patch hides the same field of the app's slot
        // state patch; fields it does not set stay.
        let scope = StyleSheet::material3().with_group_state(
            SurfaceGroup::Control,
            StateKind::Hovered,
            StatePatch::NONE.fill(FillRole::Tertiary),
        );
        let hover = app
            .clone()
            .merged(&scope)
            .slot_states(StyleSlot::Button)
            .get(StateKind::Hovered);
        assert_eq!(
            (hover.fill, hover.elevation),
            (Some(FillRole::Tertiary), Some(Elevation::Level2))
        );
        // A scope's resting fill hides the app's hover fill for that slot only.
        let scope = StyleSheet::material3().with_slot(
            StyleSlot::Button,
            SlotPatch::default().with_surface(SurfacePatch::default().with_fill(FillRole::Primary)),
        );
        let merged = app.clone().merged(&scope);
        let button = merged
            .slot_states(StyleSlot::Button)
            .get(StateKind::Hovered);
        assert_eq!(
            (button.fill, button.elevation),
            (None, Some(Elevation::Level2))
        );
        assert_eq!(
            merged
                .slot_states(StyleSlot::Chip)
                .get(StateKind::Hovered)
                .fill,
            Some(FillRole::Error)
        );
        // Through the theme: a ThemeOverride derives a theme with the patch.
        let theme = ThemeManager::default().derive(&ThemeOverride::default().with_slot_state(
            StyleSlot::Card,
            StateKind::Hovered,
            StatePatch::NONE.fill(FillRole::Error),
        ));
        let s = theme.state_style(StyleSlot::Card, 80.0, &StyleOverride::NONE, HOVER);
        assert_eq!(s.fill.map(|f| f.0), Some(theme.scheme().error));
    }

    #[test]
    fn sheets_and_overrides_stay_cheap_and_comparable() {
        fn is_copy<T: Copy>() {}
        is_copy::<StyleOverride>();
        assert!(std::mem::size_of::<StyleOverride>() <= 640);
        // Removing the only state patch is the same as never adding one.
        let sheet = StyleSheet::material3().with_slot_state(
            StyleSlot::Card,
            StateKind::Hovered,
            StatePatch::NONE,
        );
        assert_eq!(sheet, StyleSheet::material3());
        assert!(sheet.is_empty());
        assert!(StyleOverride::NONE.hovered(StatePatch::NONE).is_empty());
        let mut theme = ThemeManager::default();
        let before = theme.clone();
        theme.set_slot_state(StyleSlot::Card, StateKind::Hovered, StatePatch::NONE);
        assert!(theme == before);
    }
}
