//! # Prelude of the `iron_engine_ui` library
//!
//! The names an application uses all the time: widgets, reactive state,
//! layout, theme, the window and platform services (docking is optional).
//! Two submodules hold the rest, imported only where they are used:
//!
//! - [`motion`]: animation (tweens, timelines, springs, the global
//!   animation controls), gestures, scroll-driven motion and motion widgets;
//! - [`gpu`]: what a custom widget paints with and the GPU recovery types.
//!
//! ```
//! use iron_engine_ui::prelude::*;
//! use iron_engine_ui::prelude::motion::{Ease, Tween};
//! ```
//!
//! # What is not here
//!
//! Each name has one path. Names too generic to glob-import (`Token`,
//! `Rule`, `Step`, `Command`), the test helper `TestTagExt` and the hot
//! reload types (`StateCodec`, `StateSnapshot`) are imported by their
//! module:
//!
//! | Name | Import it as |
//! |---|---|
//! | `TestTagExt` (test helper) | `iron_engine_ui::core::test_tag::TestTagExt` |
//! | `Token` | `iron_engine_ui::widgets::syntax::Token` |
//! | `Rule` | `iron_engine_ui::widgets::Rule` |
//! | `Step` | `iron_engine_ui::widgets::Step` |
//! | `Command` | `iron_engine_ui::widgets::Command` |
//! | `StateCodec`, `StateSnapshot` | `iron_engine_ui::dev::{StateCodec, StateSnapshot}` |
//!
//! Reactive state shared with widgets:
//!
//! ```
//! use iron_engine_ui::prelude::*;
//!
//! let lido = Signal::new(String::from("initial"));
//! lido.set("updated".to_owned());
//! assert_eq!(lido.get(), "updated");
//! ```

/// Animation, gestures and scroll-driven motion: the engine (tweens,
/// timelines, keyframes, easing, springs), the global animation controls,
/// the motion widgets and the vector paths they follow.
pub mod motion {
    pub use crate::core::animation::{InteractiveTransition, SpringTrack};
    pub use crate::design::motion::{
        animation_source_count, animations_paused, global_time_scale, list_animations,
        math as motion_math, pause_all_animations, register_animation_source,
        registered_source_slots, resume_all_animations, seek_animation, seek_animation_label,
        set_animation_paused, set_animation_speed, set_global_time_scale, AnimationCommand,
        AnimationDone, AnimationEnd, AnimationInfo, AnimationSource, AnimationState, At, Ease,
        EaseCurve, EaseMode, EasePathError, Follower, Interpolate, JitterTaper, Keyframe,
        Keyframes, Playable, PlayableInspect, PropertyFrame, PropertyKeyframes, ReducedMotion,
        Repeat, Stagger, StaggerAxis, StaggerFrom, StepPosition, TimeTarget, Timeline,
        TimelineDefaults, Tween, WiggleShape,
    };
    pub use crate::design::motion::{
        DragAxis, DragGate, DragGateState, Inertia, InertiaBounds, InertiaSnap, VelocityTracker,
    };
    pub use crate::widgets::animate::{
        LayoutTransition, Md3Animated, Md3MotionScope, MotionFilter, MotionProps, MotionScope,
        MotionValue, SharedElement, SharedElementGroup, TransitionPose,
    };
    pub use crate::widgets::gesture::{
        Draggable, GestureInfo, GestureObserver, GestureSource, Md3GestureArea,
    };
    pub use crate::widgets::icon_motion::{IconEffect, Md3IconMotion};
    pub use crate::widgets::number_motion::Md3NumberMotion;
    pub use crate::widgets::phase_motion::{Md3PhaseMotion, Phase};
    pub use crate::widgets::scroll_timeline::{
        Md3ScrollMarkers, Md3ScrollPin, ScrollAction, ScrollActions, ScrollBatch, ScrollDriven,
        ScrollEdge, ScrollMarker, ScrollScrub, ScrollSnap, ScrollTimeline, ViewEdge, ViewRange,
        ViewTimeline,
    };
    pub use crate::widgets::text_motion::{
        Md3SplitText, SplitBy, TextPiece, TextScramble, TextSplitter, Typewriter,
    };
    pub use crate::widgets::{
        CustomCurve, Md3MotionView, MotionController, MotionCurve, MotionKind, MotionPlayer,
        MotionSettings, SpringPreset,
    };
    pub use iron_engine_core::scene::{
        MotionPath, MotionPathPose, Path2D, PathMeasure, PathMorph, PathTrim,
    };
}

/// What a custom widget paints with (`Widget::render` fills a
/// `Vec<GpuPrimitiveInstance>`), custom press painters and the GPU fault and
/// recovery types of the window.
pub mod gpu {
    pub use crate::widgets::ripple::{
        press_effect_painter, register_press_effect, PressEffectFrame, PressEffectPainter,
        PressPaint,
    };
    #[cfg(feature = "window-host")]
    pub use crate::window::recovery::GpuRecoveryPolicyError;
    #[cfg(feature = "window-host")]
    pub use crate::window::{GpuFault, GpuRecoveryPolicy, GpuRecoverySnapshot, GpuRecoveryStatus};
    pub use iron_engine_core::scene::GpuPrimitiveInstance;
    pub use md3_design::tokens::{PressEffect, PressEffectId};
}

// Application and windows
pub use crate::core::coords::{LogicalPoint, LogicalSize, PhysicalPoint, PhysicalSize};
pub use crate::core::metrics::{TypeRole, TypeStyle, UiDensity, UiMetrics, UiMetricsError};
pub use crate::core::theme::{SystemUiPreferences, ThemeManager, ThemeOverride};
pub use crate::design::{
    ComponentMetrics, DesignConfig, DesignTokens, FontFamily, FontSettings, OpticalSizing,
};
pub use crate::text::layout::{CaretAffinity, TextCacheStats, TextCaret};
#[cfg(feature = "window-host")]
pub use crate::window::app::{App, NativeWindowRecovery, WinitApp};
#[cfg(feature = "window-host")]
pub use crate::window::lifecycle::NativeWindowLifecycle;
#[cfg(feature = "window-host")]
pub use crate::window::TouchGestureRouter;
pub use md3_design::color::DynamicScheme;

// Reactivity and tasks
pub use crate::core::conductor::{
    current_main_handle, CancellationToken, MainContext, MainHandle, MainJob, RemoteSignal, Reply,
    TaskScope,
};
// Unified reactivity: a single `Signal`, the graph's.
pub use crate::core::graph::{
    self, batch, on_cleanup, provide_context, restore_named, restore_named_on_rebuild,
    snapshot_named, untrack, use_context, watch, watch_immediate, with_context, Computed,
    DisposableSubscription, Effect, Owner, Selector, Signal, SignalError,
};
pub use crate::core::prop::{Bind, Prop, Watch};
/// Data loaded on a worker for its owner.
pub use crate::core::resource::{AsyncState, LoadStatus, Resource, Retry};
// Dirty marks and retained layout.
pub use crate::core::dirty::{Dirty, DirtyFlags, Retained, RetainedContainer};

// Core UI trait and structs
pub use crate::core::widget::{
    keyed, render_widget_tree, DrawText, EventResponse, FlexContainer, IntoText, TextDrawCommand,
    ThemeScope, Widget, WidgetId,
};
pub use crate::core::GridContainer;
// Cursor per widget (`with_cursor`).
pub use crate::core::cursor::CursorIcon;
pub use crate::layout::engine::{LayoutBoxes, LayoutRect};

// Material Design 3 components
pub use crate::widgets::{
    ButtonVariant, CardVariant, CheckState, ChipKind, Md3AdaptiveScaffold, Md3Badge, Md3Button,
    Md3Card, Md3Checkbox, Md3Chip, Md3CircularProgress, Md3CodeEditor, Md3ColorPicker,
    Md3ContextMenu, Md3DatePicker, Md3Divider, Md3Fab, Md3Icon, Md3InputGroup, Md3InternalWindow,
    Md3LinearProgress, Md3MenuItem, Md3NumberField, Md3Select, Md3Surface, Md3Switch, Md3TextField,
    Md3TimePicker, Md3Tooltip, Md3TopAppBar, NavigationItem, NavigationMode, SelectDensity,
    TextFieldVariant, TrailingAction,
};
// Interaction events for any content, and the reactive interaction state.
pub use crate::widgets::{InteractionSignals, Md3Interaction};
// Drag and drop for any content.
pub use crate::widgets::{DropInfo, Md3DragSource, Md3DropTarget};
// Multiline text area.
pub use crate::widgets::Md3TextArea;
// Password field with strength meter.
pub use crate::widgets::{Md3PasswordField, Strength};
// OTP field.
pub use crate::widgets::Md3OtpField;
// Star rating.
pub use crate::widgets::{Md3Rating, RatingPrecision};
// Multi-value field (chips).
pub use crate::widgets::Md3ChipsField;
// Accordion and disclosure.
pub use crate::widgets::{AccordionItem, Md3Accordion, Md3Disclosure};
// Panel, fieldset and expansion panel.
pub use crate::widgets::{Md3ExpansionPanel, Md3Fieldset, Md3Panel};
// Tabs with panels.
pub use crate::widgets::{Md3TabPanel, Md3TabView};
// Stepper and step indicator.
pub use crate::widgets::{
    Md3Stepper, Md3Steps, StepState, StepperMode, StepperOrientation, STEP_CIRCLE_DP,
};

// Docking and workspace (optional advanced feature)
#[cfg(feature = "docking")]
pub use crate::docking::registry::CanCloseHook;
#[cfg(feature = "docking")]
pub use crate::docking::{
    DockPersistenceController, FileWorkspaceStorage, KeyValueWorkspaceStorage, PersistenceAction,
    PersistenceProblem, PersistenceStatus, WorkspaceStorage,
};
#[cfg(feature = "docking")]
pub use crate::docking::{DockWorkspaceView, PanelMetadata, PanelRegistry};
#[cfg(feature = "docking")]
pub use crate::docking::{NativeCloseOutcome, NativePanelOrigin, NativePanelTransfer};
#[cfg(feature = "docking")]
pub use iron_engine_core::docking::{
    DockCommand, DockNode, DockZone, InvariantError, NodeIndex, PanelId, SplitAxis, WorkspaceModel,
};

// Native platform services
pub use crate::services::{
    ClipboardService, FileDialogService, OpenUrlService, PlatformServices, ServiceError,
};

// Composition, positioning and viewport
pub use crate::core::file_drop::{DroppedFile, ExtensionFilter, FileDropBatch};
pub use crate::css::{
    flexbox::{FlexDivStyle, LayoutPosition},
    values::{CssContext, CssValue},
};
#[cfg(feature = "window-host")]
pub use crate::render::CornerGeometry;
#[cfg(feature = "wgpu")]
pub use crate::render::MaterialComposer;
pub use crate::widgets::Pagination;
pub use crate::widgets::StateObserver;
pub use crate::widgets::{
    AdaptiveBox, FileDropTarget, Md3FileDropZone, Md3ScrollView, ScrollEdgeEffect, ScrollEdgeStyle,
    ScrollState,
};
#[cfg(feature = "components-media")]
pub use crate::widgets::{CarouselController, CarouselPageProvider, Md3Carousel};
pub use crate::widgets::{
    Md3FlipCard, Md3GlassGroup, Md3HoverTilt, Md3Material, Md3MeshGradient, Md3Particles,
    Md3ShaderEffect, Md3VectorAnimation, PanelEntrance, VectorAnimation,
};
pub use iron_engine_core::scene::particles::{ParticleShape, ParticleStyle};
pub use iron_engine_core::scene::{
    material::{MaterialEdge, MaterialRamp},
    GlassOptics, GlassShadow, GlassTuning, GlassVariant, MaterialStyle,
};
pub use iron_engine_core::scene::{
    Affine2, EffectShader, MeshGradient, MeshPoint, Projective2, ShaderEffect, Tilt, TransformClip,
};
/// Style any box (backgrounds, gradients, borders, shadows, filters,
/// blend modes, masks).
pub use iron_engine_core::scene::{
    Background, BlendMode, Border, BorderStyle, BoxFilter, BoxMask, BoxShadow, BoxStyle, ColorStop,
    Gradient, GroupEffects,
};

pub use crate::widgets::{DynamicView, KeyedList, Md3SelectableTile};
pub use crate::widgets::{FullscreenController, FullscreenView, Md3Modal, ModalController};
pub use crate::widgets::{
    Md3MenuButton, Md3ProgressIndicator, Md3ProgressView, ProgressController, ProgressSnapshot,
};
pub use crate::widgets::{Md3Text, TextAlign, TextOverflow};
// Rich text and syntax highlighting.
pub use crate::widgets::rich_text::{
    Block as RichBlock, BlockKind as RichBlockKind, ColorRole as RichColorRole, Md3RichText,
    RichPos, RichText, Span as RichSpan, SpanStyle as RichSpanStyle,
};
pub use crate::widgets::syntax::{Highlighter, Language, LineState, TokenKind};
// Markdown and document editor.
pub use crate::widgets::document::{
    DocumentModel, FindOptions as DocumentFindOptions, Md3DocumentEditor,
};
pub use crate::widgets::rich_text::{
    markdown_to_html, markdown_to_html_with_policy, CellAlign as RichCellAlign, CodeLang,
    ContentPolicy, HtmlMode, MarkdownAlert,
};
pub use crate::widgets::rich_text::{
    MarkdownCommand, MarkdownLayout, Md3Markdown, Md3MarkdownEditor,
};
pub use crate::widgets::{Md3Transform, TransformPose};
// M3 Expressive components, batch 1
pub use crate::widgets::{
    ButtonMetrics, ButtonSize, IconButtonSize, IconButtonVariant, IconButtonWidth, Md3IconButton,
    Md3RadioButton, Md3RadioGroup, Md3SegmentedButton, Md3Slider, Md3Snackbar, Md3Tabs,
    Md3ToggleButton, RadioGroupController, SegmentedButtonMode, SegmentedButtonSegment,
    SnackbarController, SnackbarDuration, SnackbarMessage, SnackbarResult, TabItem, TabsDensity,
    TabsVariant, ToggleButtonVariant,
};
// M3 Expressive components, batch 2
pub use crate::widgets::{
    BadgeContent, ButtonGroupItem, ButtonGroupSelection, ButtonGroupVariant, ListItem, ListLeading,
    ListSelection, ListTrailing, LoadingIndicatorVariant, Md3BadgedBox, Md3ButtonGroup,
    Md3CircularProgressIndicator, Md3LinearProgressIndicator, Md3List, Md3LoadingIndicator,
    Md3SplitButton, Md3TooltipBox, SplitButtonPart, SplitButtonVariant, TooltipContent,
};
// Breadcrumb
pub use crate::widgets::Md3BlockUi;
pub use crate::widgets::Md3Skeleton;
pub use crate::widgets::{BreadcrumbItem, Md3Breadcrumb};
pub use crate::widgets::{Fit, ImageAlignment, ImageFit, ImageSource, Md3Image};
// Meter group and timeline.
pub use crate::widgets::{Md3MeterGroup, Meter, MeterColor, MeterLabelPosition, MeterOrientation};
pub use crate::widgets::{Md3Timeline, TimelineAlign, TimelineEvent, TimelineOrientation};
// Avatar and group.
pub use crate::widgets::{AvatarContent, AvatarShape, AvatarSize, Md3Avatar, Md3AvatarGroup};
// Empty state.
pub use crate::widgets::{EmptyStateVariant, Md3EmptyState};
// Description list.
pub use crate::widgets::Md3DescriptionList;
// Copy button.
pub use crate::widgets::Md3CopyButton;
// Voice dictation.
pub use crate::widgets::{DictationState, DictationTarget, Md3DictationButton};
// Drawn shortcut keys and the shortcut style in the palette.
pub use crate::widgets::{KbdSize, Md3Kbd, ShortcutStyle};
// Status bar.
pub use crate::widgets::{Md3StatusBar, StatusItem};
// Step-by-step questions.
pub use crate::widgets::{
    AnswerValue, Answers, JumpCondition, JumpTarget, Md3Questionnaire, Question, QuestionKind,
    QuestionnaireStep,
};
// Settings page (`SettingValue` stays under `widgets::settings`, apart
// from the security profile type of the same name).
pub use crate::widgets::{
    Md3SettingsPage, SettingItem, SettingKind, SettingsSchema, SettingsSection,
};
// Chat (message list, bubble, message, marker and attachment).
pub use crate::widgets::{
    AttachmentInfo, AttachmentKind, ChatAuthor, ChatContent, ChatMarkerKind, ChatMessage,
    ChatReaction, ChatReply, ChatTimestamp, GroupPosition, Md3Attachment, Md3ChatBubble,
    Md3ChatMarker, Md3ChatMessage, Md3MessageList, MessageState,
};
// The window's own title bar.
pub use crate::widgets::Md3TitleBar;
// Differences between two texts or from a patch.
pub use crate::widgets::{DiffMode, Md3DiffView};
// Inline alert.
pub use crate::widgets::Md3InlineAlert;
pub use crate::widgets::Severity;
// In-place editing, back to top and deferred mounting.
pub use crate::widgets::pull_to_refresh::Md3PullToRefresh;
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

// Recent pickers: color, date and time fields, wheel, spectrum and curve.
pub use crate::widgets::{
    parse_hex_color, CalendarDate, ColorPickerKind, DatePickerView, FabMenuLayout, Md3BezierEditor,
    Md3ColorField, Md3DateField, Md3DateRangeField, Md3DateWheel, Md3SpectrumPicker, Md3TimeField,
    Md3TimeWheel, Md3Wheel, PickerStyle,
};
// Rules and values shared by the fields and pickers.
pub use crate::widgets::{
    CalendarKind, DateLimitError, DateLimits, DatePickerMode, SegmentedButtonError,
    SelectIndexError, SelectItem, SelectOption, TimeLimitError, TimeLimits, TooltipAction,
    TypedDateError, ValidationResponder,
};
// The data grid is optional (`components-data`), so its view enum is too.
#[cfg(feature = "components-data")]
pub use crate::widgets::DataGridView;

pub use md3_icons::{find_symbol, MaterialSymbol, MaterialSymbolStyle, MATERIAL_SYMBOLS};

// More widgets
#[cfg(feature = "components-data")]
pub use crate::widgets::{
    Accumulator, Aggregate, CellAlign, CellEdit, CellEditor, CellValue, ChildReply, ChildState,
    Column, ColumnFilter, ColumnPin, ColumnState, ColumnStateCodecError, ColumnStateEntry,
    ColumnWidth, EditHistory, FilterKind, GridTextCell, ItemHeight, ItemLabel, ListRowProvider,
    Md3DataGrid, Md3Paginator, Md3TreeGrid, Md3TreeView, Md3VirtualGrid, Md3VirtualList,
    PaginatorPart, PaginatorText, PasteReport, RowProvider, SortDirection, SortKey, TextMatch,
    TreeNode, TreeNodeId, TreeProvider, TreeSelection, VecRowProvider, VecTreeProvider,
};
pub use crate::widgets::{
    ActiveNotification, Axes, CalendarLocale, CommandError, CommandRegistry, ConfirmRequest,
    ConfirmResult, ConfirmSeverity, DateFormat, DateOrder, DialogService, FuzzyMatch, ItemExtent,
    KeyFilter, LoadingShape, Md3Autocomplete, Md3CommandPalette, Md3ConfirmPopup, Md3DialogHost,
    Md3MegaMenu, Md3MenuBar, Md3PanelMenu, Md3Popover, Md3RangeSlider, Md3SplitPane, Md3TieredMenu,
    Md3ToastHost, Md3Toolbar, MegaMenuCategory, MegaMenuColumn, MenuItemKind, MenuModel, Mnemonic,
    Notification, NotificationAction, NotificationCallback, NotificationController,
    NotificationDuration, NotificationId, NotificationResult, ObserveHud, PaletteItem, PaletteRow,
    PaletteSource, PanelMenuSection, PopoverController, PopoverTrigger, PopupContent, PopupHost,
    PreviewMode, SkeletonShape, SliderOrientation, SliderTicks, SliderValueLabel, SplitPaneAxis,
    Suggestion, SuggestionPanel, SuggestionResponder, SuggestionSource, ToastPosition,
    ToolbarArrangement, ToolbarIcon, ToolbarItem, ToolbarItemKind, ToolbarSlot,
    VirtualItemProvider, VirtualList, WindowControl,
};
