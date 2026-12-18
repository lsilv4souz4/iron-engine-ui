//! # App style: corners, surface, material and elevation from the theme
//!
//! Every component points at a [`StyleSlot`]. The theme answers with a
//! [`ResolvedSlot`] (radii, fill, border, material, elevation) in this order:
//! the built-in table, then the patch of the slot's [`SurfaceGroup`], then the
//! patch of the slot itself. A `ThemeScope` changes the theme for a subtree
//! ([`ThemeOverride`](crate::ThemeOverride)); a setter on one component wins
//! over both. Nothing here reads a file: it is plain Rust.
//!
//! ```
//! use md3_design::app_style::{StyleSlot, SurfaceGroup, SurfacePatch};
//! use md3_design::{CornerRole, DesignConfig, MaterialKind, ThemeManager};
//!
//! let config = DesignConfig::default()
//!     .with_corner(CornerRole::Medium, 20.0)
//!     .with_surface_group(SurfaceGroup::Container, SurfacePatch::default().with_border_width(2.0));
//! let theme = ThemeManager::from_config(config).unwrap();
//! let card = theme.slot(StyleSlot::Card, 80.0);
//! assert_eq!(card.radii.top_left, 20.0);
//! assert_eq!(card.material, MaterialKind::Solid);
//! ```
// Indices are enum discriminants or positions in fixed-size tables of the same
// length, in range by construction.
#![allow(clippy::indexing_slicing)]

use crate::color::{Argb, DynamicScheme};
use crate::shape::{CornerSides, ShapeTokens};
use crate::tokens::{sane_dp, CornerRadius4, CornerRole, Elevation, ElevationLevel};

mod state;
pub use state::{InteractionState, ResolvedState, StateColor, StateKind, StatePatch, StateStyles};

/// Neutral and container color roles a fill can point at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillRole {
    /// `surface`.
    Surface,
    /// `surface_dim`.
    SurfaceDim,
    /// `surface_bright`.
    SurfaceBright,
    /// `surface_container_lowest`.
    ContainerLowest,
    /// `surface_container_low`.
    ContainerLow,
    /// `surface_container`.
    Container,
    /// `surface_container_high`.
    ContainerHigh,
    /// `surface_container_highest`.
    ContainerHighest,
    /// `surface_variant`.
    SurfaceVariant,
    /// `inverse_surface`.
    InverseSurface,
    /// `primary_container`.
    PrimaryContainer,
    /// `secondary_container`.
    SecondaryContainer,
    /// `tertiary_container`.
    TertiaryContainer,
    /// `error`.
    Error,
    /// `primary`.
    Primary,
    /// `secondary`.
    Secondary,
    /// `tertiary`.
    Tertiary,
    /// `scrim`.
    Scrim,
    /// No fill.
    Transparent,
    /// An explicit color outside the scheme (an escape). It goes through the
    /// same accessibility filter as any local fill (ignored under high
    /// contrast and forced colors), and [`Self::on_color`] reads over it.
    Custom(Argb),
}

impl FillRole {
    /// The color of this role in `scheme`.
    pub fn color(self, scheme: &DynamicScheme) -> Argb {
        match self {
            Self::Surface => scheme.surface,
            Self::SurfaceDim => scheme.surface_dim,
            Self::SurfaceBright => scheme.surface_bright,
            Self::ContainerLowest => scheme.surface_container_lowest,
            Self::ContainerLow => scheme.surface_container_low,
            Self::Container => scheme.surface_container,
            Self::ContainerHigh => scheme.surface_container_high,
            Self::ContainerHighest => scheme.surface_container_highest,
            Self::SurfaceVariant => scheme.surface_variant,
            Self::InverseSurface => scheme.inverse_surface,
            Self::PrimaryContainer => scheme.primary_container,
            Self::SecondaryContainer => scheme.secondary_container,
            Self::TertiaryContainer => scheme.tertiary_container,
            Self::Error => scheme.error,
            Self::Primary => scheme.primary,
            Self::Secondary => scheme.secondary,
            Self::Tertiary => scheme.tertiary,
            Self::Scrim => scheme.scrim,
            Self::Transparent => Argb::TRANSPARENT,
            Self::Custom(color) => color,
        }
    }
    /// The "on" color that reads over this fill.
    pub fn on_color(self, scheme: &DynamicScheme) -> Argb {
        match self {
            Self::InverseSurface => scheme.inverse_on_surface,
            Self::PrimaryContainer => scheme.on_primary_container,
            Self::SecondaryContainer => scheme.on_secondary_container,
            Self::TertiaryContainer => scheme.on_tertiary_container,
            Self::Error => scheme.on_error,
            Self::Primary => scheme.on_primary,
            Self::Secondary => scheme.on_secondary,
            Self::Tertiary => scheme.on_tertiary,
            Self::SurfaceVariant => scheme.on_surface_variant,
            Self::Custom(color) => custom_on_color(color, scheme),
            _ => scheme.on_surface,
        }
    }
}

/// `on_surface` when it reads over `fill` (a translucent fill is judged over
/// `surface`), else black or white, whichever reads better.
fn custom_on_color(fill: Argb, scheme: &DynamicScheme) -> Argb {
    let a = u32::from(fill.a());
    let mix = |f: u8, b: u8| ((u32::from(f) * a + u32::from(b) * (255 - a) + 127) / 255) as u8;
    let back = scheme.surface;
    let seen = Argb::from_rgb(
        mix(fill.r(), back.r()),
        mix(fill.g(), back.g()),
        mix(fill.b(), back.b()),
    );
    crate::color::readable_foreground(seen, scheme.on_surface, 4.5).unwrap_or(scheme.on_surface)
}

/// Border color by theme role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderRole {
    /// `outline`.
    Outline,
    /// `outline_variant`.
    OutlineVariant,
    /// `primary`.
    Primary,
    /// `secondary`.
    Secondary,
    /// `tertiary`.
    Tertiary,
    /// `on_surface`.
    OnSurface,
    /// No border.
    Transparent,
    /// An explicit color outside the scheme (an escape); filtered like any
    /// local border.
    Custom(Argb),
}

impl BorderRole {
    /// The color of this role in `scheme`.
    pub fn color(self, scheme: &DynamicScheme) -> Argb {
        match self {
            Self::Outline => scheme.outline,
            Self::OutlineVariant => scheme.outline_variant,
            Self::Primary => scheme.primary,
            Self::Secondary => scheme.secondary,
            Self::Tertiary => scheme.tertiary,
            Self::OnSurface => scheme.on_surface,
            Self::Transparent => Argb::TRANSPARENT,
            Self::Custom(color) => color,
        }
    }
}

impl From<Argb> for BorderRole {
    fn from(color: Argb) -> Self {
        Self::Custom(color)
    }
}

/// Glass variant, as in the renderer's glass material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GlassKind {
    /// Regular glass.
    #[default]
    Regular,
    /// Clear glass.
    Clear,
}

/// How a surface is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MaterialKind {
    /// Opaque fill (today's default).
    #[default]
    Solid,
    /// Translucent glass. Reduced transparency and high contrast make it solid.
    Glass(GlassKind),
    /// No fill, border only (the border falls back to 1 dp if the rule has none).
    Outline,
}

impl MaterialKind {
    /// `true` for [`MaterialKind::Glass`].
    pub fn is_glass(self) -> bool {
        matches!(self, Self::Glass(_))
    }
}

/// Fill, border, material and elevation of a surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceStyle {
    /// Fill color role.
    pub fill: FillRole,
    /// Border color role.
    pub border: BorderRole,
    /// Border width in dp; 0 is none.
    pub border_width: f32,
    /// Solid, glass or outline.
    pub material: MaterialKind,
    /// Elevation level (dp and shadow come from the theme's `ElevationConfig`).
    pub elevation: ElevationLevel,
}

/// Where the fill color comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FillPolicy {
    /// `SurfaceStyle::fill` is the fill.
    #[default]
    Role,
    /// The component variant (filled, tonal, outlined...) chooses the colors;
    /// corners, border width, material and elevation still apply.
    Variant,
}

/// Groups of slots that a theme patch can address at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceGroup {
    /// Cards, surfaces, windows.
    Container,
    /// Menus, popovers, tooltips, dialogs, lists that open over content.
    Floating,
    /// Text fields and selects.
    Field,
    /// Buttons, chips, switches and other controls.
    Control,
    /// Bars, bottom sheets, floating action buttons.
    Navigation,
}

impl SurfaceGroup {
    /// Every group, in declaration order.
    pub const ALL: &'static [SurfaceGroup] = &[
        Self::Container,
        Self::Floating,
        Self::Field,
        Self::Control,
        Self::Navigation,
    ];
    fn index(self) -> usize {
        self as usize
    }
}

/// Number of [`SurfaceGroup`]s.
const GROUP_COUNT: usize = SurfaceGroup::ALL.len();

/// One row per slot, every default in one place: group, corner role, corner
/// role while pressed, rounded sides, fill, border role, border width (dp),
/// elevation, fill policy, hover raise, press raise.
macro_rules! slots {
    ($($name:ident => $group:ident, $corner:ident, $pressed:expr, $sides:ident,
        $fill:ident, $border:ident, $bw:expr, $elev:ident, $policy:ident,
        $hover:expr, $press:expr;)+) => {
        /// One entry per component part that has a look.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum StyleSlot { $(
            #[doc = concat!("`", stringify!($name), "` (group ", stringify!($group), ").")]
            $name,
        )+ }
        impl StyleSlot {
            /// Every slot.
            pub const ALL: &'static [StyleSlot] = &[$(StyleSlot::$name),+];
            /// The group a slot belongs to.
            pub fn group(self) -> SurfaceGroup {
                match self { $(Self::$name => SurfaceGroup::$group,)+ }
            }
            /// The built-in entry: the only place with default numbers and roles.
            pub fn builtin(self) -> SlotStyle {
                match self { $(Self::$name => SlotStyle {
                    corner: CornerRole::$corner,
                    corner_pressed: $pressed,
                    sides: CornerSides::$sides,
                    surface: SurfaceStyle {
                        fill: FillRole::$fill,
                        border: BorderRole::$border,
                        border_width: $bw,
                        material: MaterialKind::Solid,
                        elevation: Elevation::$elev,
                    },
                    fill_policy: FillPolicy::$policy,
                    hover_raise: $hover,
                    press_raise: $press,
                },)+ }
            }
        }
    };
}

slots! {
    Button => Control, Full, None, All, Transparent, Outline, 1.0, Level0, Variant, 0, 0;
    IconButton => Control, Full, Some(CornerRole::Small), All, Transparent, Outline, 1.0, Level0, Variant, 0, 0;
    Fab => Navigation, Large, None, All, PrimaryContainer, Transparent, 0.0, Level3, Role, 1, 0;
    FabLarge => Navigation, ExtraLarge, None, All, PrimaryContainer, Transparent, 0.0, Level3, Role, 1, 0;
    ToggleButton => Control, Medium, Some(CornerRole::Small), All, Transparent, Outline, 1.0, Level0, Variant, 0, 0;
    ButtonGroup => Control, Full, None, All, Transparent, Outline, 1.0, Level0, Variant, 0, 0;
    SegmentedButton => Control, Full, None, All, Transparent, Outline, 1.0, Level0, Variant, 0, 0;
    SplitButton => Control, Full, None, All, Transparent, Outline, 1.0, Level0, Variant, 0, 0;
    Chip => Control, Small, None, All, Transparent, Outline, 1.0, Level0, Variant, 0, 0;
    Switch => Control, Full, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    Checkbox => Control, Minimal, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    Radio => Control, Full, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    Card => Container, Medium, None, All, ContainerLow, Transparent, 0.0, Level1, Role, 1, 0;
    CardFilled => Container, Medium, None, All, ContainerHighest, Transparent, 0.0, Level0, Role, 0, 0;
    CardOutlined => Container, Medium, None, All, Surface, OutlineVariant, 1.0, Level0, Role, 0, 0;
    Surface => Container, Medium, None, All, Surface, Transparent, 0.0, Level0, Role, 0, 0;
    Window => Container, Medium, None, All, ContainerHigh, OutlineVariant, 1.0, Level3, Role, 0, 0;
    AccordionListItem => Container, None, None, All, Transparent, Transparent, 0.0, Level0, Role, 0, 0;
    AccordionDisclosure => Container, Small, None, All, Transparent, Transparent, 0.0, Level0, Role, 0, 0;
    AccordionPanel => Container, Medium, None, All, Container, Transparent, 0.0, Level0, Role, 0, 0;
    ExtrasPanel => Container, Small, None, All, ContainerLow, OutlineVariant, 2.0, Level0, Role, 0, 0;
    Skeleton => Container, Medium, None, All, ContainerHighest, Transparent, 0.0, Level0, Role, 0, 0;
    SkeletonText => Container, ExtraSmall, None, All, ContainerHighest, Transparent, 0.0, Level0, Role, 0, 0;
    Dialog => Floating, ExtraLarge, None, All, ContainerHigh, Transparent, 0.0, Level3, Role, 0, 0;
    Popover => Floating, Medium, None, All, Container, Transparent, 0.0, Level2, Role, 0, 0;
    Menu => Floating, ExtraSmall, None, All, Container, OutlineVariant, 1.0, Level2, Role, 0, 0;
    Tooltip => Floating, ExtraSmall, None, All, InverseSurface, Transparent, 0.0, Level0, Role, 0, 0;
    Autocomplete => Floating, ExtraSmall, None, All, Container, Transparent, 0.0, Level2, Role, 0, 0;
    SelectList => Floating, ExtraSmall, None, All, ContainerHighest, Outline, 1.0, Level0, Role, 0, 0;
    DatePicker => Floating, Large, None, All, Container, Transparent, 0.0, Level1, Role, 0, 0;
    TimePicker => Floating, Large, None, All, Container, Transparent, 0.0, Level1, Role, 0, 0;
    Select => Field, ExtraSmall, None, All, ContainerHighest, Outline, 1.0, Level0, Role, 0, 0;
    TextField => Field, ExtraSmall, None, All, Transparent, Outline, 1.0, Level0, Role, 0, 0;
    TextFieldFilled => Field, ExtraSmall, None, Top, ContainerHighest, Transparent, 0.0, Level0, Role, 0, 0;
    ListRow => Control, Medium, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    StatusBar => Control, ExtraSmall, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    Avatar => Control, Full, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    Badge => Control, Full, None, All, Error, Transparent, 0.0, Level0, Role, 0, 0;
    FocusRing => Control, ExtraSmall, None, All, Transparent, Primary, 0.0, Level0, Role, 0, 0;
    Sheet => Navigation, ExtraLarge, None, Top, ContainerLow, Transparent, 0.0, Level1, Role, 0, 0;
    AppBar => Navigation, None, None, All, Container, Transparent, 0.0, Level1, Role, 0, 0;
    NavigationBar => Navigation, None, None, All, Container, Transparent, 0.0, Level0, Role, 0, 0;
    NavigationIndicator => Navigation, Large, None, All, SecondaryContainer, Transparent, 0.0, Level0, Role, 0, 0;
    WebViewFrame => Container, Medium, None, All, ContainerHigh, OutlineVariant, 1.0, Level0, Role, 0, 0;
    Chart => Container, Medium, None, All, Transparent, Transparent, 0.0, Level0, Role, 0, 0;
    FloatingToolbar => Navigation, Full, None, All, Container, Transparent, 0.0, Level0, Role, 0, 0;
    Snackbar => Floating, ExtraSmall, None, All, InverseSurface, Transparent, 0.0, Level3, Variant, 0, 0;
    Toast => Floating, Medium, None, All, InverseSurface, Transparent, 0.0, Level3, Variant, 0, 0;
    ColorPickerPanel => Container, Medium, None, All, ContainerLow, Transparent, 0.0, Level0, Role, 0, 0;
    Document => Container, Medium, None, All, ContainerLowest, OutlineVariant, 0.0, Level0, Role, 0, 0;
    DataGridCard => Container, Medium, None, All, Surface, OutlineVariant, 1.0, Level0, Role, 0, 0;
    DragPreview => Container, Small, None, All, Primary, Primary, 2.0, Level0, Role, 0, 0;
    DragChip => Floating, Large, None, All, InverseSurface, Transparent, 0.0, Level0, Role, 0, 0;
    DockTabBar => Container, None, None, All, Container, Transparent, 0.0, Level0, Role, 0, 0;
    DockTab => Container, Small, None, Top, Surface, Transparent, 0.0, Level0, Role, 0, 0;
    SheetDocked => Navigation, None, None, All, Surface, OutlineVariant, 1.0, Level0, Role, 0, 0;
    WindowTitleBar => Container, None, None, All, ContainerHighest, Transparent, 0.0, Level0, Role, 0, 0;
    DragGhost => Container, None, None, All, ContainerHigh, Transparent, 0.0, Level0, Role, 0, 0;
    ColorSwatch => Container, ExtraSmall, None, All, ContainerHighest, Outline, 1.0, Level0, Role, 0, 0;
    TimePickerDial => Floating, Full, None, All, ContainerHighest, OutlineVariant, 1.0, Level0, Role, 0, 0;
    MenuBar => Navigation, None, None, All, Container, Transparent, 0.0, Level0, Role, 0, 0;
    MegaMenu => Navigation, None, None, All, Container, Transparent, 0.0, Level0, Role, 0, 0;
    StatusBarStrip => Navigation, None, None, All, Container, OutlineVariant, 1.0, Level0, Role, 0, 0;
    // Items inside a composite component (a row, a tab, a cell). They paint
    // nothing at rest by themselves: the component reads only their state
    // patches, for the item that is hovered, pressed, focused, selected or
    // disabled.
    MenuItem => Control, None, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    Tab => Control, None, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    NavigationItem => Control, Full, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    ToolbarItem => Control, Full, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    Slider => Control, Full, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    // The inactive track and the tick marks of the sliders: like the handle
    // (`Slider`), they compute their resting colors and read the state
    // patches of their own slot.
    SliderTrack => Control, Full, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    SliderTick => Control, Full, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    Rating => Control, Full, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    StepperStep => Control, Full, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    DataRow => Control, None, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    PageButton => Control, Full, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    DateCell => Control, Full, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    SearchBar => Field, Full, None, All, ContainerHigh, Transparent, 0.0, Level0, Variant, 0, 0;
    Breadcrumb => Control, Small, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
    CodeEditor => Field, None, None, All, Transparent, Transparent, 0.0, Level0, Variant, 0, 0;
}

impl StyleSlot {
    fn index(self) -> usize {
        self as usize
    }
}

/// Look of one slot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlotStyle {
    /// Corner role (`Full` is half the height).
    pub corner: CornerRole,
    /// Corner role while pressed, for morphing controls.
    pub corner_pressed: Option<CornerRole>,
    /// Which corners are rounded.
    pub sides: CornerSides,
    /// Fill, border, material, elevation.
    pub surface: SurfaceStyle,
    /// Whether the fill role or the component variant decides the color.
    pub fill_policy: FillPolicy,
    /// Levels added on hover (`Elevation::raise`).
    pub hover_raise: u8,
    /// Levels added while pressed.
    pub press_raise: u8,
}

/// Fields of a [`SurfaceStyle`] that a patch changes; `None` keeps the value.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SurfacePatch {
    /// Fill role.
    pub fill: Option<FillRole>,
    /// Border color role.
    pub border: Option<BorderRole>,
    /// Border width in dp.
    pub border_width: Option<f32>,
    /// Material.
    pub material: Option<MaterialKind>,
    /// Elevation level.
    pub elevation: Option<ElevationLevel>,
}

impl SurfacePatch {
    /// Sets the fill role.
    pub fn with_fill(mut self, fill: FillRole) -> Self {
        self.fill = Some(fill);
        self
    }
    /// Sets border color role and width.
    pub fn with_border(mut self, role: BorderRole, width: f32) -> Self {
        self.border = Some(role);
        self.border_width = Some(width);
        self
    }
    /// Sets the border width.
    pub fn with_border_width(mut self, width: f32) -> Self {
        self.border_width = Some(width);
        self
    }
    /// Sets the material.
    pub fn with_material(mut self, material: MaterialKind) -> Self {
        self.material = Some(material);
        self
    }
    /// Sets the elevation level.
    pub fn with_elevation(mut self, level: ElevationLevel) -> Self {
        self.elevation = Some(level);
        self
    }
    /// `true` when nothing is set.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
    /// This patch over `base`: fields set here win.
    pub fn over(self, base: Self) -> Self {
        Self {
            fill: self.fill.or(base.fill),
            border: self.border.or(base.border),
            border_width: self.border_width.or(base.border_width),
            material: self.material.or(base.material),
            elevation: self.elevation.or(base.elevation),
        }
    }
    /// This patch without the fields `other` sets.
    fn without(self, other: Self) -> Self {
        Self {
            fill: self.fill.filter(|_| other.fill.is_none()),
            border: self.border.filter(|_| other.border.is_none()),
            border_width: self.border_width.filter(|_| other.border_width.is_none()),
            material: self.material.filter(|_| other.material.is_none()),
            elevation: self.elevation.filter(|_| other.elevation.is_none()),
        }
    }
    fn only_style(self) -> Self {
        Self {
            fill: None,
            border: None,
            border_width: None,
            material: None,
            elevation: self.elevation,
        }
    }
    fn apply(self, mut s: SurfaceStyle) -> SurfaceStyle {
        s.fill = self.fill.unwrap_or(s.fill);
        s.border = self.border.unwrap_or(s.border);
        s.border_width = sane_dp(self.border_width.unwrap_or(s.border_width), 0.0);
        s.material = self.material.unwrap_or(s.material);
        s.elevation = self.elevation.unwrap_or(s.elevation);
        s
    }
}

/// A [`SurfacePatch`] aimed at one group, or at every group (`group: None`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GroupedSurfacePatch {
    /// The group; `None` is every group.
    pub group: Option<SurfaceGroup>,
    /// What changes.
    pub patch: SurfacePatch,
}

/// Fields of a [`SlotStyle`] that a patch changes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SlotPatch {
    /// Corner role.
    pub corner: Option<CornerRole>,
    /// Corner role while pressed.
    pub corner_pressed: Option<CornerRole>,
    /// Which corners are rounded.
    pub sides: Option<CornerSides>,
    /// Surface fields.
    pub surface: SurfacePatch,
}

impl SlotPatch {
    const EMPTY: Self = Self {
        corner: None,
        corner_pressed: None,
        sides: None,
        surface: SurfacePatch {
            fill: None,
            border: None,
            border_width: None,
            material: None,
            elevation: None,
        },
    };
    /// Sets the corner role.
    pub fn with_corner(mut self, role: CornerRole) -> Self {
        self.corner = Some(role);
        self
    }
    /// Sets the surface fields.
    pub fn with_surface(mut self, surface: SurfacePatch) -> Self {
        self.surface = surface;
        self
    }
    /// Sets which corners are rounded.
    pub fn with_sides(mut self, sides: CornerSides) -> Self {
        self.sides = Some(sides);
        self
    }
    /// `true` when nothing is set.
    pub fn is_empty(&self) -> bool {
        *self == Self::EMPTY
    }
    /// This patch over `base`: fields set here win.
    pub fn over(self, base: Self) -> Self {
        Self {
            corner: self.corner.or(base.corner),
            corner_pressed: self.corner_pressed.or(base.corner_pressed),
            sides: self.sides.or(base.sides),
            surface: self.surface.over(base.surface),
        }
    }
}

/// Number of [`StyleSlot`]s, from the table.
const SLOT_COUNT: usize = StyleSlot::ALL.len();
const _: () = assert!(SLOT_COUNT <= 128, "SlotSet holds 128 slots");

/// The slot table of a theme: the built-in entries plus group and slot patches.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleSheet {
    groups: [SurfacePatch; GROUP_COUNT],
    slots: [SlotPatch; SLOT_COUNT],
    /// State patches; `None` while there is none.
    states: Option<std::sync::Arc<state::StateSheet>>,
}

impl Default for StyleSheet {
    fn default() -> Self {
        Self::material3()
    }
}

impl StyleSheet {
    /// The built-in table, no patches (today's look).
    pub fn material3() -> Self {
        Self {
            groups: [SurfacePatch::default(); GROUP_COUNT],
            slots: [SlotPatch::EMPTY; SLOT_COUNT],
            states: None,
        }
    }
    fn edit_states(mut self, edit: impl FnOnce(&mut state::StateSheet)) -> Self {
        let mut arc = self
            .states
            .take()
            .unwrap_or_else(|| std::sync::Arc::new(state::StateSheet::empty()));
        edit(std::sync::Arc::make_mut(&mut arc));
        // An empty table reads as no table, so two sheets with no state patch
        // compare equal however they were built.
        self.states = (!arc.is_empty()).then_some(arc);
        self
    }
    /// What the slots of `group` change in the state `kind` (merged over a
    /// previous patch of that group and state). See [`StatePatch`].
    pub fn with_group_state(self, group: SurfaceGroup, kind: StateKind, patch: StatePatch) -> Self {
        self.edit_states(|s| s.patch_group(group, kind, patch))
    }
    /// [`Self::with_group_state`] for every group.
    pub fn with_all_groups_state(self, kind: StateKind, patch: StatePatch) -> Self {
        self.edit_states(|s| {
            for &g in SurfaceGroup::ALL {
                s.patch_group(g, kind, patch);
            }
        })
    }
    /// What `slot` changes in the state `kind` (merged over a previous patch
    /// of that slot and state); wins over the group's.
    pub fn with_slot_state(self, slot: StyleSlot, kind: StateKind, patch: StatePatch) -> Self {
        self.edit_states(|s| s.patch_slot(slot, kind, patch))
    }
    /// The state patches of `slot`: the group's, then the slot's.
    pub fn slot_states(&self, slot: StyleSlot) -> StateStyles {
        self.states
            .as_ref()
            .map_or(StateStyles::NONE, |s| s.of(slot))
    }
    /// Patches one group (merged over a previous patch of that group).
    pub fn with_group(mut self, group: SurfaceGroup, patch: SurfacePatch) -> Self {
        let i = group.index();
        self.groups[i] = patch.over(self.groups[i]);
        self
    }
    /// Patches every group.
    pub fn with_all_groups(mut self, patch: SurfacePatch) -> Self {
        for &g in SurfaceGroup::ALL {
            self = self.with_group(g, patch);
        }
        self
    }
    /// Applies a patch aimed at a group, or at all of them.
    pub fn with_grouped(self, grouped: GroupedSurfacePatch) -> Self {
        match grouped.group {
            Some(g) => self.with_group(g, grouped.patch),
            None => self.with_all_groups(grouped.patch),
        }
    }
    /// Patches one slot (merged over a previous patch of that slot).
    pub fn with_slot(mut self, slot: StyleSlot, patch: SlotPatch) -> Self {
        let p = &mut self.slots[slot.index()];
        *p = patch.over(*p);
        self
    }
    /// `other` over this sheet: group by group and slot by slot, the fields
    /// `other` sets win, the rest stays (so two patches on different groups
    /// or fields both apply). The order of one field is: built-in, this
    /// sheet's group, this sheet's slot, `other`'s group, `other`'s slot: a
    /// group patch of `other` beats a slot patch of this sheet for the same
    /// field (a scope beats the app).
    ///
    /// State patches follow the same order, and a resting field `other` sets
    /// hides that field in this sheet's state patches.
    pub fn merged(mut self, other: &StyleSheet) -> Self {
        if self.states.is_some() || other.states.is_some() {
            let theirs = other.states.clone();
            self = self.edit_states(|mine| {
                mine.merge(theirs.as_deref(), &other.groups, |i| {
                    let p = &other.slots[i];
                    (p.surface, p.corner.is_some())
                });
            });
        }
        for (mine, theirs) in self.groups.iter_mut().zip(&other.groups) {
            *mine = theirs.over(*mine);
        }
        for (i, (mine, theirs)) in self.slots.iter_mut().zip(&other.slots).enumerate() {
            let group = StyleSlot::ALL[i].group().index();
            mine.surface = mine.surface.without(other.groups[group]);
            *mine = theirs.over(*mine);
        }
        self
    }
    /// `true` when no group and no slot is patched.
    pub fn is_empty(&self) -> bool {
        self.groups.iter().all(SurfacePatch::is_empty)
            && self.slots.iter().all(SlotPatch::is_empty)
            && self.states.is_none()
    }
    /// The entry of `slot`: built-in, then group patch, then slot patch.
    pub fn style(&self, slot: StyleSlot) -> SlotStyle {
        let mut s = slot.builtin();
        s.surface = self.groups[slot.group().index()].apply(s.surface);
        let p = &self.slots[slot.index()];
        s.corner = p.corner.unwrap_or(s.corner);
        s.corner_pressed = p.corner_pressed.or(s.corner_pressed);
        s.sides = p.sides.unwrap_or(s.sides);
        s.surface = p.surface.apply(s.surface);
        s
    }
    /// Same as [`Self::style`], dropping fill, border and material patches
    /// (high contrast and forced colors).
    pub fn style_plain(&self, slot: StyleSlot) -> SlotStyle {
        let mut s = slot.builtin();
        s.surface = self.groups[slot.group().index()]
            .only_style()
            .apply(s.surface);
        let p = &self.slots[slot.index()];
        s.corner = p.corner.unwrap_or(s.corner);
        s.corner_pressed = p.corner_pressed.or(s.corner_pressed);
        s.sides = p.sides.unwrap_or(s.sides);
        s.surface = p.surface.only_style().apply(s.surface);
        s
    }
}

/// The accessibility filter applied when a slot is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StyleFilter {
    /// Ignore fill, border and material patches (forced colors, high contrast).
    pub plain: bool,
    /// Glass becomes solid (reduced transparency, high contrast).
    pub solid: bool,
}

/// A set of [`StyleSlot`]s (a bit per slot).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SlotSet(u128);

impl SlotSet {
    /// The empty set.
    pub const EMPTY: Self = Self(0);
    /// Adds `slot`.
    pub fn insert(&mut self, slot: StyleSlot) {
        self.0 |= 1u128 << slot.index();
    }
    /// `true` when `slot` is in the set.
    pub fn contains(self, slot: StyleSlot) -> bool {
        self.0 & (1u128 << slot.index()) != 0
    }
    /// `true` when the set has no slot.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// What a component paints: radii, colors, material, elevation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedSlot {
    /// Corner radii in dp.
    pub radii: CornerRadius4,
    /// Radii while pressed, when the slot morphs.
    pub radii_pressed: Option<CornerRadius4>,
    /// Fill color (transparent for outline material and transparent fills).
    pub fill: Argb,
    /// Text and icon color that reads over the fill.
    pub on_fill: Argb,
    /// Border color and width in dp.
    pub border: Option<(Argb, f32)>,
    /// Material.
    pub material: MaterialKind,
    /// Base elevation level.
    pub elevation: ElevationLevel,
    /// Whether the variant of the component chooses the colors.
    pub fill_policy: FillPolicy,
    /// Levels added on hover.
    pub hover_raise: u8,
    /// Levels added while pressed.
    pub press_raise: u8,
}

/// Explicit radii as the slot shows them: `explicit` is given left to right
/// (`top_left` first), so it is mirrored in a right-to-left theme; the
/// slot's `sides` still decide which corners are rounded; every radius that
/// is not finite or is negative becomes 0.
fn explicit_radii(explicit: CornerRadius4, sides: CornerSides, rtl: bool) -> CornerRadius4 {
    let e = if rtl {
        CornerRadius4 {
            top_left: explicit.top_right,
            top_right: explicit.top_left,
            bottom_right: explicit.bottom_left,
            bottom_left: explicit.bottom_right,
        }
    } else {
        explicit
    };
    let [tl, tr, br, bl] = sides.rounded(rtl);
    let pick = |r: f32, kept: bool| if kept { sane_dp(r, 0.0) } else { 0.0 };
    CornerRadius4 {
        top_left: pick(e.top_left, tl),
        top_right: pick(e.top_right, tr),
        bottom_right: pick(e.bottom_right, br),
        bottom_left: pick(e.bottom_left, bl),
    }
}

/// Explicit changes to one component instance over what the theme says for its
/// slot; every field `None` keeps the theme value. The theme resolves it
/// ([`ThemeManager::slot_with`](crate::ThemeManager::slot_with)): the slot's
/// sides and the text direction still shape the corners, and the accessibility
/// filter (high contrast, forced colors, reduced transparency) runs last, so a
/// local fill, border or material never defeats it.
///
/// Build it with the chainable methods:
///
/// ```
/// use md3_design::app_style::{BorderRole, FillRole, StyleOverride, StyleSlot};
/// use md3_design::{CornerRole, ThemeManager};
///
/// let local = StyleOverride::NONE
///     .corner(CornerRole::Large)
///     .fill(FillRole::Error)
///     .border(BorderRole::Outline, 2.0);
/// let card = ThemeManager::default().slot_with(StyleSlot::Card, 80.0, &local);
/// assert_eq!(card.radii.top_left, 16.0);
/// assert_eq!(card.border.map(|b| b.1), Some(2.0));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StyleOverride {
    /// Corner role instead of the slot's.
    pub corner: Option<CornerRole>,
    /// Explicit radii in dp (outside the scale); wins over `corner`. Given
    /// left to right: mirrored in RTL; the slot's sides still decide which
    /// corners are rounded; a radius that is not finite or is negative is 0.
    pub radii: Option<CornerRadius4>,
    /// Fill role.
    pub fill: Option<FillRole>,
    /// Border role and width in dp (`0` = no border).
    pub border: Option<(BorderRole, f32)>,
    /// Material.
    pub material: Option<MaterialKind>,
    /// Base elevation level.
    pub elevation: Option<ElevationLevel>,
    /// What this instance changes per interaction state; see
    /// [`Self::hovered`], [`Self::pressed`] and the like.
    pub states: StateStyles,
    /// What this instance changes in the press ripple of the theme (off,
    /// color, opacity, durations); see [`Self::ripple`].
    pub ripple: crate::tokens::RipplePatch,
}

impl StyleOverride {
    /// No override.
    pub const NONE: Self = Self {
        ripple: crate::tokens::RipplePatch::NONE,
        corner: None,
        radii: None,
        fill: None,
        border: None,
        material: None,
        elevation: None,
        states: StateStyles::NONE,
    };
    /// Corner role instead of the slot's.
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
    /// Fill role.
    #[must_use]
    pub fn fill(mut self, role: FillRole) -> Self {
        self.fill = Some(role);
        self
    }
    /// An explicit fill color outside the scheme; the accessibility filter
    /// ignores it like any local fill, and `on_fill` reads over it.
    #[must_use]
    pub fn fill_color(self, color: Argb) -> Self {
        self.fill(FillRole::Custom(color))
    }
    /// An explicit border color outside the scheme, `width` dp wide.
    #[must_use]
    pub fn border_color(self, color: Argb, width: f32) -> Self {
        self.border(BorderRole::Custom(color), width)
    }
    /// Border role and width in dp (`0` = no border).
    #[must_use]
    pub fn border(mut self, role: BorderRole, width: f32) -> Self {
        self.border = Some((role, width));
        self
    }
    /// Material.
    #[must_use]
    pub fn material(mut self, material: MaterialKind) -> Self {
        self.material = Some(material);
        self
    }
    /// Base elevation level.
    #[must_use]
    pub fn elevation(mut self, level: ElevationLevel) -> Self {
        self.elevation = Some(level);
        self
    }
    /// Changes of the press ripple for this instance: off, another color,
    /// opacity or durations. The fields the patch leaves unset follow the
    /// theme.
    #[must_use]
    pub fn ripple(mut self, ripple: crate::tokens::RipplePatch) -> Self {
        self.ripple = ripple;
        self
    }
    /// No press ripple on this instance.
    #[must_use]
    pub fn without_ripple(self) -> Self {
        self.ripple(crate::tokens::RipplePatch::OFF)
    }
    /// Whether nothing is overridden.
    pub fn is_empty(&self) -> bool {
        self.rest_is_empty() && self.states.is_empty() && self.ripple.is_empty()
    }
    /// Only the state patches and the ripple of this style, with no resting
    /// field: for the items of a composite, whose owner keeps the resting
    /// fields for its own surface.
    #[must_use]
    pub const fn states_only(&self) -> Self {
        Self {
            states: self.states,
            ripple: self.ripple,
            ..Self::NONE
        }
    }
    /// Whether the resting look is untouched (state patches aside).
    pub fn rest_is_empty(&self) -> bool {
        self.corner.is_none()
            && self.radii.is_none()
            && self.fill.is_none()
            && self.border.is_none()
            && self.material.is_none()
            && self.elevation.is_none()
    }
}

/// What the resolution of one slot needs from the theme besides the slot.
#[derive(Debug, Clone, Copy)]
pub struct SlotEnv<'a> {
    /// Corner scale.
    pub shape: &'a ShapeTokens,
    /// Colors.
    pub scheme: &'a DynamicScheme,
    /// Right-to-left text direction.
    pub rtl: bool,
    /// Accessibility filter.
    pub filter: StyleFilter,
}

impl StyleFilter {
    /// Every combination, in the order of [`Self::index`].
    const ALL: [StyleFilter; 4] = [
        StyleFilter {
            plain: false,
            solid: false,
        },
        StyleFilter {
            plain: false,
            solid: true,
        },
        StyleFilter {
            plain: true,
            solid: false,
        },
        StyleFilter {
            plain: true,
            solid: true,
        },
    ];
    fn index(self) -> usize {
        usize::from(self.plain) * 2 + usize::from(self.solid)
    }
}

/// A [`StyleSheet`] merged for one theme state: the entry of every slot under
/// each accessibility filter, computed once when the theme is built.
///
/// The tables sit behind an `Arc`: cloning a theme shares them instead of
/// copying every entry, and comparing two clones stops at the pointer.
#[derive(Debug, Clone)]
pub struct ResolvedStyle {
    pub(crate) tables: std::sync::Arc<StyleTables>,
}

impl PartialEq for ResolvedStyle {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.tables, &other.tables) || self.tables == other.tables
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct StyleTables {
    tables: [[SlotStyle; SLOT_COUNT]; 4],
    glass: [SlotSet; 4],
    states: Option<state::StateTables>,
}

impl ResolvedStyle {
    pub(crate) fn new(sheet: &StyleSheet) -> Self {
        let tables = StyleFilter::ALL.map(|filter| {
            std::array::from_fn(|i| {
                let slot = StyleSlot::ALL[i];
                let mut s = if filter.plain {
                    sheet.style_plain(slot)
                } else {
                    sheet.style(slot)
                };
                if filter.solid && s.surface.material.is_glass() {
                    s.surface.material = MaterialKind::Solid;
                }
                s
            })
        });
        let glass = tables.each_ref().map(|table: &[SlotStyle; SLOT_COUNT]| {
            let mut set = SlotSet::EMPTY;
            for (i, s) in table.iter().enumerate() {
                if s.surface.material.is_glass() {
                    set.insert(StyleSlot::ALL[i]);
                }
            }
            set
        });
        Self {
            tables: std::sync::Arc::new(StyleTables {
                tables,
                glass,
                states: sheet.states.as_deref().map(state::StateTables::new),
            }),
        }
    }

    /// The merged entry of `slot` before colors are looked up.
    pub fn style(&self, slot: StyleSlot, filter: StyleFilter) -> SlotStyle {
        self.tables.tables[filter.index()][slot.index()]
    }

    /// The slots whose material is glass under `filter`.
    pub fn glass_slots(&self, filter: StyleFilter) -> SlotSet {
        self.tables.glass[filter.index()]
    }

    /// The slots the theme gives at least one state patch (their group's
    /// included). A component reads it in `layout` to know whether its state
    /// changes need the animated style change.
    pub fn styled_state_slots(&self) -> SlotSet {
        self.tables
            .states
            .as_ref()
            .map_or(SlotSet::EMPTY, state::StateTables::styled)
    }

    /// What `state` changes for `slot` on a component `height` dp tall: the
    /// theme's state patches under the instance's (`local.states`), colors
    /// from `env`. [`ResolvedState::NONE`] at rest and when no patch applies.
    pub fn state(
        &self,
        slot: StyleSlot,
        height: f32,
        local: &StyleOverride,
        state: InteractionState,
        env: &SlotEnv<'_>,
    ) -> ResolvedState {
        let plain = env.filter.plain;
        let themed = self.tables.states.as_ref().map(|t| t.of(slot, plain));
        let patch = state::patch_for(themed, local, state, plain);
        if patch.is_empty() {
            return ResolvedState::NONE;
        }
        let sides = self.style(slot, env.filter).sides;
        ResolvedState::of(patch, sides, height, env)
    }

    /// `slot` for a component `height` dp tall, colors from `env`, with the
    /// instance's `local` changes applied before the accessibility filter.
    pub fn slot(
        &self,
        slot: StyleSlot,
        height: f32,
        local: &StyleOverride,
        env: &SlotEnv<'_>,
    ) -> ResolvedSlot {
        let filter = env.filter;
        let mut s = self.style(slot, filter);
        if let Some(role) = local.corner {
            s.corner = role;
            s.corner_pressed = None;
        }
        if let Some(level) = local.elevation {
            s.surface.elevation = level;
        }
        if !filter.plain {
            if let Some(role) = local.fill {
                s.surface.fill = role;
            }
            if let Some((role, width)) = local.border {
                s.surface.border = role;
                s.surface.border_width = sane_dp(width, 0.0);
            }
            if let Some(material) = local.material {
                s.surface.material = material;
            }
        }
        if filter.solid && s.surface.material.is_glass() {
            s.surface.material = MaterialKind::Solid;
        }
        let mut radii = env.shape.radii_dir(s.corner, s.sides, height, env.rtl);
        let mut radii_pressed = s
            .corner_pressed
            .map(|r| env.shape.radii_dir(r, s.sides, height, env.rtl));
        if let Some(explicit) = local.radii {
            radii = explicit_radii(explicit, s.sides, env.rtl);
            radii_pressed = None;
        }
        let scheme = env.scheme;
        let fill_role = s.surface.fill;
        let (fill, border_width) = match s.surface.material {
            MaterialKind::Outline => (
                Argb::TRANSPARENT,
                if s.surface.border_width > 0.0 {
                    s.surface.border_width
                } else {
                    1.0
                },
            ),
            _ => (fill_role.color(scheme), s.surface.border_width),
        };
        let border_role = if s.surface.border == BorderRole::Transparent
            && s.surface.material == MaterialKind::Outline
        {
            BorderRole::Outline
        } else {
            s.surface.border
        };
        let border = (border_width > 0.0 && border_role != BorderRole::Transparent)
            .then(|| (border_role.color(scheme), border_width));
        ResolvedSlot {
            radii,
            radii_pressed,
            fill,
            on_fill: fill_role.on_color(scheme),
            border,
            material: s.surface.material,
            elevation: s.surface.elevation,
            fill_policy: s.fill_policy,
            hover_raise: s.hover_raise,
            press_raise: s.press_raise,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ThemeManager;

    #[test]
    fn counts_come_from_the_tables() {
        assert_eq!(SLOT_COUNT, StyleSlot::ALL.len());
        assert_eq!(GROUP_COUNT, SurfaceGroup::ALL.len());
        for (i, slot) in StyleSlot::ALL.iter().enumerate() {
            assert_eq!(slot.index(), i, "{slot:?} is out of order");
        }
        for (i, group) in SurfaceGroup::ALL.iter().enumerate() {
            assert_eq!(group.index(), i, "{group:?} is out of order");
        }
    }

    #[test]
    fn patch_order_is_builtin_then_group_then_slot() {
        let sheet = StyleSheet::material3()
            .with_group(
                SurfaceGroup::Container,
                SurfacePatch::default().with_fill(FillRole::Scrim),
            )
            .with_slot(
                StyleSlot::Surface,
                SlotPatch::default()
                    .with_surface(SurfacePatch::default().with_fill(FillRole::Error)),
            );
        assert_eq!(sheet.style(StyleSlot::Card).surface.fill, FillRole::Scrim);
        assert_eq!(
            sheet.style(StyleSlot::Surface).surface.fill,
            FillRole::Error
        );
        assert_eq!(
            sheet.style(StyleSlot::Dialog).surface.fill,
            FillRole::ContainerHigh
        );
        assert_eq!(
            StyleSheet::material3().style(StyleSlot::Card),
            StyleSlot::Card.builtin()
        );
    }

    #[test]
    fn merged_sheets_keep_both_sides() {
        let a = StyleSheet::material3().with_group(
            SurfaceGroup::Container,
            SurfacePatch::default().with_fill(FillRole::Scrim),
        );
        let b = StyleSheet::material3()
            .with_group(
                SurfaceGroup::Container,
                SurfacePatch::default().with_border_width(3.0),
            )
            .with_group(
                SurfaceGroup::Field,
                SurfacePatch::default().with_elevation(Elevation::Level2),
            );
        let m = a.merged(&b);
        let card = m.style(StyleSlot::Card).surface;
        assert_eq!((card.fill, card.border_width), (FillRole::Scrim, 3.0));
        assert_eq!(
            m.style(StyleSlot::TextField).surface.elevation,
            Elevation::Level2
        );
        assert!(StyleSheet::material3().is_empty() && !m.is_empty());
    }

    #[test]
    fn outline_material_has_no_fill_and_a_border() {
        let theme = ThemeManager::default();
        let sheet = StyleSheet::material3().with_group(
            SurfaceGroup::Container,
            SurfacePatch::default().with_material(MaterialKind::Outline),
        );
        let rs = ResolvedStyle::new(&sheet);
        let env = SlotEnv {
            shape: &theme.tokens().shape,
            scheme: &theme.tokens().color,
            rtl: false,
            filter: StyleFilter::default(),
        };
        let r = rs.slot(StyleSlot::Card, 80.0, &StyleOverride::NONE, &env);
        assert_eq!(r.fill, Argb::TRANSPARENT);
        assert_eq!(r.border.map(|b| b.1), Some(1.0));
    }
}
