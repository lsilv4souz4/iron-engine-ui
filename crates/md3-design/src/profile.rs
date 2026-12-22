//! # Visual profiles
//!
//! A [`VisualProfile`] is a complete look made of seven independent facets:
//! shape, surface, measures, anatomy, motion, material and typography. The
//! library ships four of them and any mixture is a profile too: take each
//! facet from a different profile, or give it values of your own.
//!
//! | Profile | Character |
//! |---|---|
//! | [`VisualProfile::md3_default`] | The built-in look; identical to [`DesignConfig::default`]. |
//! | [`VisualProfile::md3_glass`] | Continuous corners, translucent floating surfaces, taller controls, a flat press highlight. |
//! | [`VisualProfile::md3_crisp`] | Small corners, thin borders, compact controls, quick motion. |
//! | [`VisualProfile::md3_minimal`] | Flat opaque surfaces separated by hairlines, restrained motion. |
//!
//! A profile fills the configuration; every `with_*` builder called after it
//! still applies on top, and so do a [`ThemeOverride`](crate::ThemeOverride)
//! on a subtree and the style of a single instance.
//!
//! ```
//! use md3_design::{DesignConfig, Facet, ProfileKind, ThemeManager, VisualProfile};
//!
//! // The default profile is the default configuration.
//! assert_eq!(
//!     DesignConfig::default().with_profile(&VisualProfile::md3_default()),
//!     DesignConfig::default()
//! );
//!
//! // A mixture: the shape of one, the measures of another.
//! let mixed = VisualProfile::mix()
//!     .with_facet_from(Facet::Shape, &VisualProfile::md3_glass())
//!     .with_facet_from(Facet::Measures, &VisualProfile::md3_crisp());
//! assert_eq!(mixed.kind(), ProfileKind::Custom);
//! assert_eq!(mixed.source(Facet::Shape), ProfileKind::Md3Glass);
//!
//! let theme = ThemeManager::from_config(DesignConfig::default().with_profile(&mixed))?;
//! assert_eq!(theme.config().profile.get(Facet::Measures), ProfileKind::Md3Crisp);
//! # Ok::<(), md3_design::UiMetricsError>(())
//! ```

use crate::app_style::{
    BorderRole, FillRole, GlassKind, MaterialKind, SlotPatch, StyleSheet, StyleSlot, SurfacePatch,
};
use crate::components::ComponentMetrics;
use crate::config::DesignConfig;
use crate::fonts::FontSettings;
use crate::glass::GlassTunings;
use crate::metrics::UiDensity;
use crate::motion::{MotionScheme, MotionSpec};
use crate::shape::{CornerGeometry, ShapeScale};
use crate::tokens::{
    CornerRole, Elevation, ElevationConfig, InteractionEffects, PressEffect, RippleStyle,
    StateLayerOpacity, TextStyle, TypographyScale,
};

/// Which profile a facet came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ProfileKind {
    /// The built-in look.
    #[default]
    Md3Default,
    /// Continuous corners and translucent floating surfaces.
    Md3Glass,
    /// Small corners, thin borders and compact controls.
    Md3Crisp,
    /// Flat opaque surfaces and hairlines.
    Md3Minimal,
    /// Values of the application, or facets of more than one profile.
    Custom,
}

impl ProfileKind {
    /// The four profiles the library ships, in display order.
    pub const FACTORY: [ProfileKind; 4] = [
        Self::Md3Default,
        Self::Md3Glass,
        Self::Md3Crisp,
        Self::Md3Minimal,
    ];

    /// Stable name: `MD3Default`, `MD3Glass`, `MD3Crisp`, `MD3Minimal` or
    /// `Custom`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Md3Default => "MD3Default",
            Self::Md3Glass => "MD3Glass",
            Self::Md3Crisp => "MD3Crisp",
            Self::Md3Minimal => "MD3Minimal",
            Self::Custom => "Custom",
        }
    }

    /// The kind with this [`name`](Self::name), compared without case.
    pub fn from_name(name: &str) -> Option<Self> {
        [
            Self::Md3Default,
            Self::Md3Glass,
            Self::Md3Crisp,
            Self::Md3Minimal,
            Self::Custom,
        ]
        .into_iter()
        .find(|kind| kind.name().eq_ignore_ascii_case(name))
    }

    /// The factory profile of this kind; `None` for [`Self::Custom`].
    pub fn profile(self) -> Option<VisualProfile> {
        match self {
            Self::Md3Default => Some(VisualProfile::md3_default()),
            Self::Md3Glass => Some(VisualProfile::md3_glass()),
            Self::Md3Crisp => Some(VisualProfile::md3_crisp()),
            Self::Md3Minimal => Some(VisualProfile::md3_minimal()),
            Self::Custom => None,
        }
    }
}

/// One of the seven independent parts of a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Facet {
    /// Corner family and radii.
    Shape,
    /// Fill, border, material and elevation of every component part.
    Surface,
    /// Component sizes and density.
    Measures,
    /// Internal arrangement of the components.
    Anatomy,
    /// Springs, durations, press effect and state layers.
    Motion,
    /// Glass tuning, glass amount and scroll edges.
    Material,
    /// Type scale and font settings.
    Typography,
}

impl Facet {
    /// Every facet, in display order.
    pub const ALL: [Facet; 7] = [
        Self::Shape,
        Self::Surface,
        Self::Measures,
        Self::Anatomy,
        Self::Motion,
        Self::Material,
        Self::Typography,
    ];

    /// Stable lowercase name: `shape`, `surface`, `measures`, `anatomy`,
    /// `motion`, `material` or `typography`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Shape => "shape",
            Self::Surface => "surface",
            Self::Measures => "measures",
            Self::Anatomy => "anatomy",
            Self::Motion => "motion",
            Self::Material => "material",
            Self::Typography => "typography",
        }
    }

    /// The facet with this [`name`](Self::name), compared without case.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|facet| facet.name().eq_ignore_ascii_case(name))
    }

    const fn index(self) -> usize {
        self as usize
    }
}

/// The profile each facet of a configuration started from. A `with_*`
/// builder called after [`DesignConfig::with_profile`] changes values, not
/// this record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ProfileSources([ProfileKind; 7]);

impl ProfileSources {
    /// Every facet from `kind`.
    pub const fn all(kind: ProfileKind) -> Self {
        Self([kind; 7])
    }

    /// Where `facet` came from.
    pub fn get(&self, facet: Facet) -> ProfileKind {
        self.0
            .get(facet.index())
            .copied()
            .unwrap_or(ProfileKind::Custom)
    }

    /// Records where `facet` came from.
    pub fn set(&mut self, facet: Facet, kind: ProfileKind) {
        if let Some(slot) = self.0.get_mut(facet.index()) {
            *slot = kind;
        }
    }

    /// The one profile every facet came from, or [`ProfileKind::Custom`].
    pub fn kind(&self) -> ProfileKind {
        let first = self.get(Facet::Shape);
        if self.0.iter().all(|kind| *kind == first) {
            first
        } else {
            ProfileKind::Custom
        }
    }
}

/// Where the label of a text field sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FieldLabelMode {
    /// Inside the empty field; it moves to the top edge once the field has
    /// focus or content.
    #[default]
    Floating,
    /// Always above the field, outside its container.
    Above,
}

/// How a text field shows that it has focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FocusEdge {
    /// The whole outline (or the active indicator of a filled field)
    /// thickens and takes the accent color.
    #[default]
    Outline,
    /// The outline stays as it is and an accent line is drawn along the
    /// bottom edge.
    BottomLine,
}

/// What the thumb of a switch does between off and on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SwitchThumb {
    /// Smaller when off, larger when on and while pressed.
    #[default]
    Grows,
    /// One size in every state.
    Fixed,
}

/// What the handle of a slider or a switch, or the indicator of a navigation
/// bar, is while it is held or on its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HeldHandle {
    /// The same shape as at rest.
    #[default]
    Solid,
    /// A clear lens that bends what is under it.
    Lens,
}

/// Internal arrangement of the components: the choices a profile makes
/// about structure, where sizes and colors are not enough.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ComponentAnatomy {
    /// Where the label of a text field sits.
    pub field_label: FieldLabelMode,
    /// How a text field shows that it has focus.
    pub field_focus: FocusEdge,
    /// What the thumb of a switch does between off and on.
    pub switch_thumb: SwitchThumb,
    /// What a handle turns into while it is held.
    pub held_handle: HeldHandle,
}

/// Shape facet: corner family and radii.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeFacet {
    /// Corner family of every surface that does not override it.
    pub family: CornerGeometry,
    /// Radii of the corner scale, in dp.
    pub scale: ShapeScale,
}

/// Surface facet: the slot table and the elevation levels.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceFacet {
    /// Fill, border, material, elevation and corner role of every slot.
    pub style: StyleSheet,
    /// Height and shadow strength of the elevation levels.
    pub elevation: ElevationConfig,
}

/// Measures facet: component sizes and density.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeasuresFacet {
    /// Component sizes at standard density.
    pub components: ComponentMetrics,
    /// Row and padding density.
    pub density: UiDensity,
}

/// Motion facet: springs, durations, press effect and state layers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionFacet {
    /// Spring scheme.
    pub scheme: MotionScheme,
    /// Duration and easing tokens, duration scale and tuned springs.
    pub spec: MotionSpec,
    /// State layer switch and press effect.
    pub interaction: InteractionEffects,
    /// State-layer opacities.
    pub state_layers: StateLayerOpacity,
}

/// Material facet: glass tuning, glass amount and scroll edges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialFacet {
    /// Adjustments of the glass presets.
    pub glass: GlassTunings,
    /// How much glass the app shows, 0 (opaque) to 1.
    pub glass_intensity: f32,
    /// Depth of the band at the edges of scrolling areas, in dp.
    pub scroll_edges: f32,
}

/// Typography facet: type scale and font settings.
#[derive(Debug, Clone, PartialEq)]
pub struct TypographyFacet {
    /// Type scale.
    pub scale: TypographyScale,
    /// Text family, base weight and optical sizing.
    pub font: FontSettings,
}

/// A complete look: seven facets and the record of where each came from.
#[derive(Debug, Clone, PartialEq)]
pub struct VisualProfile {
    sources: ProfileSources,
    /// Corner family and radii.
    pub shape: ShapeFacet,
    /// Slot table and elevation.
    pub surface: SurfaceFacet,
    /// Component sizes and density.
    pub measures: MeasuresFacet,
    /// Internal arrangement of the components.
    pub anatomy: ComponentAnatomy,
    /// Springs, durations, press effect and state layers.
    pub motion: MotionFacet,
    /// Glass tuning, glass amount and scroll edges.
    pub material: MaterialFacet,
    /// Type scale and font settings.
    pub typography: TypographyFacet,
}

impl Default for VisualProfile {
    fn default() -> Self {
        Self::md3_default()
    }
}

fn surface(patch: SurfacePatch) -> SlotPatch {
    SlotPatch::default().with_surface(patch)
}

fn corner(role: CornerRole) -> SlotPatch {
    SlotPatch::default().with_corner(role)
}

fn bordered(fill: FillRole) -> SurfacePatch {
    SurfacePatch::default()
        .with_fill(fill)
        .with_border(BorderRole::OutlineVariant, 1.0)
        .with_elevation(Elevation::Level0)
}

fn weights(mut scale: TypographyScale, title: u16, label: u16) -> TypographyScale {
    for style in [
        &mut scale.headline_large,
        &mut scale.headline_medium,
        &mut scale.headline_small,
        &mut scale.title_large,
        &mut scale.title_medium,
        &mut scale.title_small,
    ] {
        style.font_weight = title;
    }
    for style in [
        &mut scale.label_large,
        &mut scale.label_medium,
        &mut scale.label_small,
    ] {
        style.font_weight = label;
    }
    scale
}

impl VisualProfile {
    /// The built-in look: what [`DesignConfig::default`] holds.
    pub fn md3_default() -> Self {
        Self::of_config(&DesignConfig::default(), ProfileKind::Md3Default)
    }

    /// Continuous corners, translucent floating surfaces, taller controls
    /// and a flat press highlight.
    pub fn md3_glass() -> Self {
        let mut profile = Self::md3_default();
        profile.sources = ProfileSources::all(ProfileKind::Md3Glass);

        profile.shape = ShapeFacet {
            family: CornerGeometry::Continuous,
            scale: ShapeScale::MATERIAL3
                .with_corner(CornerRole::Minimal, 4.0)
                .with_corner(CornerRole::ExtraSmall, 8.0)
                .with_corner(CornerRole::Small, 10.0)
                .with_corner(CornerRole::Medium, 14.0)
                .with_corner(CornerRole::Large, 18.0)
                .with_corner(CornerRole::LargeIncreased, 22.0)
                .with_corner(CornerRole::ExtraLarge, 28.0)
                .with_corner(CornerRole::ExtraLargeIncreased, 34.0)
                .with_corner(CornerRole::ExtraExtraLarge, 44.0),
        };

        let glass = SurfacePatch::default()
            .with_material(MaterialKind::Glass(GlassKind::Regular))
            .with_border(BorderRole::Transparent, 0.0);
        let mut style = StyleSheet::material3()
            .with_slot(StyleSlot::Card, bordered_none(FillRole::ContainerLow))
            .with_slot(
                StyleSlot::TextField,
                surface(
                    SurfacePatch::default()
                        .with_fill(FillRole::ContainerHighest)
                        .with_border(BorderRole::Transparent, 0.0),
                )
                .with_corner(CornerRole::Medium),
            )
            .with_slot(
                StyleSlot::TextFieldFilled,
                corner(CornerRole::Medium).with_sides(crate::shape::CornerSides::All),
            )
            .with_slot(StyleSlot::Select, corner(CornerRole::Medium))
            .with_slot(StyleSlot::Checkbox, corner(CornerRole::Full))
            .with_slot(StyleSlot::Chip, corner(CornerRole::Full))
            .with_slot(StyleSlot::ToggleButton, corner(CornerRole::Full))
            .with_slot(StyleSlot::NavigationIndicator, corner(CornerRole::Full));
        for slot in [
            StyleSlot::Menu,
            StyleSlot::Popover,
            StyleSlot::Autocomplete,
            StyleSlot::SelectList,
            StyleSlot::Dialog,
            StyleSlot::DatePicker,
            StyleSlot::TimePicker,
            StyleSlot::Sheet,
            StyleSlot::AppBar,
            StyleSlot::NavigationBar,
            StyleSlot::FloatingToolbar,
        ] {
            style = style.with_slot(slot, surface(glass));
        }
        for slot in [
            StyleSlot::Menu,
            StyleSlot::Autocomplete,
            StyleSlot::SelectList,
        ] {
            style = style.with_slot(slot, corner(CornerRole::Large));
        }
        profile.surface = SurfaceFacet {
            style,
            elevation: ElevationConfig::MATERIAL3.with_shadow_strength(0.6),
        };

        profile.measures.components = ComponentMetrics::GLASS;

        profile.anatomy = ComponentAnatomy {
            field_label: FieldLabelMode::Above,
            field_focus: FocusEdge::Outline,
            switch_thumb: SwitchThumb::Fixed,
            held_handle: HeldHandle::Lens,
        };

        profile.motion.interaction = InteractionEffects::DEFAULT.with_ripple(
            RippleStyle::DEFAULT
                .with_effect(PressEffect::Highlight)
                .with_durations(0.08, 0.22),
        );
        profile.motion.state_layers = StateLayerOpacity {
            hover: 0.06,
            ..StateLayerOpacity::DEFAULT
        };

        profile.material.scroll_edges = 12.0;

        let mut scale = weights(TypographyScale::default(), 600, 600);
        scale.body_large = TextStyle::new(17.0, 22.0, 400, 0.0);
        scale.body_medium = TextStyle::new(15.0, 20.0, 400, 0.0);
        scale.body_small = TextStyle::new(13.0, 18.0, 400, 0.0);
        scale.label_large = TextStyle::new(15.0, 20.0, 600, 0.0);
        scale.title_medium = TextStyle::new(17.0, 22.0, 600, 0.0);
        scale.title_small = TextStyle::new(15.0, 20.0, 600, 0.0);
        scale.headline_large.font_weight = 700;
        scale.headline_medium.font_weight = 700;
        scale.headline_small.font_weight = 700;
        profile.typography.scale = scale;
        profile
    }

    /// Small corners, thin borders, compact controls and quick motion.
    pub fn md3_crisp() -> Self {
        let mut profile = Self::md3_default();
        profile.sources = ProfileSources::all(ProfileKind::Md3Crisp);

        profile.shape = ShapeFacet {
            family: CornerGeometry::Circular,
            scale: ShapeScale::MATERIAL3
                .with_corner(CornerRole::Minimal, 3.0)
                .with_corner(CornerRole::ExtraSmall, 4.0)
                .with_corner(CornerRole::Small, 4.0)
                .with_corner(CornerRole::Medium, 6.0)
                .with_corner(CornerRole::Large, 8.0)
                .with_corner(CornerRole::LargeIncreased, 8.0)
                .with_corner(CornerRole::ExtraLarge, 8.0)
                .with_corner(CornerRole::ExtraLargeIncreased, 12.0)
                .with_corner(CornerRole::ExtraExtraLarge, 16.0),
        };

        let mut style = StyleSheet::material3()
            .with_slot(StyleSlot::Card, surface(bordered(FillRole::ContainerLow)))
            .with_slot(StyleSlot::Menu, corner(CornerRole::Large))
            .with_slot(
                StyleSlot::Dialog,
                surface(SurfacePatch::default().with_border(BorderRole::OutlineVariant, 1.0)),
            )
            .with_slot(
                StyleSlot::Popover,
                surface(SurfacePatch::default().with_border(BorderRole::OutlineVariant, 1.0)),
            )
            .with_slot(
                StyleSlot::Tooltip,
                surface(
                    SurfacePatch::default()
                        .with_fill(FillRole::ContainerHighest)
                        .with_border(BorderRole::OutlineVariant, 1.0),
                ),
            )
            .with_slot(
                StyleSlot::TextField,
                surface(
                    SurfacePatch::default()
                        .with_fill(FillRole::ContainerLowest)
                        .with_border(BorderRole::OutlineVariant, 1.0),
                ),
            )
            .with_slot(StyleSlot::Fab, corner(CornerRole::Large))
            .with_slot(StyleSlot::FabLarge, corner(CornerRole::Large))
            .with_slot(StyleSlot::FloatingToolbar, corner(CornerRole::Large));
        for slot in [
            StyleSlot::Button,
            StyleSlot::IconButton,
            StyleSlot::ToggleButton,
            StyleSlot::ButtonGroup,
            StyleSlot::SegmentedButton,
            StyleSlot::SplitButton,
            StyleSlot::Chip,
            StyleSlot::Checkbox,
            StyleSlot::SearchBar,
            StyleSlot::NavigationIndicator,
            StyleSlot::NavigationItem,
            StyleSlot::ToolbarItem,
            StyleSlot::PageButton,
            StyleSlot::DateCell,
            StyleSlot::ListRow,
        ] {
            style = style.with_slot(slot, corner(CornerRole::ExtraSmall));
        }
        profile.surface = SurfaceFacet {
            style,
            elevation: ElevationConfig::MATERIAL3.with_shadow_strength(0.8),
        };

        profile.measures.components = ComponentMetrics::CRISP;

        profile.anatomy = ComponentAnatomy {
            field_label: FieldLabelMode::Above,
            field_focus: FocusEdge::BottomLine,
            switch_thumb: SwitchThumb::Fixed,
            held_handle: HeldHandle::Solid,
        };

        profile.motion.spec = MotionSpec::MATERIAL3.with_duration_scale(0.8);
        profile.motion.interaction = InteractionEffects::DEFAULT.with_ripple(
            RippleStyle::DEFAULT
                .with_effect(PressEffect::Highlight)
                .with_durations(0.05, 0.12),
        );
        profile.motion.state_layers = StateLayerOpacity {
            hover: 0.06,
            ..StateLayerOpacity::DEFAULT
        };

        let mut scale = weights(TypographyScale::default(), 600, 600);
        scale.body_large = TextStyle::new(16.0, 22.0, 400, 0.0);
        scale.body_medium = TextStyle::new(14.0, 20.0, 400, 0.0);
        scale.body_small = TextStyle::new(12.0, 16.0, 400, 0.0);
        scale.label_large = TextStyle::new(14.0, 20.0, 600, 0.0);
        scale.label_medium = TextStyle::new(12.0, 16.0, 600, 0.0);
        scale.title_large = TextStyle::new(20.0, 28.0, 600, 0.0);
        scale.title_medium = TextStyle::new(16.0, 22.0, 600, 0.0);
        scale.title_small = TextStyle::new(14.0, 20.0, 600, 0.0);
        profile.typography.scale = scale;
        profile
    }

    /// Flat opaque surfaces separated by hairlines, restrained motion.
    pub fn md3_minimal() -> Self {
        let mut profile = Self::md3_default();
        profile.sources = ProfileSources::all(ProfileKind::Md3Minimal);

        profile.shape = ShapeFacet {
            family: CornerGeometry::Circular,
            scale: ShapeScale::MATERIAL3
                .with_corner(CornerRole::Minimal, 3.0)
                .with_corner(CornerRole::ExtraSmall, 6.0)
                .with_corner(CornerRole::Small, 6.0)
                .with_corner(CornerRole::Medium, 8.0)
                .with_corner(CornerRole::Large, 10.0)
                .with_corner(CornerRole::LargeIncreased, 12.0)
                .with_corner(CornerRole::ExtraLarge, 12.0)
                .with_corner(CornerRole::ExtraLargeIncreased, 16.0)
                .with_corner(CornerRole::ExtraExtraLarge, 20.0),
        };

        let mut style = StyleSheet::material3();
        for slot in [
            StyleSlot::Card,
            StyleSlot::Menu,
            StyleSlot::Popover,
            StyleSlot::Autocomplete,
            StyleSlot::Dialog,
            StyleSlot::DatePicker,
            StyleSlot::TimePicker,
            StyleSlot::Sheet,
            StyleSlot::Window,
        ] {
            style = style.with_slot(slot, surface(bordered(FillRole::Surface)));
        }
        for slot in [StyleSlot::AppBar, StyleSlot::CardFilled] {
            style = style.with_slot(
                slot,
                surface(
                    SurfacePatch::default()
                        .with_fill(FillRole::Surface)
                        .with_elevation(Elevation::Level0),
                ),
            );
        }
        for slot in [StyleSlot::Fab, StyleSlot::FabLarge] {
            style = style.with_slot(
                slot,
                surface(SurfacePatch::default().with_elevation(Elevation::Level1)),
            );
        }
        for slot in [
            StyleSlot::Button,
            StyleSlot::IconButton,
            StyleSlot::ToggleButton,
            StyleSlot::ButtonGroup,
            StyleSlot::SegmentedButton,
            StyleSlot::SplitButton,
            StyleSlot::SearchBar,
            StyleSlot::NavigationIndicator,
            StyleSlot::NavigationItem,
            StyleSlot::ToolbarItem,
            StyleSlot::PageButton,
        ] {
            style = style.with_slot(slot, corner(CornerRole::Small));
        }
        style = style.with_slot(StyleSlot::Checkbox, corner(CornerRole::ExtraSmall));
        profile.surface = SurfaceFacet {
            style,
            elevation: ElevationConfig::MATERIAL3.with_shadow_strength(0.5),
        };

        profile.measures.components = ComponentMetrics::MINIMAL;

        profile.anatomy = ComponentAnatomy {
            field_label: FieldLabelMode::Above,
            field_focus: FocusEdge::Outline,
            switch_thumb: SwitchThumb::Fixed,
            held_handle: HeldHandle::Solid,
        };

        profile.motion.spec = MotionSpec::MATERIAL3.with_duration_scale(0.7);
        profile.motion.interaction = InteractionEffects::DEFAULT.with_ripple(
            RippleStyle::DEFAULT
                .with_effect(PressEffect::Highlight)
                .with_durations(0.04, 0.10),
        );
        profile.motion.state_layers = StateLayerOpacity {
            hover: 0.05,
            press: 0.08,
            ..StateLayerOpacity::DEFAULT
        };

        profile.material.glass_intensity = 0.0;

        profile.typography.scale = weights(TypographyScale::default(), 600, 500);
        profile
    }

    /// The start of a mixture: the built-in look, to which
    /// [`with_facet_from`](Self::with_facet_from) and the `with_*` setters
    /// give facets of other profiles or values of the application.
    pub fn mix() -> Self {
        Self::md3_default()
    }

    /// The facets `config` holds, each recorded as coming from `kind`.
    pub fn of_config(config: &DesignConfig, kind: ProfileKind) -> Self {
        Self {
            sources: ProfileSources::all(kind),
            shape: ShapeFacet {
                family: config.shape_family,
                scale: config.shape_scale,
            },
            surface: SurfaceFacet {
                style: config.style.clone(),
                elevation: config.elevation,
            },
            measures: MeasuresFacet {
                components: config.components,
                density: config.density,
            },
            anatomy: config.anatomy,
            motion: MotionFacet {
                scheme: config.motion,
                spec: config.motion_spec,
                interaction: config.interaction,
                state_layers: config.state_layers,
            },
            material: MaterialFacet {
                glass: config.glass,
                glass_intensity: config.glass_intensity,
                scroll_edges: config.scroll_edges,
            },
            typography: TypographyFacet {
                scale: config.typography,
                font: config.font.clone(),
            },
        }
    }

    /// The facets `config` holds now, with the record it keeps of where each
    /// started.
    pub fn from_config(config: &DesignConfig) -> Self {
        let mut profile = Self::of_config(config, ProfileKind::Custom);
        profile.sources = config.profile;
        profile
    }

    /// The one profile every facet came from, or [`ProfileKind::Custom`].
    pub fn kind(&self) -> ProfileKind {
        self.sources.kind()
    }

    /// Where `facet` came from.
    pub fn source(&self, facet: Facet) -> ProfileKind {
        self.sources.get(facet)
    }

    /// Where every facet came from.
    pub fn sources(&self) -> ProfileSources {
        self.sources
    }

    /// This profile with `facet` taken from `other`.
    #[must_use]
    pub fn with_facet_from(mut self, facet: Facet, other: &VisualProfile) -> Self {
        match facet {
            Facet::Shape => self.shape = other.shape,
            Facet::Surface => self.surface = other.surface.clone(),
            Facet::Measures => self.measures = other.measures,
            Facet::Anatomy => self.anatomy = other.anatomy,
            Facet::Motion => self.motion = other.motion,
            Facet::Material => self.material = other.material,
            Facet::Typography => self.typography = other.typography.clone(),
        }
        self.sources.set(facet, other.source(facet));
        self
    }

    /// This profile with a shape of the application.
    #[must_use]
    pub fn with_shape(mut self, shape: ShapeFacet) -> Self {
        self.shape = shape;
        self.sources.set(Facet::Shape, ProfileKind::Custom);
        self
    }

    /// This profile with a surface table of the application.
    #[must_use]
    pub fn with_surface(mut self, surface: SurfaceFacet) -> Self {
        self.surface = surface;
        self.sources.set(Facet::Surface, ProfileKind::Custom);
        self
    }

    /// This profile with measures of the application.
    #[must_use]
    pub fn with_measures(mut self, measures: MeasuresFacet) -> Self {
        self.measures = measures;
        self.sources.set(Facet::Measures, ProfileKind::Custom);
        self
    }

    /// This profile with an anatomy of the application.
    #[must_use]
    pub fn with_anatomy(mut self, anatomy: ComponentAnatomy) -> Self {
        self.anatomy = anatomy;
        self.sources.set(Facet::Anatomy, ProfileKind::Custom);
        self
    }

    /// This profile with a motion of the application.
    #[must_use]
    pub fn with_motion(mut self, motion: MotionFacet) -> Self {
        self.motion = motion;
        self.sources.set(Facet::Motion, ProfileKind::Custom);
        self
    }

    /// This profile with a material of the application.
    #[must_use]
    pub fn with_material(mut self, material: MaterialFacet) -> Self {
        self.material = material;
        self.sources.set(Facet::Material, ProfileKind::Custom);
        self
    }

    /// This profile with a typography of the application.
    #[must_use]
    pub fn with_typography(mut self, typography: TypographyFacet) -> Self {
        self.typography = typography;
        self.sources.set(Facet::Typography, ProfileKind::Custom);
        self
    }

    /// `config` with every facet of this profile. Colors, text scale,
    /// accessibility requests and application tokens are not part of a
    /// profile and stay as they are.
    #[must_use]
    pub fn apply(&self, mut config: DesignConfig) -> DesignConfig {
        config.shape_family = self.shape.family;
        config.shape_scale = self.shape.scale;
        config.style = self.surface.style.clone();
        config.elevation = self.surface.elevation;
        config.components = self.measures.components;
        config.density = self.measures.density;
        config.anatomy = self.anatomy;
        config.motion = self.motion.scheme;
        config.motion_spec = self.motion.spec;
        config.interaction = self.motion.interaction;
        config.state_layers = self.motion.state_layers;
        config.glass = self.material.glass;
        config.glass_intensity = self.material.glass_intensity;
        config.scroll_edges = self.material.scroll_edges;
        config.typography = self.typography.scale;
        config.font = self.typography.font.clone();
        config.profile = self.sources;
        config.sanitized()
    }
}

fn bordered_none(fill: FillRole) -> SlotPatch {
    surface(
        SurfacePatch::default()
            .with_fill(fill)
            .with_elevation(Elevation::Level0),
    )
    .with_corner(CornerRole::Large)
}

#[cfg(test)]
#[allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::theme::ThemeManager;

    #[test]
    fn the_default_profile_is_the_default_configuration() {
        let profile = VisualProfile::md3_default();
        assert_eq!(profile.kind(), ProfileKind::Md3Default);
        assert_eq!(
            DesignConfig::default().with_profile(&profile),
            DesignConfig::default()
        );
        assert_eq!(VisualProfile::mix(), profile);
    }

    #[test]
    fn a_profile_round_trips_through_a_configuration() {
        for kind in ProfileKind::FACTORY {
            let profile = kind.profile().unwrap();
            assert_eq!(profile.kind(), kind);
            let config = DesignConfig::default().with_profile(&profile);
            assert_eq!(VisualProfile::from_config(&config), profile, "{kind:?}");
            assert_eq!(ProfileKind::from_name(kind.name()), Some(kind));
            let theme = ThemeManager::from_config(config.clone()).unwrap();
            assert_eq!(theme.config(), &config, "{kind:?}");
        }
    }

    #[test]
    fn factory_profiles_differ_from_each_other() {
        let all: Vec<_> = ProfileKind::FACTORY
            .iter()
            .map(|k| k.profile().unwrap())
            .collect();
        for (i, a) in all.iter().enumerate() {
            for b in all.iter().skip(i + 1) {
                assert_ne!(a.shape, b.shape);
                assert_ne!(a.surface, b.surface);
                assert_ne!(a.measures, b.measures);
                assert_ne!(a.motion, b.motion);
            }
        }
    }

    #[test]
    fn a_mixture_takes_each_facet_from_where_it_was_asked() {
        let glass = VisualProfile::md3_glass();
        let crisp = VisualProfile::md3_crisp();
        let mixed = VisualProfile::mix()
            .with_facet_from(Facet::Shape, &glass)
            .with_facet_from(Facet::Measures, &crisp);
        assert_eq!(mixed.kind(), ProfileKind::Custom);
        assert_eq!(mixed.shape, glass.shape);
        assert_eq!(mixed.measures, crisp.measures);
        assert_eq!(mixed.motion, VisualProfile::md3_default().motion);
        assert_eq!(mixed.source(Facet::Shape), ProfileKind::Md3Glass);
        assert_eq!(mixed.source(Facet::Measures), ProfileKind::Md3Crisp);
        assert_eq!(mixed.source(Facet::Motion), ProfileKind::Md3Default);

        // Every facet from one profile is that profile again.
        let mut whole = VisualProfile::mix();
        for facet in Facet::ALL {
            whole = whole.with_facet_from(facet, &glass);
        }
        assert_eq!(whole, glass);
    }

    #[test]
    fn builders_called_after_a_profile_still_apply() {
        let config = DesignConfig::default()
            .with_profile(&VisualProfile::md3_crisp())
            .with_corner(CornerRole::Medium, 20.0)
            .with_density(UiDensity::Comfortable);
        assert_eq!(config.shape_scale.corner(CornerRole::Medium), Some(20.0));
        assert_eq!(config.density, UiDensity::Comfortable);
        assert_eq!(config.profile.kind(), ProfileKind::Md3Crisp);
        assert_eq!(config.components.control.button_height, 32.0);
    }

    #[test]
    fn a_profile_keeps_colors_and_accessibility_requests() {
        let seed = crate::color::Argb::from_rgb(0x00, 0x6A, 0x60);
        let base = DesignConfig::default()
            .with_seed(seed)
            .with_dark(true)
            .with_text_scale(1.3)
            .with_reduced_motion(true);
        let config = base.with_profile(&VisualProfile::md3_minimal());
        assert_eq!(config.seed, seed);
        assert!(config.dark && config.reduced_motion);
        assert_eq!(config.text_scale, 1.3);
    }

    #[test]
    fn names_are_stable() {
        assert_eq!(ProfileKind::Md3Glass.name(), "MD3Glass");
        assert_eq!(
            ProfileKind::from_name("md3crisp"),
            Some(ProfileKind::Md3Crisp)
        );
        assert_eq!(Facet::from_name("Anatomy"), Some(Facet::Anatomy));
        assert_eq!(ProfileKind::from_name("other"), None);
    }
}
