//! Internal prelude of the widgets (a subset of `iron_engine_ui::prelude`).
#![allow(unused_imports)]

// Application and windows
pub use iron_engine_core::core::animation::{InteractiveTransition, SpringTrack};
pub use iron_engine_core::core::coords::{LogicalPoint, LogicalSize, PhysicalPoint, PhysicalSize};
pub use iron_engine_core::core::metrics::{UiDensity, UiMetrics};
pub use iron_engine_core::core::theme::{SystemUiPreferences, ThemeManager};
pub use iron_engine_core::text::layout::{CaretAffinity, TextCacheStats, TextCaret};
pub use md3_design::color::DynamicScheme;
pub use md3_design::{ComponentMetrics, DesignConfig, DesignTokens};

// Reactivity and tasks
pub use iron_engine_core::core::conductor::{
    current_main_handle, CancellationToken, MainContext, MainHandle, MainJob, RemoteSignal, Reply,
    TaskScope,
};
// Unified reactivity: a single `Signal`, the graph's.
pub use iron_engine_core::core::graph::{
    self, batch, restore_named, snapshot_named, untrack, Computed, DisposableSubscription, Effect,
    Owner, Signal, StateCodec, StateSnapshot,
};
pub use iron_engine_core::core::prop::{Bind, Prop, Watch};
// Dirty marks and retained layout.
pub use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained, RetainedContainer};

// Core UI trait and structures
pub use iron_engine_core::core::widget::{
    render_widget_tree, DrawText, EventResponse, FlexContainer, IntoText, TextDrawCommand, Widget,
    WidgetId,
};
pub use iron_engine_core::layout::engine::{LayoutBoxes, LayoutRect};

// Material Design 3 components
pub use crate::widgets::{
    ButtonVariant, CardVariant, CheckState, ChipKind, Md3AdaptiveScaffold, Md3Badge, Md3Button,
    Md3Card, Md3Checkbox, Md3Chip, Md3CircularProgress, Md3CodeEditor, Md3ColorPicker,
    Md3ContextMenu, Md3DatePicker, Md3Divider, Md3Fab, Md3Icon, Md3InputGroup, Md3InternalWindow,
    Md3LinearProgress, Md3MenuItem, Md3Select, Md3Surface, Md3Switch, Md3TextField, Md3TimePicker,
    Md3Tooltip, Md3TopAppBar, NavigationItem, NavigationMode, SelectDensity, TextFieldVariant,
    TrailingAction,
};
// Multiline text area.
pub use crate::widgets::Md3TextArea;
// Password field with a strength meter.
pub use crate::widgets::{Md3PasswordField, Strength};
// OTP field.
pub use crate::widgets::Md3OtpField;
// Star rating.
pub use crate::widgets::{Md3Rating, RatingPrecision};
// Multi-value field (chips).
pub use crate::widgets::Md3ChipsField;

// Native platform services
pub use crate::services::{
    ClipboardService, FileDialogService, OpenUrlService, PlatformServices, ServiceError,
};

// Composition, positioning and viewport
pub use crate::widgets::Md3BlockUi;
pub use crate::widgets::Md3Material;
pub use crate::widgets::Md3Skeleton;
pub use crate::widgets::Pagination;
pub use crate::widgets::StateObserver;
pub use crate::widgets::{
    AdaptiveBox, FileDropTarget, Md3FileDropZone, Md3ScrollView, ScrollState,
};
#[cfg(feature = "components-media")]
pub use crate::widgets::{CarouselController, CarouselPageProvider, Md3Carousel};
pub use crate::widgets::{
    CustomCurve, Md3MotionView, MotionController, MotionCurve, MotionKind, MotionPlayer,
    MotionSettings, SpringPreset,
};
pub use crate::widgets::{DynamicView, KeyedList, Md3SelectableTile};
pub use crate::widgets::{Fit, ImageSource, Md3Image};
pub use crate::widgets::{FullscreenController, FullscreenView, Md3Modal, ModalController};
pub use crate::widgets::{
    Md3MenuButton, Md3ProgressIndicator, Md3ProgressView, ProgressController, ProgressSnapshot,
};
pub use crate::widgets::{Md3Text, TextAlign, TextOverflow};
pub use crate::widgets::{Md3Transform, TransformPose};
pub use iron_engine_core::core::file_drop::{DroppedFile, ExtensionFilter, FileDropBatch};
// M3 Expressive components, batch 1
pub use crate::widgets::{
    IconButtonSize, IconButtonVariant, IconButtonWidth, Md3IconButton, Md3RadioButton,
    Md3RadioGroup, Md3SegmentedButton, Md3Slider, Md3Snackbar, Md3Tabs, Md3ToggleButton,
    RadioGroupController, SegmentedButtonMode, SegmentedButtonSegment, SnackbarController,
    SnackbarDuration, SnackbarMessage, SnackbarResult, TabItem, TabsVariant, ToggleButtonVariant,
};
// M3 Expressive components, batch 2
pub use crate::widgets::{
    BadgeContent, ButtonGroupItem, ButtonGroupSelection, ButtonGroupVariant, ListDividers,
    ListItem, ListLeading, ListSelection, ListTrailing, LoadingIndicatorVariant, Md3BadgedBox,
    Md3ButtonGroup, Md3CircularProgressIndicator, Md3LinearProgressIndicator, Md3List,
    Md3LoadingIndicator, Md3SplitButton, Md3TooltipBox, SplitButtonPart, SplitButtonVariant,
    TooltipContent,
};
// Breadcrumb navigation
pub use crate::widgets::{BreadcrumbItem, Md3Breadcrumb};
// Meter group and timeline.
pub use crate::widgets::{AvatarContent, AvatarShape, AvatarSize, Md3Avatar, Md3AvatarGroup};
pub use crate::widgets::{Md3MeterGroup, Meter, MeterColor, MeterLabelPosition, MeterOrientation};
pub use crate::widgets::{Md3Timeline, TimelineAlign, TimelineEvent, TimelineOrientation};
// Inline alert.
pub use crate::widgets::Md3InlineAlert;
pub use crate::widgets::Severity;
// In-place editing, back to top and deferred mounting.
pub use crate::widgets::Md3FailureBoundary;
pub use crate::widgets::Md3Inplace;
pub use crate::widgets::Md3ScrollToTop;
pub use crate::widgets::{DeferRetry, DeferState, DeferTrigger, Md3Deferred};

// M3 Expressive components, batch 3
pub use crate::widgets::{
    DrawerController, DrawerEntry, DrawerVariant, FabMenuItem, Md3BottomSheet, Md3DateRangePicker,
    Md3FabMenu, Md3FloatingToolbar, Md3NavigationBar, Md3NavigationDrawer, Md3NavigationRail,
    Md3SearchBar, Md3SideSheet, NavDestination, NavigationBarStyle, SearchAction,
    SearchViewVariant, SheetController, SheetState, ToolbarAction, ToolbarOrientation,
    ToolbarVariant,
};

pub use md3_icons::{find_symbol, MaterialSymbol, MaterialSymbolStyle, MATERIAL_SYMBOLS};

// Neutral scene (iron-engine-core) used by widget painting.
pub use iron_engine_core::css::{
    flexbox::{FlexDivStyle, LayoutPosition},
    values::{CssContext, CssValue},
};
pub use iron_engine_core::scene::instance::GpuPrimitiveInstance;
pub use iron_engine_core::scene::material::{
    GlassOptics, GlassTuning, GlassVariant, MaterialStyle,
};
pub use iron_engine_core::scene::transform::{Affine2, Projective2, Tilt, TransformClip};
pub use md3_design::shape::CornerGeometry;

// Additional widgets
pub use crate::widgets::{
    AccordionItem, ActiveNotification, Axes, CalendarLocale, Command, CommandError,
    CommandRegistry, ConfirmRequest, ConfirmResult, ConfirmSeverity, DateFormat, DateOrder,
    DialogService, FuzzyMatch, ItemExtent, KeyFilter, LoadingShape, Md3Accordion, Md3Autocomplete,
    Md3CommandPalette, Md3ConfirmPopup, Md3DialogHost, Md3Disclosure, Md3ExpansionPanel,
    Md3Fieldset, Md3MegaMenu, Md3MenuBar, Md3NumberField, Md3Panel, Md3PanelMenu, Md3Popover,
    Md3RangeSlider, Md3SplitPane, Md3Stepper, Md3Steps, Md3TabPanel, Md3TabView, Md3TieredMenu,
    Md3ToastHost, Md3Toolbar, MegaMenuCategory, MegaMenuColumn, MenuItemKind, MenuModel, Mnemonic,
    Notification, NotificationAction, NotificationCallback, NotificationController,
    NotificationDuration, NotificationId, NotificationResult, ObserveHud, PaletteItem, PaletteRow,
    PaletteSource, PanelMenuSection, PopoverController, PopoverTrigger, PopupContent, PopupHost,
    PreviewMode, SkeletonShape, SliderOrientation, SliderTicks, SliderValueLabel, SplitPaneAxis,
    Step, StepState, StepperMode, StepperOrientation, Suggestion, SuggestionPanel,
    SuggestionResponder, SuggestionSource, ToastPosition, ToolbarArrangement, ToolbarIcon,
    ToolbarItem, ToolbarItemKind, ToolbarSlot, VirtualItemProvider, VirtualList, WindowControl,
};
#[cfg(feature = "components-data")]
pub use crate::widgets::{
    Accumulator, Aggregate, CellAlign, CellEdit, CellEditor, CellValue, ChildReply, ChildState,
    Column, ColumnFilter, ColumnPin, ColumnState, ColumnStateCodecError, ColumnStateEntry,
    ColumnWidth, EditHistory, FilterKind, GridTextCell, ItemHeight, ItemLabel, Md3DataGrid,
    Md3Paginator, Md3TreeGrid, Md3TreeView, Md3VirtualGrid, Md3VirtualList, PaginatorPart,
    PaginatorText, PasteReport, RowProvider, SortDirection, SortKey, TextMatch, TreeNode,
    TreeNodeId, TreeProvider, TreeSelection, VecRowProvider, VecTreeProvider,
};
