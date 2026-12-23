//! Declarative views and the UI runtime.
//!
//! # Writing components
//!
//! There are three ways to make your own component, from simplest to most powerful:
//!
//! 1. **A function** returning `impl View`, composing existing views. Good for
//!    stateless pieces of UI.
//! 2. **A [`Component`]**: a struct holding its state ([`State`](ravenrs_reactive::State)
//!    fields, bindings, callbacks) with a `body()` that composes views. This is the
//!    SwiftUI-style building block and covers most needs.
//! 3. **A [`View`]** implemented directly: full control over layout boxes,
//!    painting (including arbitrary [`Scene`](ravenrs_core::Scene) drawing through
//!    [`Paint::Custom`]), hit-testing, focus and click handling via [`BuildCx`].
//!    The built-in widgets are written this way, with no private API.
//!
//! [`Canvas`] is the shortcut for custom drawing inside a normal layout.
//!
//! # Features
//!
//! * `decode` (default): PNG and JPEG decoding for [`Image::from_bytes`].
//! * `charts` (default): `Chart`, `BarChart`, `AreaChart` and `Barcode`. They draw
//!   the same charts and codes as reports, through `ravenrs-graphics`.
//!
//! # Runtime
//!
//! [`Ui`] owns the root view and turns it into a [`Scene`](ravenrs_core::Scene):
//! *build* (views to elements, tracked by a reactive observer), *layout* (Taffy),
//! *paint*. It only rebuilds when state the last build read has changed or the
//! interaction state (hover, press, focus) changed, and it never touches the GPU.
//!
//! # Motion
//!
//! A view declares how a node moves with [`BuildCx::motion`] and the runtime
//! plays it. While only animations run, frames repeat the paint phase alone, so
//! views are not rebuilt. When nothing moves, no frames are requested.

// The base lives in its own crate; its modules keep their names here, so the components
// write `crate::context::BuildCx` as before.
// The grid family lives in its own crate, and keeps its module names here.
pub use ravenrs_widgets_grid::grid;

// The lists family lives in its own crate, and keeps its module names here.
#[allow(unused_imports)]
use ravenrs_widgets_lists::inspector;
#[allow(unused_imports)]
use ravenrs_widgets_lists::lists;
#[allow(unused_imports)]
use ravenrs_widgets_lists::tree;

// The scheduler family lives in its own crate, and keeps its module names here.
#[allow(unused_imports)]
use ravenrs_widgets_scheduler::event_calendar;
#[allow(unused_imports)]
use ravenrs_widgets_scheduler::scheduler;
#[allow(unused_imports)]
use ravenrs_widgets_scheduler::timeline;
#[allow(unused_imports)]
use ravenrs_widgets_scheduler::year_view;

// The dock family lives in its own crate, and keeps its module names here.
#[allow(unused_imports)]
use ravenrs_widgets_dock::dock;
#[allow(unused_imports)]
use ravenrs_widgets_dock::ribbon;

// The imaging family lives in its own crate, and keeps its module names here.
#[allow(unused_imports)]
use ravenrs_widgets_imaging::imaging;
#[cfg(feature = "lottie")]
#[allow(unused_imports)]
use ravenrs_widgets_imaging::lottie;

/// The stories of the components, as Storybook keeps them, for RavenComponentBook: each
/// component gives its [`book::Meta`] through [`book::ComponentBook`], and `book::all` (feature `book`) lists
/// them (feature `book`).
#[cfg_attr(feature = "live", ravenrs_live::expose)]
pub mod book {
    pub use ravenrs_widgets_base::book::*;

    /// The stories of every component that gives them, family by family.
    #[cfg(feature = "book")]
    pub fn all() -> Vec<Meta> {
        let mut all = ravenrs_widgets_base::book::stories();
        all.extend(ravenrs_widgets_kit::book::stories());
        all.extend(ravenrs_widgets_lists::book::stories());
        all.extend(ravenrs_widgets_grid::book::stories());
        all.extend(ravenrs_widgets_scheduler::book::stories());
        all.extend(ravenrs_widgets_dock::book::stories());
        all.extend(ravenrs_widgets_imaging::book::stories());
        all.extend(ravenrs_widgets_charts::book::stories());
        all.extend(ravenrs_widgets_chat::book::stories());
        all
    }
}

/// Drivers for tests written with `ravenrs-e2e` (feature `testing`): they edit, sort and
/// filter a `DataGrid`, join the nodes of a `FlowCanvas`, move the events of a `Scheduler`,
/// float the panels of a `DockArea`, reorder a `SortableList` and set the crop of a `CropOverlay`
/// by keys and by value, as a person does, never by pixels.
#[cfg(feature = "testing")]
#[cfg_attr(feature = "live", ravenrs_live::expose)]
pub mod testing {
    pub use ravenrs_widgets_charts::testing::FlowCanvasDriver;
    pub use ravenrs_widgets_dock::testing::DockDriver;
    pub use ravenrs_widgets_grid::testing::DataGridDriver;
    pub use ravenrs_widgets_imaging::testing::CropDriver;
    pub use ravenrs_widgets_lists::testing::SortableDriver;
    pub use ravenrs_widgets_scheduler::testing::SchedulerDriver;
}

// The charts family lives in its own crate, and keeps its module names here.
#[cfg(feature = "charts")]
#[allow(unused_imports)]
use ravenrs_widgets_charts::chart;
#[cfg(feature = "flow")]
#[allow(unused_imports)]
use ravenrs_widgets_charts::flow;
#[cfg(feature = "flow")]
pub use ravenrs_widgets_charts::flow_inspector::FlowInspector;
#[cfg(feature = "flow")]
pub use ravenrs_widgets_charts::flow_layers::FlowLayers;
#[cfg(feature = "flow")]
pub use ravenrs_widgets_charts::flow_library::FlowLibrary;
#[cfg(feature = "flow")]
pub use ravenrs_widgets_charts::flow_notation::{FlowChecks, FlowFileFormat, FlowNotation};
#[cfg(feature = "flow")]
pub use ravenrs_widgets_charts::flow_toolbox::FlowToolbox;
#[cfg(feature = "charts")]
use ravenrs_widgets_charts::particle;
#[cfg(feature = "charts")]
#[allow(unused_imports)]
use ravenrs_widgets_charts::sankey;
#[cfg(feature = "charts")]
use ravenrs_widgets_charts::track_geometry;
#[cfg(feature = "charts")]
use ravenrs_widgets_charts::track_map;

// The chat family lives in its own crate, and keeps its module names here.
#[allow(unused_imports)]
use ravenrs_widgets_chat::chat;
#[cfg(feature = "code")]
#[allow(unused_imports)]
use ravenrs_widgets_chat::code_editor;
#[allow(unused_imports)]
use ravenrs_widgets_chat::conversation;
#[cfg(feature = "code")]
#[allow(unused_imports)]
use ravenrs_widgets_chat::playground;
#[allow(unused_imports)]
use ravenrs_widgets_chat::rich_text;

// The components of general use live in their own crate, and keep their module names here.
#[allow(unused_imports)]
use ravenrs_widgets_base::{
    button, cable_plug, calendar, canvas, card, choice, clipboard, color_picker, context, date, display,
    dock_side, extras, field_drag, file_picker, fill, floating, full_screen, hotkey, icon, icon_set, ids,
    image, inputs, kbd, labels, link_service, links, localized, modifiers, motion, motion_spec, overlay,
    page_motion, patch_panel, recurrence, remote, reorder, scroll_link, scroll_scene, selection_mode, sound,
    stack, summary, system_appearance, text, text_field, time_link, turn, ui, util, view, windows, zoom,
};
#[allow(unused_imports)]
use ravenrs_widgets_kit::{
    commands, counter, data, diagnostics, editors, expression_editor, files, filter_builder, form_layout,
    lookup, model_picker, nav, parameter_form, quad_field, quick_edit, receipt, release_notes, shortcuts,
    speedometer, status, tag_box, theme, tiles, wizard,
};

#[cfg(feature = "live")]
mod live;
#[cfg(feature = "live")]
mod live_list;

pub use button::{Button, ButtonGroup, ButtonSize, ButtonStyle, IconButton};
pub use cable_plug::{CableAnchor, CablePlug, CableSide, Cables, distance_to_cable};
pub use calendar::{Calendar, DatePicker, DateRange, DateRangePicker};
pub use canvas::Canvas;
pub use card::{Card, GlassCard};
#[cfg(feature = "charts")]
pub use chart::{
    AreaChart, BarChart, Barcode, Chart, ChartBarFrom, ChartCard, ChartCurve, ChartGrid, ChartIndicator,
    ChartKind, ChartLabelAt, ChartLegend, ChartPolarGrid, ChartReference, ChartStack, ChartTooltip,
    Symbology,
};
pub use chat::{Chat, ChatAuthor, ChatMedia, ChatMessage, ChatParticipant, ChatReceipt, FloatingPanel};
pub use choice::{
    AnchorPoint, AspectRatio, ColorPair, ColorSwatch, FavoriteToggle, Label, NinePointAnchor, Pagination,
    SwatchGrid, ToggleButton, ToggleGroup,
};
pub use clipboard::{Clipboard, ClipboardProvider, MemoryClipboard};
#[cfg(feature = "code")]
pub use code_editor::{
    CodeCompletion, CodeDiagnostic, CodeEditor, CodeLanguage, CompletionMatch, find_all, highlight_rust,
    line_and_column, offset_of,
};
pub use color_picker::ColorPicker;
pub use commands::{ConfirmDialog, FloatingToolbar, SplitButton, Toolbar, ToolbarAction};
#[doc(hidden)]
pub use context::WindowRequest;
pub use context::{
    AccessHandler, ActivityObserver, BuildCx, BusySignal, Carrying, ChildWindow, Drag, DragHandler,
    DragPayload, DragPhase, DrawFn, DropCheck, DropHandler, KeyHandler, LiveFn, NodeId, Paint, PaintCx,
    Placement, QuadPaint, RichFn, Semantics, UiActivity, WidgetId,
};
pub use conversation::{Attachment, AttachmentStrip, AudioPlayerButton, SelectionBar};
pub use counter::{KeyBar, KeyBarItem, Scan, ScanField};
pub use data::{Column, List, ListItem, Table};
pub use date::{Date, days_in_month, is_leap_year};
pub use diagnostics::{Diagnostics, DiagnosticsHost};
pub use display::{
    Alert, AlertAction, Avatar, AvatarShape, Badge, Divider, ProgressBar, Section, Skeleton, Stat, Tone,
};
pub use dock::{
    DockArea, DockChange, DockChild, DockCloseAction, DockDrop, DockEdge, DockGuard, DockLayout,
    DockLayoutError, DockNode, DockPanel, DockPanelKind, DockTabBar,
};
pub use dock_side::DockSide;
pub use editors::{DateTime, DateTimePicker, MaskedField, NumberField, TextArea, Time, TimePicker};
pub use event_calendar::{CalendarEvent, CalendarView, EventCalendar, Hemisphere, RecurrenceEditor};
pub use expression_editor::ExpressionEditor;
pub use extras::{
    AccessibleControl, Carousel, FieldProblem, FormField, InputOtp, Menubar, Rule, Spinner, SplitHandle,
    SplitPane, SplitPanes, Splitter, validate,
};
pub use field_drag::{FIELD_DRAG, FieldDrag, field_expression};
pub use file_picker::{FilePicker, FilePickerProvider, FileRequest, NoFilePicker, PickedFile};
#[cfg(feature = "decode")]
pub use files::ImageField;
pub use files::{DropZone, FileUpload};
pub use fill::Fill;
pub use filter_builder::{FilterBuilder, FilterField, FilterFieldKind};
pub use floating::{
    Combobox, Command, CommandPalette, ContextMenu, FloatingCorner, HoverCard, Sheet, Side, SplashScreen,
    Toast, ToastExtras, ToastPosition, Toaster, Toasts,
};
#[cfg(feature = "flow")]
pub use flow::{
    EdgeCap, EdgeShape, FLOW_FORMAT, FLOW_NODE_DRAG, FlowCanvas, FlowChange, FlowColors, FlowConnector,
    FlowContent, FlowDirection, FlowDocument, FlowEdge, FlowEndpoint, FlowExportFormat, FlowExporter,
    FlowGate, FlowGraph, FlowGuard, FlowHistory, FlowIssue, FlowJsonError, FlowKind, FlowLayout,
    FlowLayoutKind, FlowMark, FlowNext, FlowNode, FlowNodeRun, FlowNodeStatus, FlowParam, FlowPicture,
    FlowPort, FlowRun, FlowRunEvent, FlowRunRules, FlowRunView, FlowSelection, FlowShape, FlowShelf,
    FlowStyle, FlowTemplate, FlowTemplateError, FlowText, FlowValidator, FlowViewport, NODE_REFS,
    PortDirection, PortSide,
};
pub use form_layout::{FormGroup, FormLayout};
pub use full_screen::{FullScreen, FullScreenProvider};
pub use grid::{
    CellAlign, CellEdit, ColumnLayout, DataGrid, FilterLayout, GridCellStyle, GridColumn, GridCurrent,
    GridData, GridExportFormat, GridLayout, GridPage, GridRequest, GridResponder, GridRowAction,
    GridScenario, GridTable, GridTableColumn, GridTableKind, NumberFormat, RemoteRows, SortDirection,
    SortLayout, Value,
};
pub use hotkey::{Hotkey, apple_keys, set_apple_keys};
pub use icon::Icon;
pub use icon_set::IconName;
#[cfg(feature = "decode")]
pub use image::decode_image;
pub use image::{ContentMode, DecodeError, Image};
pub use imaging::{
    BoxHandle, BoxTransform, BrushOverlay, ColorWheel, CompareMode, CompareSide, CompareView,
    CompositionGuide, ContentSpace, CropArea, CropOverlay, CurveEditor, Eyedropper, EyedropperArea,
    EyedropperState, FrameSource, Gradient, GradientHandles, GradientKind, GuideAxis, GuideLine, GuideLines,
    Histogram, HistogramChannel, HistogramScale, HueSaturation, ImageLightbox, LightboxItem, LiquifyBrush,
    LiquifyStroke, LiquifyTool, Marquee, Minimap, ParametricCurve, PathEditor, PenPath, PenPoint, PenSegment,
    Protractor, RubberBand, RuleOfThirdsGrid, Ruler, RulerGuide, RulerGuides, ToneRegion, ToneRegions,
    TransformHandles, VideoPreview, WarpHandles, WarpMesh, ZoomPanPaint, ZoomPanView,
};
pub use inputs::{Checkbox, RadioGroup, SegmentedControl, Slider, Stepper, ThemeSwitcher, Toggle};
pub use inspector::{DataInspector, PathStep, SAMPLE, field_path};
pub use kbd::Kbd;
pub use labels::Labels;
pub use link_service::{LinkOpener, Links};
pub use links::Link;
pub use lists::{
    Chronology, ChronologyItem, DocumentTab, DocumentTabs, FileBrowser, FileEntry, FileSort, FileSortColumn,
    Filmstrip, FilmstripCell, ImageGrid, ImageGridCell, LogBuffer, LogView, PagedDocumentView, SortableList,
    VirtualList,
};
#[cfg(feature = "live")]
#[doc(hidden)]
pub use live::view as __live_view;
#[cfg(feature = "live")]
pub use live::{LiveRunner, live_registry};
pub use localized::Localized;
pub use lookup::{LookupField, LookupItem, LookupRequest, LookupResponder};
#[cfg(feature = "lottie")]
pub use lottie::Lottie;
pub use model_picker::{ModelChoice, ModelPicker, ModelPickerLabels, ModelStatus};
pub use modifiers::{Faded, Styled, TestId, ViewExt};
pub use motion::Collapse;
pub use motion_spec::Motion;
pub use nav::{
    Accordion, Breadcrumb, Disclosure, Sidebar, SidebarBrand, SidebarCollapse, SidebarGroup, SidebarInset,
    SidebarItem, SidebarParts, SidebarSection, SidebarSkeleton, SidebarState, SidebarTrigger, SidebarVariant,
    Tabs, TabsVariant,
};
pub use overlay::{Dialog, DropdownMenu, HelpTip, MenuItem, Popover, Select, Tooltip};
pub use page_motion::{Anchor, CountUp, Ticker};
pub use parameter_form::{EXPRESSION_KEY, ParamField, ParamKind, ParamOptions, ParamValues, ParameterForm};
#[cfg(feature = "charts")]
pub use particle::{
    GradientAxis, MAX_PARTICLES, ParticleCamera, ParticleField, ParticlePhysics, ParticleShape,
};
pub use patch_panel::{Jack, JackFlow, PatchLink, PatchPanel};
#[cfg(feature = "code")]
pub use playground::{Playground, RunOutput, Runner};
pub use quad_field::QuadField;
pub use quick_edit::{InlineRename, ValueSlider};
/// The cable model behind [`CablePlug`]: ends, physics, look, textures and worlds.
pub use ravenrs_core::cable;
#[cfg(feature = "lottie")]
pub use ravenrs_lottie::{Animation as LottieAnimation, LottieError};
pub use ravenrs_text::TextAlign;
pub use ravenrs_widgets_base::{Driving, UiDriver};
pub use receipt::{Receipt, ReceiptLine};
pub use recurrence::{
    Frequency, RecurrenceEnd, RecurrenceRule, RecurrenceSet, exceptions_text, parse_exceptions,
};
pub use release_notes::{CodeBlock, ReleaseNote, ReleaseNotes};
pub use remote::{UiWaker, WindowCloser, WindowPin};
pub use ribbon::{Ribbon, RibbonGroup, RibbonItem, RibbonPage, RibbonSize};
pub use rich_text::RichText;
#[cfg(feature = "charts")]
pub use sankey::{SankeyAlign, SankeyChart};
pub use scheduler::{
    Resource, Scheduler, SchedulerChange, SchedulerEvent, SchedulerRange, TimeAxis, TimePoint, TimeScale,
};
pub use scroll_link::{ScrollLink, ScrollRange};
pub use scroll_scene::{ScrollLinked, ScrollScene, Sticky};
pub use selection_mode::SelectionMode;
pub use shortcuts::{ShortcutHintBar, ShortcutSheet};
pub use sound::{Silence, Sound, SoundClip, SoundProvider};
pub use speedometer::{Speedometer, SpeedometerStyle, needle_angle};
pub use stack::{
    Footer, Grid, HStack, PageHeader, PropertyRow, ScrollEdgeArrow, ScrollView, Spacer, StatusBar, TitleBar,
    ToolRail, ToolRailItem, VStack, ZStack,
};
pub use status::{
    DateTile, DaySeparator, Dot, EmptyState, HeroBanner, IconTile, LedBar, LedShape, MultiProgress,
    OverlayBadge, Rating, ShimmerText,
};
pub use summary::Summary;
pub use system_appearance::SystemAppearance;
pub use tag_box::TagBox;
pub use text::Text;
pub use text_field::{Cursor, TextField, TextHistory};
pub use theme::{ThemeEditor, ThemePicker};
pub use tiles::{CardView, Tile, TileLayout, TileSpot};
pub use time_link::TimeLink;
pub use timeline::{
    TimeUnit, Timeline, TimelineEdit, TimelineItem, TimelineMarker, TimelineRange, TimelineTrack,
};
#[cfg(feature = "charts")]
pub use track_geometry::{
    SegmentState, TRACK_FRAME, TRACK_HALF_WIDTH, TrackGeometry, TrackSample, TrackSegment, track_layout,
};
#[cfg(feature = "charts")]
pub use track_map::{Flag, MarkerShape, TrackCamera, TrackCorner, TrackMap, TrackView, Weather};
pub use tree::{TreeNode, TreeView};
pub use turn::{QuarterTurn, Turn};
pub use ui::{HOLD_TO_CARRY, LayoutAudit, LayoutFinding, LayoutIssue, Ui, UiStats};
pub use view::{AnyView, Component, FnView, Keyed, Nothing, Responsive, View, ViewSeq, responsive, view_fn};
pub use windows::{ScreenId, ScreenInfo, WindowKey, WindowPlace, Windows};
pub use wizard::{IndicatorStep, StepBadge, StepIndicator, StepState, Wizard, WizardStep};
pub use year_view::{DayMark, YearView};
pub use zoom::{ZoomControl, ZoomView};
