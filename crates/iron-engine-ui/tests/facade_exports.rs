//! Every component of the catalog is exported by the facade,
//! feature by feature. The test uses each name through the public path the
//! catalog documents (`ComponentInfo::module`): a name the catalog cites that
//! the facade does not export does not compile, and a name exported here that
//! the catalog lacks (or the reverse) fails the comparison below. It replaces
//! a text count of the prelude.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_ui::catalog;

/// `use`s the names from `iron_engine_ui::$module` (a missing one is a compile
/// error) and lists them as text for the comparison with the catalog.
macro_rules! exported {
    ($($module:ident)::+, $group:ident: $($name:ident),* $(,)?) => {
        mod $group {
            #[allow(unused_imports)]
            pub use iron_engine_ui::$($module)::+::{$($name),*};
            pub const NAMES: &[&str] = &[$(stringify!($name)),*];
        }
    };
}

exported! {
    prelude, always:
    Md3Accordion,
    Md3AdaptiveScaffold,
    Md3Attachment,
    Md3Autocomplete,
    Md3Avatar,
    Md3AvatarGroup,
    Md3Badge,
    Md3BadgedBox,
    Md3BezierEditor,
    Md3BlockUi,
    Md3BottomSheet,
    Md3Breadcrumb,
    Md3Button,
    Md3ButtonGroup,
    Md3Card,
    Md3ChatBubble,
    Md3ChatMarker,
    Md3ChatMessage,
    Md3Checkbox,
    Md3Chip,
    Md3ChipsField,
    Md3CircularProgress,
    Md3CircularProgressIndicator,
    Md3CodeEditor,
    Md3ColorField,
    Md3ColorPicker,
    Md3CommandPalette,
    Md3ConfirmPopup,
    Md3ContextMenu,
    Md3CopyButton,
    Md3DateField,
    Md3DatePicker,
    Md3DateRangeField,
    Md3DateRangePicker,
    Md3DateWheel,
    Md3Deferred,
    Md3DescriptionList,
    Md3DialogHost,
    Md3DictationButton,
    Md3DiffView,
    Md3Disclosure,
    Md3Divider,
    Md3DocumentEditor,
    Md3DragSource,
    Md3DropTarget,
    Md3EmptyState,
    Md3ExpansionPanel,
    Md3Fab,
    Md3FabMenu,
    Md3FailureBoundary,
    Md3Fieldset,
    Md3FileDropZone,
    Md3FloatingToolbar,
    Md3Icon,
    Md3IconButton,
    Md3Image,
    Md3InlineAlert,
    Md3Inplace,
    Md3InputGroup,
    Md3Interaction,
    Md3InternalWindow,
    Md3Kbd,
    Md3LinearProgress,
    Md3LinearProgressIndicator,
    Md3List,
    Md3LoadingIndicator,
    Md3Markdown,
    Md3MarkdownEditor,
    Md3FlipCard,
    Md3GlassGroup,
    Md3HoverTilt,
    Md3Material,
    Md3MegaMenu,
    Md3MenuBar,
    Md3MenuButton,
    Md3MenuItem,
    Md3MeshGradient,
    Md3ShaderEffect,
    Md3Particles,
    Md3VectorAnimation,
    Md3MessageList,
    Md3MeterGroup,
    Md3Modal,
    Md3NavigationBar,
    Md3NavigationDrawer,
    Md3NavigationRail,
    Md3NumberField,
    Md3OtpField,
    Md3Panel,
    Md3PanelMenu,
    Md3PasswordField,
    Md3Popover,
    Md3ProgressIndicator,
    Md3ProgressView,
    Md3PullToRefresh,
    Md3Questionnaire,
    Md3RadioButton,
    Md3RadioGroup,
    Md3RangeSlider,
    Md3Rating,
    Md3RichText,
    Md3ScrollToTop,
    Md3ScrollView,
    Md3SearchBar,
    Md3SegmentedButton,
    Md3Select,
    Md3SelectableTile,
    Md3SettingsPage,
    Md3SideSheet,
    Md3Skeleton,
    Md3Slider,
    Md3Snackbar,
    Md3SpectrumPicker,
    Md3SplitButton,
    Md3SplitPane,
    Md3StatusBar,
    Md3Stepper,
    Md3Steps,
    Md3Surface,
    Md3Switch,
    Md3TabPanel,
    Md3TabView,
    Md3Tabs,
    Md3Text,
    Md3TextArea,
    Md3TextField,
    Md3TieredMenu,
    Md3TimeField,
    Md3TimePicker,
    Md3TimeWheel,
    Md3Timeline,
    Md3TitleBar,
    Md3ToastHost,
    Md3ToggleButton,
    Md3Toolbar,
    Md3Tooltip,
    Md3TooltipBox,
    Md3TopAppBar,
    Md3Transform,
    Md3Wheel,
    ObserveHud
}

// The motion widgets live in `prelude::motion`.
exported! {
    prelude::motion, motion:
    Md3Animated,
    Md3GestureArea,
    Md3IconMotion,
    Md3MotionScope,
    Md3MotionView,
    Md3NumberMotion,
    Md3PhaseMotion,
    Md3ScrollMarkers,
    Md3ScrollPin,
    Md3SplitText
}

#[cfg(feature = "charts")]
exported! {
    charts, charts:
    Md3Chart,
    Md3Plot
}

#[cfg(feature = "components-data")]
exported! {
    prelude, components_data:
    Md3DataGrid,
    Md3Paginator,
    Md3TreeGrid,
    Md3TreeView,
    Md3VirtualGrid,
    Md3VirtualList
}

#[cfg(feature = "components-media")]
exported! {
    prelude, components_media:
    Md3Carousel
}

#[cfg(feature = "scene3d")]
exported! {
    scene3d, scene3d:
    Md3Scene3D
}

#[cfg(feature = "security")]
exported! {
    security, security:
    Md3IdleLockGate,
    Md3LockScreen,
    Md3SecuritySettings
}

#[cfg(feature = "webview")]
exported! {
    webview, webview:
    Md3WebView
}

/// Names exported with the features this build has.
fn exported_names() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = Vec::new();
    names.extend(always::NAMES);
    names.extend(motion::NAMES);
    #[cfg(feature = "charts")]
    names.extend(charts::NAMES);
    #[cfg(feature = "components-data")]
    names.extend(components_data::NAMES);
    #[cfg(feature = "components-media")]
    names.extend(components_media::NAMES);
    #[cfg(feature = "scene3d")]
    names.extend(scene3d::NAMES);
    #[cfg(feature = "security")]
    names.extend(security::NAMES);
    #[cfg(feature = "webview")]
    names.extend(webview::NAMES);
    names.sort_unstable();
    names
}

#[test]
fn every_catalog_name_is_exported_and_every_export_is_catalogued() {
    let exported = exported_names();
    let mut missing: Vec<&str> = catalog::components()
        .iter()
        .filter(|c| c.is_available())
        .map(|c| c.name)
        .filter(|n| !exported.contains(n))
        .collect();
    missing.sort_unstable();
    assert!(
        missing.is_empty(),
        "in the catalog, not used above: {missing:?}"
    );
    let uncatalogued: Vec<&&str> = exported
        .iter()
        .filter(|n| {
            !catalog::components()
                .iter()
                .any(|c| c.name == **n && c.is_available())
        })
        .collect();
    assert!(
        uncatalogued.is_empty(),
        "exported above, not in the catalog for this build: {uncatalogued:?}"
    );
}

#[test]
fn a_feature_gated_entry_names_a_real_feature_and_module() {
    for c in catalog::components() {
        if let Some(feature) = c.feature {
            assert!(
                matches!(
                    feature,
                    "charts"
                        | "scene3d"
                        | "webview"
                        | "security"
                        | "components-data"
                        | "components-media"
                ),
                "{}: unknown feature {feature}",
                c.name
            );
        }
        assert!(
            matches!(
                c.module(),
                "prelude" | "charts" | "scene3d" | "webview" | "security"
            ),
            "{}: module {}",
            c.name,
            c.module()
        );
    }
}

/// A name that reaches the facade by two paths is one item, not two
/// look-alikes (the second path is only a shortcut to the first).
#[test]
fn duplicated_paths_are_one_item() {
    use std::any::TypeId;
    assert_eq!(
        TypeId::of::<iron_engine_ui::prelude::ScrollState>(),
        TypeId::of::<iron_engine_ui::widgets::ScrollState>()
    );
    assert_eq!(
        TypeId::of::<iron_engine_ui::prelude::motion::Tween<f32>>(),
        TypeId::of::<iron_engine_ui::design::motion::Tween<f32>>()
    );
    assert_eq!(
        TypeId::of::<iron_engine_ui::prelude::gpu::GpuPrimitiveInstance>(),
        TypeId::of::<iron_engine_ui::render::instance::GpuPrimitiveInstance>()
    );
}

/// The names outside the prelude are reached by their module
/// path, one path each.
#[test]
fn names_outside_the_prelude_have_a_module_path() {
    #[allow(unused_imports)]
    use iron_engine_ui::core::test_tag::TestTagExt;
    #[allow(unused_imports)]
    use iron_engine_ui::dev::{StateCodec, StateSnapshot};
    #[allow(unused_imports)]
    use iron_engine_ui::widgets::{syntax::Token, Command, Rule, Step};
}

/// The types of one signature live together: the error a method returns
/// is reached beside the type that declares the method (R84 audit 2,
/// finding 7).
#[test]
fn the_types_of_one_signature_share_a_module() {
    use std::any::TypeId;
    // `TextLayout::set_primary_font` returns `FontLoadError`, and
    // `TextLayout::set_cache_budget` returns `TextCacheBudgetError`: both
    // errors are in `text` (the documented path) and in `text::layout`.
    assert_eq!(
        TypeId::of::<iron_engine_ui::text::layout::FontLoadError>(),
        TypeId::of::<iron_engine_ui::text::FontLoadError>()
    );
    assert_eq!(
        TypeId::of::<iron_engine_ui::text::layout::TextCacheBudgetError>(),
        TypeId::of::<iron_engine_ui::text::TextCacheBudgetError>()
    );
    // `WinitApp::take_frame_capture` returns
    // `Option<Result<FrameImage, FrameCaptureError>>`: all at `window`.
    #[cfg(feature = "native-host")]
    {
        assert_eq!(
            TypeId::of::<iron_engine_ui::window::FrameImage>(),
            TypeId::of::<iron_engine_ui::window::app::FrameImage>()
        );
        assert_eq!(
            TypeId::of::<iron_engine_ui::window::PresentedFrameReader>(),
            TypeId::of::<iron_engine_ui::window::app::PresentedFrameReader>()
        );
        assert_eq!(
            TypeId::of::<iron_engine_ui::window::PresentedFrameReadError>(),
            TypeId::of::<iron_engine_ui::window::app::PresentedFrameReadError>()
        );
    }
    // `McpHost` (root) returns `McpCaptureError`: also at the root.
    #[cfg(feature = "mcp")]
    assert_eq!(
        TypeId::of::<iron_engine_ui::mcp::McpCaptureError>(),
        TypeId::of::<iron_engine_ui::mcp::server::McpCaptureError>()
    );
}
