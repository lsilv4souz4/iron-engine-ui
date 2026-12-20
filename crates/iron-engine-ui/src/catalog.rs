//! Component catalog by platform.
//!
//! Every public `Md3*` component is registered here with its category, the
//! platform it targets and the window size classes that have a variant of
//! their own. The gallery, the documentation table
//! and the size-class test
//! matrix read this list. It is static data: no allocation, no runtime cost.

use iron_engine_core::css::WindowSizeClass;

/// Platform a component is designed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    /// Pointer and keyboard first (menu bar, docking, internal windows…).
    Desktop,
    /// Touch first (bottom sheet, navigation bar, FAB…).
    Mobile,
    /// Works on both (buttons, fields, lists, dialogs, charts…).
    Both,
}

impl Platform {
    /// Every platform, in display order.
    pub const ALL: [Platform; 3] = [Platform::Desktop, Platform::Mobile, Platform::Both];

    /// Display name (pt-BR): "Desktop", "Mobile", "Ambos".
    pub fn label(self) -> &'static str {
        match self {
            Platform::Desktop => "Desktop",
            Platform::Mobile => "Mobile",
            Platform::Both => "Ambos",
        }
    }

    /// `true` when a component of this platform belongs on `target`
    /// (`Both` matches every target).
    pub fn runs_on(self, target: Platform) -> bool {
        self == Platform::Both || target == Platform::Both || self == target
    }
}

/// Catalog category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    /// Buttons, FABs, icon buttons, split buttons.
    Actions,
    /// Text, number, password, mask and OTP fields; sliders; editors.
    Inputs,
    /// Checkbox, radio, switch, chips, segmented buttons, rating.
    Selection,
    /// Bars, rails, drawers, tabs, breadcrumb, pagination, steppers.
    Navigation,
    /// Menus, menu bar, context menus, command palette.
    Menus,
    /// Dialogs, sheets, popovers, tooltips, snackbars, alerts, notifications.
    Overlays,
    /// Cards, panels, accordion, split pane, toolbars, surfaces.
    Containment,
    /// Lists, data grid, tree, tree grid, virtual lists, timeline.
    Data,
    /// Images, avatars, carousel, badges, icons.
    Media,
    /// Progress, loading, skeleton, meters.
    Feedback,
    /// Date, time, date range and color pickers.
    Pickers,
    /// Docking workspace, tab groups, internal windows.
    Docking,
    /// Charts (crate `md3-charts`).
    Charts,
    /// Text display and rich text.
    Text,
}

impl Category {
    /// Display name.
    pub fn label(self) -> &'static str {
        match self {
            Category::Actions => "Actions",
            Category::Inputs => "Inputs",
            Category::Selection => "Selection",
            Category::Navigation => "Navigation",
            Category::Menus => "Menus",
            Category::Overlays => "Overlays",
            Category::Containment => "Containers",
            Category::Data => "Data",
            Category::Media => "Media",
            Category::Feedback => "Progress",
            Category::Pickers => "Pickers",
            Category::Docking => "Docking",
            Category::Charts => "Charts",
            Category::Text => "Text",
        }
    }
}

/// One catalog entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComponentInfo {
    /// Public type name (`"Md3Button"`).
    pub name: &'static str,
    /// Catalog category.
    pub category: Category,
    /// Target platform.
    pub platform: Platform,
    /// Size classes with a variant of their own (empty: one layout for all).
    /// `Md3AdaptiveScaffold`, for instance, lists Compact (bottom bar),
    /// Medium (rail) and Expanded (drawer).
    pub adaptive: &'static [WindowSizeClass],
    /// Cargo feature of `iron-engine-ui` that exports the component (`None`:
    /// always available). One of `charts`, `scene3d`, `webview`, `security`,
    /// `components-data` or `components-media`.
    pub feature: Option<&'static str>,
}

impl ComponentInfo {
    const fn new(
        name: &'static str,
        category: Category,
        platform: Platform,
        adaptive: &'static [WindowSizeClass],
    ) -> Self {
        Self {
            name,
            category,
            platform,
            adaptive,
            feature: None,
        }
    }

    /// The same entry, exported only with Cargo feature `feature`.
    const fn gated(mut self, feature: &'static str) -> Self {
        self.feature = Some(feature);
        self
    }

    /// `true` when this build exports the component: it has no feature, or
    /// the feature is on.
    pub fn is_available(&self) -> bool {
        match self.feature {
            None => true,
            Some("charts") => cfg!(feature = "charts"),
            Some("scene3d") => cfg!(feature = "scene3d"),
            Some("webview") => cfg!(feature = "webview"),
            Some("security") => cfg!(feature = "security"),
            Some("components-data") => cfg!(feature = "components-data"),
            Some("components-media") => cfg!(feature = "components-media"),
            Some(_) => false,
        }
    }

    /// Module of the facade that exports the component: `prelude` for the
    /// ones of the widget kit (also under `widgets` and its submodules), and
    /// `charts`, `scene3d`, `webview` or `security` for the optional crates.
    pub fn module(&self) -> &'static str {
        match self.feature {
            Some(f @ ("charts" | "scene3d" | "webview" | "security")) => f,
            _ => "prelude",
        }
    }

    /// `true` when the component picks a variant by window size class.
    pub fn is_adaptive(&self) -> bool {
        !self.adaptive.is_empty()
    }
}

/// Every registered component, sorted by name.
pub fn components() -> &'static [ComponentInfo] {
    COMPONENTS
}

/// Looks a component up by type name.
pub fn find(name: &str) -> Option<&'static ComponentInfo> {
    COMPONENTS.iter().find(|c| c.name == name)
}

/// Components whose platform is exactly `platform`.
pub fn by_platform(platform: Platform) -> impl Iterator<Item = &'static ComponentInfo> {
    COMPONENTS.iter().filter(move |c| c.platform == platform)
}

/// Number of components whose platform is exactly `platform`.
pub fn count(platform: Platform) -> usize {
    by_platform(platform).count()
}

use Category as C;
use Platform as P;
use WindowSizeClass as W;

/// Size classes of components with a compact (mobile) and an expanded
/// (desktop) variant.
const NAV3: &[WindowSizeClass] = &[W::Compact, W::Medium, W::Expanded];

// Not components: none (`Md3Inspector`, the `devtools` overlay, is a tool and
// stays out). Every public `Md3*` widget of `iron-components`, `md3-charts`,
// `iron-scene3d` and `iron-webview` is here; the ones behind a Cargo feature
// say which (`gated`). `tests/facade_exports.rs` uses every name through the
// facade, feature by feature.
const COMPONENTS: &[ComponentInfo] = &[
    ComponentInfo::new("Md3Accordion", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3AdaptiveScaffold", C::Navigation, P::Both, NAV3),
    ComponentInfo::new("Md3Animated", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3Attachment", C::Media, P::Both, &[]),
    ComponentInfo::new("Md3Autocomplete", C::Inputs, P::Both, &[]),
    ComponentInfo::new("Md3Avatar", C::Media, P::Both, &[]),
    ComponentInfo::new("Md3AvatarGroup", C::Media, P::Both, &[]),
    ComponentInfo::new("Md3Badge", C::Media, P::Both, &[]),
    ComponentInfo::new("Md3BadgedBox", C::Media, P::Both, &[]),
    ComponentInfo::new("Md3BezierEditor", C::Inputs, P::Both, &[]),
    ComponentInfo::new("Md3BlockUi", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3BottomSheet", C::Overlays, P::Mobile, &[]),
    ComponentInfo::new("Md3Breadcrumb", C::Navigation, P::Both, &[]),
    ComponentInfo::new("Md3Button", C::Actions, P::Both, &[]),
    ComponentInfo::new("Md3ButtonGroup", C::Actions, P::Both, &[]),
    ComponentInfo::new("Md3Card", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3Carousel", C::Media, P::Both, &[]).gated("components-media"),
    ComponentInfo::new("Md3Chart", C::Charts, P::Both, &[]).gated("charts"),
    ComponentInfo::new("Md3ChatBubble", C::Data, P::Both, &[]),
    ComponentInfo::new("Md3ChatMarker", C::Data, P::Both, &[]),
    ComponentInfo::new("Md3ChatMessage", C::Data, P::Both, &[]),
    ComponentInfo::new("Md3Checkbox", C::Selection, P::Both, &[]),
    ComponentInfo::new("Md3Chip", C::Selection, P::Both, &[]),
    ComponentInfo::new("Md3ChipsField", C::Inputs, P::Both, &[]),
    ComponentInfo::new("Md3CircularProgress", C::Feedback, P::Both, &[]),
    ComponentInfo::new("Md3CircularProgressIndicator", C::Feedback, P::Both, &[]),
    ComponentInfo::new("Md3CodeEditor", C::Inputs, P::Desktop, &[]),
    ComponentInfo::new("Md3ColorField", C::Pickers, P::Both, &[]),
    ComponentInfo::new("Md3ColorPicker", C::Pickers, P::Both, &[]),
    ComponentInfo::new("Md3CommandPalette", C::Menus, P::Desktop, &[]),
    ComponentInfo::new("Md3ConfirmPopup", C::Overlays, P::Both, &[]),
    ComponentInfo::new("Md3ContextMenu", C::Menus, P::Both, &[]),
    ComponentInfo::new("Md3CopyButton", C::Actions, P::Both, &[]),
    ComponentInfo::new("Md3DataGrid", C::Data, P::Desktop, &[]).gated("components-data"),
    ComponentInfo::new("Md3DateField", C::Pickers, P::Both, &[]),
    ComponentInfo::new("Md3DatePicker", C::Pickers, P::Both, &[]),
    ComponentInfo::new("Md3DateRangeField", C::Pickers, P::Both, &[]),
    ComponentInfo::new("Md3DateRangePicker", C::Pickers, P::Both, &[]),
    ComponentInfo::new("Md3DateWheel", C::Pickers, P::Both, &[]),
    ComponentInfo::new("Md3Deferred", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3DescriptionList", C::Data, P::Both, &[]),
    ComponentInfo::new("Md3DialogHost", C::Overlays, P::Both, &[]),
    ComponentInfo::new("Md3DictationButton", C::Inputs, P::Both, &[]),
    ComponentInfo::new("Md3DiffView", C::Text, P::Both, &[]),
    ComponentInfo::new("Md3Disclosure", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3Divider", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3DocumentEditor", C::Text, P::Both, &[]),
    ComponentInfo::new("Md3DragSource", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3DropTarget", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3EmptyState", C::Feedback, P::Both, &[]),
    ComponentInfo::new("Md3ExpansionPanel", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3Fab", C::Actions, P::Mobile, &[]),
    ComponentInfo::new("Md3FabMenu", C::Actions, P::Mobile, &[]),
    ComponentInfo::new("Md3FailureBoundary", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3Fieldset", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3FileDropZone", C::Inputs, P::Both, &[]),
    ComponentInfo::new("Md3FlipCard", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3FloatingToolbar", C::Containment, P::Mobile, &[]),
    ComponentInfo::new("Md3GestureArea", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3GlassGroup", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3HoverTilt", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3Icon", C::Media, P::Both, &[]),
    ComponentInfo::new("Md3IconButton", C::Actions, P::Both, &[]),
    ComponentInfo::new("Md3IconMotion", C::Media, P::Both, &[]),
    ComponentInfo::new("Md3IdleLockGate", C::Containment, P::Both, &[]).gated("security"),
    ComponentInfo::new("Md3Image", C::Media, P::Both, &[]),
    ComponentInfo::new("Md3InlineAlert", C::Overlays, P::Both, &[]),
    ComponentInfo::new("Md3Inplace", C::Inputs, P::Both, &[]),
    ComponentInfo::new("Md3InputGroup", C::Inputs, P::Both, &[]),
    ComponentInfo::new("Md3Interaction", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3InternalWindow", C::Docking, P::Desktop, &[]),
    ComponentInfo::new("Md3Kbd", C::Text, P::Both, &[]),
    ComponentInfo::new("Md3LinearProgress", C::Feedback, P::Both, &[]),
    ComponentInfo::new("Md3LinearProgressIndicator", C::Feedback, P::Both, &[]),
    ComponentInfo::new("Md3List", C::Data, P::Both, &[]),
    ComponentInfo::new("Md3LoadingIndicator", C::Feedback, P::Both, &[]),
    ComponentInfo::new("Md3LockScreen", C::Overlays, P::Both, &[]).gated("security"),
    ComponentInfo::new("Md3Markdown", C::Text, P::Both, &[]),
    ComponentInfo::new("Md3MarkdownEditor", C::Text, P::Both, &[]),
    ComponentInfo::new("Md3Material", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3MegaMenu", C::Menus, P::Desktop, &[]),
    ComponentInfo::new("Md3MenuBar", C::Menus, P::Desktop, &[]),
    ComponentInfo::new("Md3MenuButton", C::Menus, P::Both, &[]),
    ComponentInfo::new("Md3MenuItem", C::Menus, P::Both, &[]),
    ComponentInfo::new("Md3MeshGradient", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3MessageList", C::Data, P::Both, &[]),
    ComponentInfo::new("Md3MeterGroup", C::Feedback, P::Both, &[]),
    ComponentInfo::new("Md3Modal", C::Overlays, P::Both, &[]),
    ComponentInfo::new("Md3MotionScope", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3MotionView", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3NavigationBar", C::Navigation, P::Mobile, &[]),
    ComponentInfo::new("Md3NavigationDrawer", C::Navigation, P::Both, &[]),
    ComponentInfo::new("Md3NavigationRail", C::Navigation, P::Both, &[]),
    ComponentInfo::new("Md3NumberField", C::Inputs, P::Both, &[]),
    ComponentInfo::new("Md3NumberMotion", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3OtpField", C::Inputs, P::Both, &[]),
    ComponentInfo::new("Md3Paginator", C::Navigation, P::Both, &[]).gated("components-data"),
    ComponentInfo::new("Md3Panel", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3PanelMenu", C::Menus, P::Both, &[]),
    ComponentInfo::new("Md3Particles", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3PasswordField", C::Inputs, P::Both, &[]),
    ComponentInfo::new("Md3PhaseMotion", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3Plot", C::Charts, P::Both, &[]).gated("charts"),
    ComponentInfo::new("Md3Popover", C::Overlays, P::Both, &[]),
    ComponentInfo::new("Md3ProgressIndicator", C::Feedback, P::Both, &[]),
    ComponentInfo::new("Md3ProgressView", C::Feedback, P::Both, &[]),
    ComponentInfo::new("Md3PullToRefresh", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3Questionnaire", C::Inputs, P::Both, &[]),
    ComponentInfo::new("Md3RadioButton", C::Selection, P::Both, &[]),
    ComponentInfo::new("Md3RadioGroup", C::Selection, P::Both, &[]),
    ComponentInfo::new("Md3RangeSlider", C::Inputs, P::Both, &[]),
    ComponentInfo::new("Md3Rating", C::Selection, P::Both, &[]),
    ComponentInfo::new("Md3RichText", C::Text, P::Both, &[]),
    ComponentInfo::new("Md3Scene3D", C::Media, P::Both, &[]).gated("scene3d"),
    ComponentInfo::new("Md3ScrollMarkers", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3ScrollPin", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3ScrollToTop", C::Actions, P::Both, &[]),
    ComponentInfo::new("Md3ScrollView", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3SearchBar", C::Inputs, P::Both, &[]),
    ComponentInfo::new("Md3SecuritySettings", C::Containment, P::Both, &[]).gated("security"),
    ComponentInfo::new("Md3SegmentedButton", C::Selection, P::Both, &[]),
    ComponentInfo::new("Md3Select", C::Inputs, P::Both, &[]),
    ComponentInfo::new("Md3SelectableTile", C::Selection, P::Both, &[]),
    ComponentInfo::new(
        "Md3SettingsPage",
        C::Containment,
        P::Both,
        &[W::Compact, W::Expanded],
    ),
    ComponentInfo::new("Md3ShaderEffect", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3SideSheet", C::Overlays, P::Both, &[]),
    ComponentInfo::new("Md3Skeleton", C::Feedback, P::Both, &[]),
    ComponentInfo::new("Md3Slider", C::Inputs, P::Both, &[]),
    ComponentInfo::new("Md3Snackbar", C::Overlays, P::Both, &[]),
    ComponentInfo::new("Md3SpectrumPicker", C::Pickers, P::Both, &[]),
    ComponentInfo::new("Md3SplitButton", C::Actions, P::Both, &[]),
    ComponentInfo::new("Md3SplitPane", C::Containment, P::Desktop, &[]),
    ComponentInfo::new("Md3SplitText", C::Text, P::Both, &[]),
    ComponentInfo::new("Md3StatusBar", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3Stepper", C::Navigation, P::Both, &[]),
    ComponentInfo::new("Md3Steps", C::Navigation, P::Both, &[]),
    ComponentInfo::new("Md3Surface", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3Switch", C::Selection, P::Both, &[]),
    ComponentInfo::new("Md3TabPanel", C::Navigation, P::Both, &[]),
    ComponentInfo::new("Md3TabView", C::Navigation, P::Both, &[]),
    ComponentInfo::new("Md3Tabs", C::Navigation, P::Both, &[]),
    ComponentInfo::new("Md3Text", C::Text, P::Both, &[]),
    ComponentInfo::new("Md3TextArea", C::Inputs, P::Both, &[]),
    ComponentInfo::new("Md3TextField", C::Inputs, P::Both, &[]),
    ComponentInfo::new("Md3TieredMenu", C::Menus, P::Desktop, &[]),
    ComponentInfo::new("Md3TimeField", C::Pickers, P::Both, &[]),
    ComponentInfo::new("Md3TimePicker", C::Pickers, P::Both, &[]),
    ComponentInfo::new("Md3TimeWheel", C::Pickers, P::Both, &[]),
    ComponentInfo::new("Md3Timeline", C::Data, P::Both, &[]),
    ComponentInfo::new("Md3TitleBar", C::Navigation, P::Desktop, &[]),
    ComponentInfo::new("Md3ToastHost", C::Overlays, P::Both, &[]),
    ComponentInfo::new("Md3ToggleButton", C::Actions, P::Both, &[]),
    ComponentInfo::new("Md3Toolbar", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3Tooltip", C::Overlays, P::Both, &[]),
    ComponentInfo::new("Md3TooltipBox", C::Overlays, P::Both, &[]),
    ComponentInfo::new("Md3TopAppBar", C::Navigation, P::Both, &[]),
    ComponentInfo::new("Md3Transform", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3TreeGrid", C::Data, P::Desktop, &[]).gated("components-data"),
    ComponentInfo::new("Md3TreeView", C::Data, P::Both, &[]).gated("components-data"),
    ComponentInfo::new("Md3VectorAnimation", C::Containment, P::Both, &[]),
    ComponentInfo::new("Md3VirtualGrid", C::Data, P::Desktop, &[]).gated("components-data"),
    ComponentInfo::new("Md3VirtualList", C::Data, P::Both, &[]).gated("components-data"),
    ComponentInfo::new("Md3WebView", C::Containment, P::Both, &[]).gated("webview"),
    ComponentInfo::new("Md3Wheel", C::Pickers, P::Both, &[]),
    ComponentInfo::new("ObserveHud", C::Overlays, P::Both, &[]),
];
