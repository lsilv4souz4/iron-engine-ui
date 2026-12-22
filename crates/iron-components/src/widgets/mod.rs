//! # Widgets module of iron-components
//!
//! Native MD3 components and layouts. Allocation uses the layout engine; composite controls
//! share explicit geometry between painting, interaction and semantics.

pub use accordion::{AccordionItem, Md3Accordion, Md3Disclosure};
pub use iron_controls::accordion;
pub mod panel;
pub use drag_drop::{DropInfo, Md3DragSource, Md3DropTarget};
pub use interaction::Md3Interaction;
pub use interaction_events::InteractionSignals;
pub use iron_controls::actions;
pub use iron_controls::animate;
pub use iron_controls::drag_drop;
pub use iron_controls::gesture;
pub use iron_controls::icon_motion;
pub use iron_controls::interaction;
pub use iron_controls::number_motion;
pub use iron_controls::phase_motion;
pub use iron_controls::pull_to_refresh;
pub use iron_controls::scroll_timeline;
pub use iron_controls::text_motion;
pub use iron_controls::widget_kit::interaction_events;
pub use panel::{Md3ExpansionPanel, Md3Fieldset, Md3Panel};
#[cfg(feature = "components-media")]
pub mod carousel;
pub use crate::pickers_family::color_field;
pub use crate::pickers_family::color_picker;
pub use crate::pickers_family::spectrum_picker;
#[cfg(feature = "components-media")]
pub use carousel::{CarouselController, CarouselPageProvider, Md3Carousel};
pub use color_field::{parse_hex_color, ColorPickerKind, Md3ColorField};
pub use iron_components_data::containers;
pub use spectrum_picker::Md3SpectrumPicker;
pub mod dynamic_view;
pub use iron_components_data::keyed_list;
pub use iron_controls::autocomplete;
pub use iron_controls::widget_kit::pagination;
pub use pagination::Pagination;
pub mod command_palette;
pub use command_palette::{
    fuzzy_match, Command, CommandError, CommandRegistry, FuzzyMatch, Md3CommandPalette,
    PaletteItem, PaletteRow, PaletteSource, ShortcutStyle,
};
pub mod chips_field;
pub use iron_components_document::editor;
pub use iron_controls::extras;
pub mod file_drop_target;
pub mod fullscreen_view;
pub use file_drop_target::FileDropTarget;
pub use iron_controls::inputs;
/// Per-instance style override (`StyleOverride`): the explicit setter that wins over the theme and `ThemeScope`.
pub use iron_controls::widget_kit::style;
pub mod glass_group;
pub mod material_surface;
pub use iron_controls::menus;
pub use menus::{menu, menu_button, menu_cascade, menubar, native_menu, tiered_menu};
// Old internal paths of the menu family, kept for compatibility.
#[allow(unused_imports)]
pub(crate) use menus::menu_a11y;
pub mod modal;
pub use chips_field::Md3ChipsField;
pub use fullscreen_view::{FullscreenController, FullscreenView};
pub use iron_controls::number_field;
pub use iron_controls::widget_kit::entrance::PanelEntrance;
pub(crate) use iron_controls::widget_kit::overlay_core;
pub mod mesh_gradient;
pub mod particles;
pub mod shader_effect;
pub mod tilt;
pub mod transform_view;
pub mod vector_animation;
pub use glass_group::Md3GlassGroup;
pub use material_surface::Md3Material;
pub use mesh_gradient::Md3MeshGradient;
pub use modal::{InitialFocus, Md3Modal, ModalController, ModalDismissReason};
pub use particles::Md3Particles;
pub use shader_effect::Md3ShaderEffect;
pub use tilt::{Md3FlipCard, Md3HoverTilt};
pub use transform_view::{Md3Transform, TransformPose};
pub use vector_animation::{Md3VectorAnimation, VectorAnimation, VectorAnimationError};
pub mod motion;
pub use crate::navigation_family::breadcrumb;
pub use breadcrumb::{BreadcrumbItem, Md3Breadcrumb};
pub use motion::{
    CustomCurve, Md3MotionView, MotionController, MotionCurve, MotionKind, MotionPlayer,
    MotionSettings, SpringPreset,
};

// Inline alert in a tonal container.
// Pairs of "name: value".
pub mod description_list;
pub use description_list::Md3DescriptionList;
// Differences between two texts or from a patch.
pub use diff_view::{
    DiffMode, Md3DiffView, DEFAULT_CONTEXT, DEFAULT_DIFF_HEIGHT, DIFF_WORKER_THRESHOLD,
};
pub use empty_state::{EmptyStateVariant, Md3EmptyState};
pub use iron_components_document::diff_view;
pub use iron_controls::empty_state;
// Copy button with confirmation.
pub use copy_button::{Md3CopyButton, COPY_CONFIRMATION};
pub use iron_controls::copy_button;
// Voice dictation.
pub mod dictation_button;
pub use dictation_button::{
    dictation_error_text, DictationState, DictationTarget, Md3DictationButton,
};
pub mod kbd;
pub use kbd::{KbdSize, Md3Kbd};
// Status bar at the bottom of the window.
pub use iron_controls::status_bar;
pub use status_bar::{Md3StatusBar, StatusItem};
// Questions in steps.
pub mod questionnaire;
pub use questionnaire::{
    AnswerValue, Answers, JumpCondition, JumpTarget, Md3Questionnaire, Question, QuestionKind,
    QuestionnaireStep, Rule,
};
// Chat (message list, bubble, message, marker and attachment).
pub use chat::{
    bubble_corner_radii, chat_date_label, format_file_size, AttachmentInfo, AttachmentKind,
    ChatAuthor, ChatContent, ChatMarkerKind, ChatMessage, ChatReaction, ChatReply, ChatTimestamp,
    GroupPosition, Md3Attachment, Md3ChatBubble, Md3ChatMarker, Md3ChatMessage, Md3MessageList,
    MessageState, STICK_SLOP,
};
pub use iron_components_document::chat;
// Settings page built from a declarative schema.
pub mod settings;
pub use inline_alert::{Md3InlineAlert, Severity};
pub use iron_controls::inline_alert;
pub use iron_controls::popup_host;
pub use menu_cascade::{parse_mnemonic, Mnemonic, SAFE_TRIANGLE_DELAY_S};
pub use menubar::{Md3MenuBar, MenuModel};
pub use popup_host::{PopupContent, PopupHost, POPUP_DISMISS_Z, POPUP_Z};
pub use settings::{
    Md3SettingsPage, SettingItem, SettingKind, SettingValue, SettingsSchema, SettingsSection,
};
pub use tiered_menu::{
    Md3MegaMenu, Md3PanelMenu, Md3TieredMenu, MegaMenuCategory, MegaMenuColumn, PanelMenuSection,
};
// Developer overlay over an `iron_engine_runtime::observe::Observer`.
pub mod observe_hud;
pub use observe_hud::{ObserveHud, ObserveHudHandle, OBSERVE_HUD_WIDTH_DP};
// Anchored popover.
pub use iron_controls::popover;
pub use popover::{Md3Popover, PopoverController, PopoverTrigger, POPOVER_ARROW_DP};
// Anchored confirmation and dialog service.
pub mod confirm;
pub use confirm::{
    ConfirmRequest, ConfirmResult, ConfirmSeverity, DialogService, Md3ConfirmPopup, Md3DialogHost,
};
pub use iron_controls::virtual_list;
pub use virtual_list::{ItemExtent, ListItemProvider, VirtualItemProvider, VirtualList};
// In-place editing, back to top and deferred mounting.
pub mod inplace;
pub use inplace::Md3Inplace;
pub mod scroll_top;
pub use scroll_top::Md3ScrollToTop;
pub mod deferred;
pub use deferred::{
    DeferRetry, DeferState, DeferTrigger, Md3Deferred, DEFAULT_FRAME_BUDGET, DEFAULT_LOADING_DELAY,
    DEFAULT_MIN_LOADING,
};
pub use failure_boundary::Md3FailureBoundary;
pub use iron_controls::failure_boundary;
pub mod progress;
pub use crate::navigation_family::navigation;
pub use crate::pickers_family::pickers;
pub use iron_controls::observer;
pub use iron_controls::widget_kit::primitives;
// The press ripple and the swappable press effect of every pressable control.
pub use iron_controls::widget_kit::ripple;
pub use iron_controls::widget_kit::scroll;
pub use menu_button::Md3MenuButton;
pub use progress::{Md3ProgressIndicator, Md3ProgressView, ProgressController, ProgressSnapshot};
pub mod selectable_tile;
pub use dynamic_view::DynamicView;
pub use iron_controls::selection;
pub use iron_controls::text;
pub use keyed_list::KeyedList;
pub use observer::StateObserver;
pub use scroll::{
    Axes, Md3ScrollView, ScrollEdgeEffect, ScrollEdgeStyle, ScrollItem, ScrollState, StickyEdge,
};
pub use selectable_tile::Md3SelectableTile;
pub use text::{
    DecorationLines, DecorationStyle, FontFeatures, FontVariations, HyphenationLanguage, Hyphens,
    Md3Text, TextAlign, TextDecoration, TextOverflow, TextShadow,
};

pub use actions::{ButtonMetrics, ButtonSize, ButtonVariant, Md3Button, Md3Fab};
pub use containers::{CardVariant, Md3Card, Md3InternalWindow, WindowControl};
pub use document::{DocumentModel, Md3DocumentEditor};
pub use editor::Md3CodeEditor;
pub use iron_components_document::document;
pub use iron_components_document::rich_text;
pub use iron_controls::widget_kit::field_validation::ValidationResponder;
/// Syntax highlighting; lives in the `iron-syntax` crate.
pub mod syntax {
    pub use iron_text::syntax::*;
}
pub use autocomplete::{
    match_range, Md3Autocomplete, Suggestion, SuggestionPanel, SuggestionResponder,
    SuggestionSource,
};
pub use extras::{Md3CircularProgress, Md3FileDropZone, Md3LinearProgress};
pub use inputs::{
    KeyFilter, Md3InputGroup, Md3Select, Md3TextField, SelectDensity, SelectIndexError, SelectItem,
    SelectOption, TextFieldVariant, TrailingAction,
};
pub use iron_components_document::text_area;
pub use menu::{Md3ContextMenu, Md3MenuItem, Md3Tooltip, MenuItemKind};
pub use navigation::{Md3AdaptiveScaffold, Md3TopAppBar, NavigationItem, NavigationMode};
pub use number_field::Md3NumberField;
pub use rich_text::{
    markdown_to_html, markdown_to_html_with_policy, CodeLang, ContentPolicy, HtmlMode,
    MarkdownAlert,
};
pub use rich_text::{Block, BlockKind, ColorRole, Md3RichText, RichPos, RichText, Span, SpanStyle};
pub mod password_field;
pub use password_field::{default_strength, Md3PasswordField, Strength};
pub mod otp_field;
pub use crate::pickers_family::date_field;
pub use crate::pickers_family::limits::{
    DateLimitError, DateLimits, DateUnavailable, TimeLimitError, TimeLimits,
};
pub use date_field::{Md3DateField, Md3DateRangeField, Md3TimeField, PickerStyle};
pub use md3_design::motion::{CalendarDate, CalendarKind};
pub use otp_field::Md3OtpField;
pub use pickers::{
    CalendarLocale, DateFormat, DateOrder, Md3ColorPicker, Md3DatePicker, Md3TimePicker,
};
pub use pickers::{
    DatePickerMode, DatePickerView, Md3DateWheel, Md3TimeWheel, Md3Wheel, TypedDateError,
};
pub use primitives::{Md3Badge, Md3Divider, Md3Icon, Md3Surface};
pub use selection::{CheckState, ChipKind, Md3Checkbox, Md3Chip, Md3Switch};
pub use text_area::{EnterKey, Md3TextArea, TextAreaEdit};

pub mod adaptive_box;
pub use adaptive_box::AdaptiveBox;

// New M3 Expressive components.
use iron_controls::widget_kit::expressive_support;
pub(crate) use iron_controls::widget_kit::glass_chrome;
mod group_support;
pub(crate) mod rtl_support;
pub use expressive_support::MIN_TOUCH_TARGET_DP;
use iron_controls::widget_kit::progress_support;
pub mod bezier_editor;
pub use iron_controls::icon_button;
pub mod notifications;
pub mod radio;
pub mod range_slider;
pub mod rating;
pub mod segmented_button;
pub mod slider;
pub mod snackbar;
pub mod stepper;
pub use crate::navigation_family::tabs;
pub mod toggle_button;
pub use bezier_editor::Md3BezierEditor;
pub use icon_button::{
    IconButtonMetrics, IconButtonSize, IconButtonVariant, IconButtonWidth, Md3IconButton,
};
pub use notifications::{
    ActiveNotification, Md3ToastHost, Notification, NotificationAction, NotificationCallback,
    NotificationController, NotificationDuration, NotificationId, NotificationResult,
    ToastPosition, DEFAULT_MAX_VISIBLE, TOAST_FOCUS_KEY,
};
pub use radio::{Md3RadioButton, Md3RadioGroup, RadioGroupController};
pub use range_slider::Md3RangeSlider;
pub use rating::{Md3Rating, RatingPrecision};
pub use segmented_button::{
    Md3SegmentedButton, SegmentedButtonError, SegmentedButtonMode, SegmentedButtonSegment,
};
pub use slider::{Md3Slider, SliderOrientation, SliderTicks, SliderValueLabel};
pub use snackbar::{
    Md3Snackbar, SnackbarController, SnackbarDuration, SnackbarMessage, SnackbarResult,
};
pub use stepper::{
    Md3Stepper, Md3Steps, Step, StepState, StepperMode, StepperOrientation, STEP_CIRCLE_DP,
};
pub use tabs::{
    Md3TabPanel, Md3TabView, Md3Tabs, TabItem, TabsDensity, TabsVariant, TAB_PANEL_SLIDE_DP,
};
pub use toggle_button::{Md3ToggleButton, ToggleButtonVariant};

// New M3 Expressive components.
pub mod progress_indicator;
pub use image::{
    fit_rect, fit_rect_aligned, image_decode_job_stats, image_decodes_in_flight,
    shared_image_textures, Fit, ImageAlignment, ImageDescriptor, ImageFit, ImageSet, ImageSource,
    Md3Image, PreviewMode,
};
pub use iron_controls::badge;
pub use iron_controls::image;
pub use iron_controls::loading_indicator;
pub use iron_controls::skeleton;
pub use progress_indicator::{
    CircularProgressGeometry, LinearProgressGeometry, Md3CircularProgressIndicator,
    Md3LinearProgressIndicator,
};
pub use skeleton::{Md3Skeleton, SkeletonShape};
pub mod block_ui;
pub use block_ui::Md3BlockUi;
pub mod tooltip;
pub use badge::{BadgeContent, Md3BadgedBox};
pub use loading_indicator::{LoadingIndicatorVariant, LoadingShape, Md3LoadingIndicator};
pub use tooltip::{Md3TooltipBox, TooltipAction, TooltipContent};
pub mod button_group;
pub use button_group::{
    expressive_button_metrics, ButtonGroupItem, ButtonGroupSelection, ButtonGroupVariant,
    ExpressiveButtonMetrics, Md3ButtonGroup, Md3SplitButton, SplitButtonPart, SplitButtonVariant,
};
pub use iron_controls::list;
pub use list::{ListDividers, ListItem, ListLeading, ListSelection, ListTrailing, Md3List};
// Meter group and timeline.
pub mod meter_group;
pub use meter_group::{Md3MeterGroup, Meter, MeterColor, MeterLabelPosition, MeterOrientation};
pub mod timeline;
// The window's own title bar.
pub mod title_bar;
pub use timeline::{Md3Timeline, TimelineAlign, TimelineEvent, TimelineOrientation};
pub use title_bar::{
    Md3TitleBar, MACOS_TRAFFIC_LIGHTS_INSET, TITLE_BAR_HEIGHT, TITLE_BAR_TALL_HEIGHT,
};
// Avatar and avatar group.
pub use avatar::{
    initials_colors, initials_of, name_hue, AvatarContent, AvatarShape, AvatarSize, Md3Avatar,
    Md3AvatarGroup,
};
pub use iron_controls::avatar;

// Navigation, search, sheets, FAB menu and toolbar.
pub use crate::navigation_family::navigation_bar;
pub use crate::navigation_family::navigation_drawer;
pub use crate::navigation_family::navigation_rail;
pub use crate::navigation_family::NavDestination;
pub use navigation_bar::{Md3NavigationBar, NavigationBarStyle};
pub use navigation_drawer::{DrawerController, DrawerEntry, DrawerVariant, Md3NavigationDrawer};
pub use navigation_rail::Md3NavigationRail;
pub mod sheet;
pub use sheet::{Md3BottomSheet, Md3SideSheet, SheetController, SheetState};
pub mod search;
pub use search::{Md3SearchBar, SearchAction, SearchViewVariant};
pub mod fab_menu;
pub use fab_menu::{FabMenuItem, FabMenuLayout, Md3FabMenu};
pub mod floating_toolbar;
pub use crate::pickers_family::date_range_picker;
pub use date_range_picker::Md3DateRangePicker;
pub use floating_toolbar::{Md3FloatingToolbar, ToolbarAction, ToolbarOrientation, ToolbarVariant};
pub mod toolbar;
pub use toolbar::{
    resolve_toolbar_icon, Md3Toolbar, ToolbarArrangement, ToolbarIcon, ToolbarItem,
    ToolbarItemKind, ToolbarSlot,
};
pub mod split_pane;
pub use split_pane::{Md3SplitPane, SplitPaneAxis};
// Public virtual list and grid.
#[cfg(feature = "components-data")]
pub use iron_components_data::virtual_widgets;
#[cfg(feature = "components-data")]
pub use virtual_widgets::{ItemHeight, ItemLabel, Md3VirtualGrid, Md3VirtualList, SelectedItems};
// Level 1 data grid and pager.
#[cfg(feature = "components-data")]
pub use data_grid::{
    localize_provider_error, CellAlign, CellValue, Column, ColumnWidth, DataGridView, GridTextCell,
    ListRowProvider, Md3DataGrid, PreparedGrouping, RowHeight, RowProvider, SortDirection, SortKey,
    VecRowProvider, COLUMN_MAX_DP, COLUMN_MIN_DP, COLUMN_OVERSCAN,
};
#[cfg(feature = "components-data")]
pub use iron_components_data::data_grid;
// Grid model (column state, filters, codec).
#[cfg(feature = "components-data")]
pub use data_grid::{
    GridError, GridErrorCallback, GridExportError, GridExportFormat, GridWriteError, PasteReport,
    PASTE_WAIT_SECS,
};
#[cfg(feature = "components-data")]
pub use data_grid_model::{
    cell_edit_text, parse_cell_text, parse_delimited, to_delimited, CellEdit, CellEditor,
    CellValueParseError, ColumnFilter, ColumnPin, ColumnState, ColumnStateCodecError,
    ColumnStateEntry, EditHistory, FilterKind, TextMatch,
};
#[cfg(feature = "components-data")]
pub use data_grid_model::{Accumulator, Aggregate};
#[cfg(feature = "components-data")]
pub use iron_components_data::data_grid_model;
#[cfg(feature = "components-data")]
pub use iron_components_data::paginator;
#[cfg(feature = "components-data")]
pub use paginator::{Md3Paginator, PaginatorPart, PaginatorText};
// Tree with a lazy provider.
#[cfg(feature = "components-data")]
pub use iron_components_data::tree_view;
#[cfg(feature = "components-data")]
pub use tree_view::{
    ChildReply, ChildState, Md3TreeView, NodeId as TreeNodeId, TreeNode, TreeProvider,
    TreeSelection, VecTreeProvider,
};
// Treegrid (tree + grid columns).
#[cfg(feature = "components-data")]
pub use iron_components_data::tree_grid;
#[cfg(feature = "components-data")]
pub use tree_grid::Md3TreeGrid;
