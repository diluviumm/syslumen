use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::settings::{ColumnId, Density, ExportFormat, LastSession, SavedFilter, Settings, Theme};
use accesskit::Role;
use ashpd::desktop::file_chooser::{FileFilter, SelectedFiles};
use gpui::{
    AnyElement, AnyView, App, Bounds, ClipboardItem, Context, Div, Entity, ExternalPaths,
    FocusHandle, Hsla, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Render, ScrollDelta, ScrollEvent, ScrollStrategy, SharedString,
    TitlebarOptions, UniformListScrollHandle, Window, WindowBounds, WindowOptions, canvas, div,
    fill, point, prelude::*, px, rgb, rgba, size, uniform_list,
};
use syslumen::model::{
    AppendState, Event, EventFlags, EventKind, NameAgg, Ret, Summary, Trace, TraceText,
    errno_description, fds, insights, net, parse_stack, payload, proctree,
};

mod cache;
mod chrome;
mod columns;
mod detail;
mod diff;
mod export;
mod flame;
mod follow;
mod help;
mod input;
mod keymap;
mod man;
mod palette;
mod settings_ops;
mod summary;
mod symbols;
mod table;
mod theme;
mod timeline;
mod trace_ops;
mod welcome;
mod widgets;

use columns::*;
use export::*;
use keymap::*;
use syslumen::model::diff::*;
use syslumen::model::query::*;
use theme::{palette, parse_palette_overrides, tint};
use widgets::*;

/// Headless export used by the CLI (`--export <FORMAT> <FILE>`).
pub(crate) fn export_trace(
    out: &mut impl std::io::Write,
    format: ExportFormat,
    label: &str,
    trace: &Trace,
    indices: &[u32],
) -> std::io::Result<()> {
    write_export(out, format, label, trace, indices)
}

fn bg() -> u32 {
    palette().bg
}

fn row_alt() -> u32 {
    palette().row_alt
}

fn panel() -> u32 {
    palette().panel
}

fn border() -> u32 {
    palette().border
}

fn muted() -> u32 {
    palette().muted
}

fn text() -> u32 {
    palette().text
}

fn error_text() -> u32 {
    palette().error_text
}

fn selected() -> u32 {
    palette().selected
}

fn accent() -> u32 {
    palette().accent
}
/// Above this size the app asks before opening.
const MEMORY_WARNING_BYTES: u64 = 1_500_000_000;

const MIN_DURATIONS: [u64; 5] = [0, 10_000, 100_000, 1_000_000, 10_000_000];
const MAX_DRAWN_BLOCKS: usize = 4000;
static TOOLTIP_DELAY_MS: AtomicU64 = AtomicU64::new(600);

struct TooltipView {
    text: SharedString,
}

impl Render for TooltipView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(rgb(palette().border))
            .border_1()
            .border_color(rgb(palette().border_strong))
            .text_xs()
            .text_color(rgb(palette().text_strong))
            .max_w(px(320.))
            .child(self.text.clone())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Events,
    Timeline,
    Summary,
    Diff,
    Flame,
}

impl Tab {
    pub fn name(self) -> &'static str {
        match self {
            Self::Events => "events",
            Self::Timeline => "timeline",
            Self::Summary => "summary",
            Self::Diff => "diff",
            Self::Flame => "flame",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "events" => Some(Self::Events),
            "timeline" => Some(Self::Timeline),
            "summary" => Some(Self::Summary),
            "diff" => Some(Self::Diff),
            "flame" => Some(Self::Flame),
            _ => None,
        }
    }
}

/// A problem shown in the banner above the trace.
#[derive(Clone, Debug)]
pub enum AppError {
    /// A file could not be opened, read or written.
    File {
        action: &'static str,
        path: String,
        message: String,
    },
    /// A desktop service (the file dialog portal) failed.
    Portal(String),
    /// strace or the traced command failed.
    Command(String),
    /// Following the trace stopped.
    Follow(String),
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::File {
                action,
                path,
                message,
            } => write!(f, "{action} {path}: {message}"),
            Self::Portal(message) => write!(f, "File dialog: {message}"),
            Self::Command(message) => write!(f, "Command: {message}"),
            Self::Follow(message) => write!(f, "Follow: {message}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortColumn {
    Time,
    Pid,
    Syscall,
    Result,
    Duration,
}

impl SortColumn {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "time" => Some(Self::Time),
            "pid" => Some(Self::Pid),
            "syscall" => Some(Self::Syscall),
            "result" => Some(Self::Result),
            "duration" => Some(Self::Duration),
            _ => None,
        }
    }

    pub fn default_ascending(self) -> bool {
        !matches!(self, Self::Duration)
    }
}

#[derive(Clone)]
struct Lane {
    pid: u32,
    /// Process name from the latest execve on this pid, when there was one.
    name: Option<String>,
    events: Vec<u32>,
}

pub struct SyslumenApp {
    ui: UiState,
    session: SessionState,
    caches: Caches,
}

/// Widget state: what the window shows and how the user drives it.
struct UiState {
    show_help: bool,
    show_settings: bool,
    /// The syscall whose man page is open, and its text once loaded.
    man_page: Option<String>,
    man_text: Option<String>,
    /// Command palette state.
    show_palette: bool,
    palette_query: String,
    palette_selected: usize,
    settings: Settings,
    last_window: (f32, f32, f32, f32),
    settings_generation: u64,
    settings_pending: bool,
    tooltips: HashMap<&'static str, Entity<TooltipView>>,
    selected: Option<usize>,
    /// Last saved top row of the events list.
    last_scroll: usize,
    /// The tab and filter of the last view, restored with `restore_last`.
    last_session: LastSession,
    /// Legend categories the user switched off in the timeline.
    hidden_categories: HashSet<&'static str>,
    /// The flame frame under the mouse (level, position in the row).
    hovered_flame: Option<(usize, usize)>,
    /// The flame subtree the user zoomed into, as an index path from the root.
    flame_zoom: Option<Vec<usize>>,
    /// Draw the flame graph with the root at the bottom.
    flame_inverted: bool,
    /// Colour flame frames by module instead of by depth.
    flame_color_by_module: bool,
    /// The Diff tab shows only the syscalls that differ.
    diff_only_changed: bool,
    /// Summary table sort and how many rows it shows.
    summary_sort: Option<(summary::SummaryColumn, bool)>,
    summary_limit: usize,
    /// Whether the Summary's slowest list also shows waiting calls.
    show_waiting: bool,
    /// The changed block the Diff sequence view is parked on.
    diff_hunk: Option<usize>,
    /// The last render's element-tree build time, shown in debug builds.
    view_ms: f32,
    zoom: f64,
    pan: f64,
    tab: Tab,
    focus: FocusHandle,
    root_focus: FocusHandle,
    sort: Option<(SortColumn, bool)>,
    copied: bool,
    scroll_handle: UniformListScrollHandle,
    command: String,
    command_focus: FocusHandle,
    running_command: Option<String>,
    bookmarks: Arc<HashSet<usize>>,
    bookmarked_only: bool,
    notes: Arc<HashMap<usize, String>>,
    notes_only: bool,
    note_buffer: String,
    note_focus: FocusHandle,
    /// Text typed into the Settings search box.
    settings_search: String,
    settings_search_focus: FocusHandle,
    timeline_geometry: std::rc::Rc<std::cell::Cell<(f32, f32, f64, f64)>>,
    timeline_brush: std::rc::Rc<std::cell::Cell<Option<(f32, f32)>>>,
    context_menu: Option<(usize, f32, f32)>,
    multi: HashSet<usize>,
    sort_secondary: Option<(SortColumn, bool)>,
    hovered: Option<usize>,
    resizing: Option<(usize, f32)>,
    show_export_menu: bool,
    capturing_shortcut: Option<&'static str>,
    note_focused: bool,
    editing_color: Option<usize>,
    resizing_pane: Option<(f32, f32)>,
    duration_focus: FocusHandle,
    duration_input: String,
    window_title: SharedString,
    status: Option<(SharedString, u64)>,
    status_generation: u64,
}

/// The loaded trace and everything filtered from it.
struct SessionState {
    trace: Arc<Trace>,
    label: SharedString,
    summary: Summary,
    loaded: bool,
    loading: bool,
    error: Option<AppError>,
    query: String,
    errors_only: bool,
    /// Event indices matching a `?` search (highlight mode), in order.
    search_hits: Vec<u32>,
    /// Position in `search_hits` for `n`/`N`; `None` before the first jump.
    search_pos: Option<usize>,
    min_duration_index: usize,
    visible: Arc<Vec<u32>>,
    lanes: Arc<Vec<Lane>>,
    t_min: u64,
    t_max: u64,
    /// 99th percentile of the event durations, for the slow-call highlight.
    p99_ns: u64,
    /// Applied filters, oldest first, and the position inside that list.
    filter_history: Vec<trace_ops::FilterSnapshot>,
    filter_history_pos: usize,
    restoring_history: bool,
    follow: bool,
    follow_path: Option<PathBuf>,
    follow_generation: u64,
    last_len: u64,
    follow_state: Option<AppendState>,
    filter_generation: u64,
    time_range: Option<(u64, u64)>,
    /// Comparison traces shown in the Diff tab, and which one is active.
    compares: Vec<(Arc<Trace>, SharedString)>,
    compare_active: usize,
    pending_open: Option<(Vec<PathBuf>, u64)>,
    /// Files dropped on a window that already shows a trace: replace or merge?
    pending_drop: Option<Vec<PathBuf>>,
    /// Size and mtime of the open file when it was read, to detect changes.
    source_stamp: Option<(u64, i64)>,
    /// The open file changed on disk; the user can reload or ignore it.
    reload_pending: bool,
    /// Progress and cancellation of the running open, if any.
    parse_control: Option<Arc<syslumen::model::ParseControl>>,
    slowest: Vec<u32>,
    /// The slowest calls that were waiting (futex, poll, sleep), shown on
    /// request: they dominate the list but rarely explain a slowdown.
    slowest_waiting: Vec<u32>,
    errno_counts: Vec<(String, usize)>,
    stdin_rx: Option<std::sync::mpsc::Receiver<String>>,
    stdin_streaming: bool,
    /// Byte offset where each merged source file starts, with its name.
    sources: Vec<(u32, String)>,
    source_display: Option<String>,
    custom_duration: Option<u64>,
    last_filter: Option<trace_ops::FilterState>,
    trace_generation: u64,
}

/// Derived values, rebuilt when the trace generation changes.
struct Caches {
    fd_report: cache::TraceCache<fds::FdReport>,
    insights: cache::TraceCache<Vec<insights::Insight>>,
    net_report: cache::TraceCache<net::NetReport>,
    process_tree: cache::TraceCache<Vec<proctree::ProcessNode>>,
    exec_times: cache::TraceCache<Vec<(String, u64, usize)>>,
    retry_loops: cache::TraceCache<Vec<(u32, String, usize, usize)>>,
    wall_time: cache::TraceCache<(u64, u64)>,
    flame: cache::Derived<u64, flame::FlameData>,
    diff: cache::Derived<(u64, usize), DiffData>,
    strace_c: cache::TraceCache<Option<Vec<syslumen::model::summary::StraceCRow>>>,
    futex: cache::TraceCache<Vec<insights::FutexContention>>,
    symbol_cache: HashMap<symbols::FrameKey, Option<symbols::Location>>,
}

impl SyslumenApp {
    pub fn new(
        trace: Option<Trace>,
        label: impl Into<SharedString>,
        tab: Tab,
        sort: Option<(SortColumn, bool)>,
        follow: bool,
        source: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        let loaded = trace.is_some();
        let source_display = source.as_ref().map(|path| path.display().to_string());
        let trace = trace.unwrap_or(Trace {
            text: String::new().into(),
            events: Vec::new(),
            stats: Default::default(),
            unparsed_lines: Vec::new(),
        });
        let summary = trace.summary();
        let t_min = trace.events.iter().map(|e| e.t_ns).min().unwrap_or(0);
        let t_max = trace.events.iter().map(|e| e.t_ns).max().unwrap_or(1);
        let p99_ns = trace_ops::p99_duration(&trace);
        let settings = Settings::load();
        let startup_theme = if settings.colors.follow_system {
            theme::system_preference().unwrap_or(settings.colors.theme)
        } else {
            settings.colors.theme
        };
        theme::set_theme(startup_theme);
        theme::set_overrides(parse_palette_overrides(&settings.colors.palette_overrides));
        let last_session = settings.window.last_session.clone();
        let last_window = (
            settings.window.x.unwrap_or_default(),
            settings.window.y.unwrap_or_default(),
            settings.window.width,
            settings.window.height,
        );
        let mut this = Self {
            ui: UiState {
                show_help: false,
                show_settings: false,
                man_page: None,
                man_text: None,
                show_palette: false,
                palette_query: String::new(),
                palette_selected: 0,
                settings,
                last_window,
                settings_generation: 0,
                settings_pending: false,
                tooltips: HashMap::new(),
                selected: None,
                last_scroll: 0,
                last_session,
                hidden_categories: HashSet::new(),
                hovered_flame: None,
                flame_zoom: None,
                flame_inverted: false,
                flame_color_by_module: false,
                diff_only_changed: false,
                summary_sort: None,
                summary_limit: 40,
                show_waiting: false,
                diff_hunk: None,
                view_ms: 0.0,
                zoom: 1.0,
                pan: 0.5,
                tab,
                focus: cx.focus_handle(),
                root_focus: cx.focus_handle(),
                sort,
                copied: false,
                scroll_handle: UniformListScrollHandle::new(),
                command: String::new(),
                command_focus: cx.focus_handle(),
                running_command: None,
                bookmarks: Arc::new(HashSet::new()),
                bookmarked_only: false,
                notes: Arc::new(HashMap::new()),
                notes_only: false,
                note_buffer: String::new(),
                note_focus: cx.focus_handle(),
                settings_search: String::new(),
                timeline_geometry: std::rc::Rc::new(std::cell::Cell::new((0.0, 0.0, 0.0, 0.0))),
                timeline_brush: std::rc::Rc::new(std::cell::Cell::new(None)),
                context_menu: None,
                multi: HashSet::new(),
                sort_secondary: None,
                hovered: None,
                resizing: None,
                show_export_menu: false,
                capturing_shortcut: None,
                note_focused: false,
                editing_color: None,
                resizing_pane: None,
                duration_focus: cx.focus_handle(),
                settings_search_focus: cx.focus_handle(),
                duration_input: String::new(),
                window_title: "Syslumen".into(),
                status: None,
                status_generation: 0,
            },
            session: SessionState {
                trace: Arc::new(trace),
                label: label.into(),
                summary,
                loaded,
                loading: false,
                error: None,
                query: String::new(),
                errors_only: false,
                search_hits: Vec::new(),
                search_pos: None,
                min_duration_index: 0,
                visible: Arc::new(Vec::new()),
                lanes: Arc::new(Vec::new()),
                t_min,
                t_max: t_max.max(t_min + 1),
                p99_ns,
                filter_history: Vec::new(),
                filter_history_pos: 0,
                restoring_history: false,
                follow,
                follow_path: source,
                follow_generation: 0,
                last_len: 0,
                follow_state: None,
                filter_generation: 0,
                time_range: None,
                compares: Vec::new(),
                compare_active: 0,
                pending_open: None,
                pending_drop: None,
                source_stamp: None,
                reload_pending: false,
                parse_control: None,
                slowest: Vec::new(),
                slowest_waiting: Vec::new(),
                errno_counts: Vec::new(),
                stdin_rx: None,
                stdin_streaming: false,
                sources: Vec::new(),
                source_display: source_display.clone(),
                custom_duration: None,
                last_filter: None,
                trace_generation: 0,
            },
            caches: Caches {
                fd_report: cache::TraceCache::default(),
                insights: cache::TraceCache::default(),
                net_report: cache::TraceCache::default(),
                process_tree: cache::TraceCache::default(),
                exec_times: cache::TraceCache::default(),
                retry_loops: cache::TraceCache::default(),
                wall_time: cache::TraceCache::default(),
                flame: cache::Derived::default(),
                diff: cache::Derived::default(),
                strace_c: cache::TraceCache::default(),
                futex: cache::TraceCache::default(),
                symbol_cache: HashMap::new(),
            },
        };
        this.apply_filter();
        TOOLTIP_DELAY_MS.store(this.ui.settings.tooltip_delay_ms, Ordering::Relaxed);
        if !this.session.loaded
            && this.ui.settings.window.restore_last
            && let Some(path) = this.ui.settings.window.last_file.clone()
        {
            this.open_paths(&[PathBuf::from(&path)], cx);
            // The filter fields are read when the trace finishes loading, so
            // they can be set right after the open request.
            let session = this.ui.settings.window.last_session.clone();
            if let Some(tab) = session.tab.as_deref().and_then(Tab::from_name) {
                this.ui.tab = tab;
            }
            this.session.query = session.filter;
            this.session.errors_only = session.errors_only;
            this.session.min_duration_index = session.min_duration_index;
            this.session.custom_duration = session.custom_duration;
        }
        if this.session.follow
            && let Some(path) = this.session.follow_path.clone()
        {
            this.start_follow(path, cx);
        }
        if let Some(display) = source_display {
            this.restore_bookmarks(&display);
            this.restore_notes(&display);
            this.ui.settings.window.last_file = Some(display.clone());
            this.ui.settings.window.remember_recent(&display);
            this.ui.settings.save();
        }
        // The initial trace never goes through update_trace, so derive the
        // extra views here as well.
        this.recompute_insights();
        this
    }

    /// True while an overlay owns the keyboard.
    fn modal_open(&self) -> bool {
        self.ui.show_help
            || self.ui.show_settings
            || self.ui.show_export_menu
            || self.ui.show_palette
            || self.ui.man_page.is_some()
    }

    fn tip(&mut self, text: &'static str, cx: &mut Context<Self>) -> Entity<TooltipView> {
        if let Some(tip) = self.ui.tooltips.get(text) {
            return tip.clone();
        }
        let tip = cx.new(|_| TooltipView { text: text.into() });
        self.ui.tooltips.insert(text, tip.clone());
        tip
    }

    fn tooltip_delay() -> Duration {
        Duration::from_millis(TOOLTIP_DELAY_MS.load(Ordering::Relaxed))
    }

    fn tooltip_builder(
        tip: Entity<TooltipView>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        move |_, _| tip.clone().into()
    }

    fn nearest_event(&self, time_ns: f64) -> Option<usize> {
        let events = &self.session.trace.events;
        if self.ui.sort.is_none() && self.ui.sort_secondary.is_none() {
            // The visible list follows trace order, which is chronological,
            // so the nearest event sits on one side of the insertion point.
            let at = self
                .session
                .visible
                .partition_point(|&index| (events[index as usize].t_ns as f64) < time_ns);
            let before = at
                .checked_sub(1)
                .map(|position| self.session.visible[position] as usize);
            let after = self.session.visible.get(at).map(|&index| index as usize);
            return match (before, after) {
                (Some(a), Some(b)) => {
                    let da = (events[a].t_ns as f64 - time_ns).abs();
                    let db = (events[b].t_ns as f64 - time_ns).abs();
                    Some(if da <= db { a } else { b })
                }
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            };
        }
        self.session
            .visible
            .iter()
            .map(|&index| {
                let event = &events[index as usize];
                (index as usize, (event.t_ns as f64 - time_ns).abs())
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| index)
    }

    /// Event under a window position on the timeline, if any.
    fn hovered_at(&self, position: Point<Pixels>) -> Option<usize> {
        let (left, width, start, end) = self.ui.timeline_geometry.get();
        if width <= 0.0 {
            return None;
        }
        let x = position.x.as_f32();
        if x < left || x > left + width {
            return None;
        }
        let time = start + ((x - left) / width) as f64 * (end - start);
        self.nearest_event(time)
    }

    fn set_status(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.ui.status_generation += 1;
        let generation = self.ui.status_generation;
        self.ui.status = Some((message.into(), generation));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .ui
                    .status
                    .as_ref()
                    .is_some_and(|(_, id)| *id == generation)
                {
                    this.ui.status = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Applies the filter flags given on the command line.
    pub fn set_filter(&mut self, query: &str, errors_only: bool, min_duration_us: Option<u64>) {
        self.session.query = query.to_owned();
        self.session.errors_only |= errors_only;
        if let Some(us) = min_duration_us {
            self.session.custom_duration = Some(us.saturating_mul(1000));
        }
        self.apply_filter();
    }

    /// Switches the visible tab.
    pub fn select_tab(&mut self, tab: Tab) {
        self.ui.tab = tab;
    }

    /// Opens another window with its own trace: the workspace is a set of
    /// windows, each with its own `SyslumenApp`.
    pub(super) fn open_new_window(&mut self, cx: &mut Context<Self>) {
        let window_size = size(px(1200.), px(800.));
        let options = WindowOptions {
            focus: true,
            app_id: Some("syslumen".to_owned()),
            titlebar: Some(TitlebarOptions {
                title: Some("Syslumen".into()),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                window_size,
                cx,
            ))),
            ..Default::default()
        };
        cx.open_window(options, |window, cx| {
            let view = cx.new(|cx| {
                SyslumenApp::new(None, "no trace open", Tab::Events, None, false, None, cx)
            });
            window.focus(&view.read(cx).root_focus(), cx);
            view
        })
        .detach_and_log_err(cx);
    }

    /// Adds a comparison trace, makes it the active one and switches to the
    /// Diff tab.
    pub fn set_compare(&mut self, trace: Trace, label: impl Into<SharedString>) {
        self.add_compare(Arc::new(trace), label.into());
    }

    /// Adds a comparison trace and makes it the active one.
    pub(super) fn add_compare(&mut self, trace: Arc<Trace>, label: SharedString) {
        self.session.compares.push((trace, label));
        self.session.compare_active = self.session.compares.len() - 1;
        self.caches.diff = cache::Derived::default();
        self.ui.tab = Tab::Diff;
    }

    pub fn root_focus(&self) -> FocusHandle {
        self.ui.root_focus.clone()
    }
}

impl Render for SyslumenApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let started = std::time::Instant::now();
        // The overlay below shows the previous frame: this one is still being built.
        let last_view_ms = self.ui.view_ms;
        self.track_window_size(window, cx);
        let title: SharedString = if self.session.loaded {
            format!("Syslumen - {}", self.session.label).into()
        } else {
            "Syslumen".into()
        };
        if self.ui.window_title != title {
            window.set_window_title(title.as_ref());
            self.ui.window_title = title;
        }
        let trace = self.session.trace.clone();
        let visible = self.session.visible.clone();
        let entity = cx.entity();
        let selected = self.ui.selected;
        let active_tab = self.ui.tab;
        let tip_demo = self.tip(
            "Open the bundled sample trace to explore Syslumen without a file.",
            cx,
        );
        let tip_open = self.tip("Open a trace file from disk.", cx);
        let detail = self.render_detail(entity.clone(), cx);

        let header = self.render_header(entity.clone(), cx);

        let filter_bar = self.render_filter_bar(entity.clone(), window, cx);

        let tab_bar = self.render_tabs(entity.clone(), cx);

        let content: AnyElement = match active_tab {
            Tab::Events => {
                let window_width = window.bounds().size.width.as_f32();
                let table = self.render_events(
                    trace.clone(),
                    visible.clone(),
                    entity.clone(),
                    selected,
                    window_width,
                    cx,
                );
                let mut panes = div().flex().flex_1().overflow_hidden().child(table);
                if let Some(detail) = detail {
                    panes = panes.child(
                        div()
                            .id("detail-resize")
                            .w(px(6.))
                            .h_full()
                            .flex_shrink_0()
                            .cursor_col_resize()
                            .hover(|style| style.bg(rgb(accent())))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                    this.ui.resizing_pane = Some((
                                        event.position.x.as_f32(),
                                        this.ui.settings.table.detail_width,
                                    ));
                                    cx.notify();
                                }),
                            ),
                    );
                    panes = panes.child(
                        div()
                            .w(px(self.ui.settings.table.detail_width))
                            .h_full()
                            .flex_shrink_0()
                            .border_l_1()
                            .border_color(rgb(border()))
                            .id("detail-pane")
                            .bg(rgb(panel()))
                            .overflow_y_scroll()
                            .child(detail),
                    );
                }
                panes.into_any_element()
            }
            Tab::Timeline => self.render_timeline(entity.clone(), cx),
            Tab::Summary => self.render_summary(entity.clone(), cx),
            Tab::Diff => self.render_diff(entity.clone(), cx),
            Tab::Flame => self.render_flame(entity.clone(), cx),
        };

        let body: AnyElement = if self.session.loaded {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .overflow_hidden()
                .child(filter_bar)
                .child(tab_bar)
                .child(content)
                .into_any_element()
        } else {
            self.render_welcome(entity.clone(), tip_demo, tip_open, cx)
        };

        let error_banner = self.session.error.as_ref().map(|err| {
            div()
                .px_3()
                .py_1()
                .bg(rgb(palette().error_bg))
                .border_b_1()
                .border_color(rgb(palette().error_border))
                .text_xs()
                .text_color(rgb(error_text()))
                .child(err.to_string())
        });

        let root_focus = self.ui.root_focus.clone();

        let confirm_bar = self.session.pending_open.as_ref().map(|(paths, size)| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .bg(rgb(palette().warning_bg))
                .border_b_1()
                .border_color(rgb(palette().warning_border))
                .text_xs()
                .child(format!(
                    "{} file(s), {:.1} GB - a trace this large can need several GB of RAM.",
                    paths.len(),
                    *size as f64 / 1e9
                ))
                .child(
                    activate_button(
                        div()
                            .id("confirm-open")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(accent()))
                            .bg(rgb(palette().accent_bg))
                            .hover(|style| style.bg(rgb(palette().accent_hover))),
                        entity.clone(),
                        !self.modal_open(),
                        {
                            let paths = paths.clone();
                            move |this, cx| {
                                this.session.pending_open = None;
                                this.open_paths_now(&paths, cx);
                            }
                        },
                    )
                    .child("Open anyway"),
                )
                .child(
                    activate_button(
                        div()
                            .id("cancel-open")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(border()))
                            .hover(|style| style.bg(rgb(palette().hover))),
                        entity.clone(),
                        !self.modal_open(),
                        |this, _cx| this.session.pending_open = None,
                    )
                    .child("Cancel"),
                )
        });

        let loading_bar = self
            .session
            .parse_control
            .clone()
            .map(|control| self.render_loading(control, entity.clone()));
        let drop_bar = self.session.pending_drop.as_ref().map(|paths| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .bg(rgb(palette().accent_bg))
                .border_b_1()
                .border_color(rgb(accent()))
                .text_xs()
                .child(format!(
                    "{} file(s) dropped - replace the open trace or merge into it?",
                    paths.len()
                ))
                .child(
                    activate_button(
                        div()
                            .id("drop-replace")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(accent()))
                            .bg(rgb(palette().accent_bg))
                            .hover(|style| style.bg(rgb(palette().accent_hover))),
                        entity.clone(),
                        !self.modal_open(),
                        {
                            let paths = paths.clone();
                            move |this, cx| {
                                this.session.pending_drop = None;
                                this.open_paths(&paths, cx);
                            }
                        },
                    )
                    .child("Replace"),
                )
                .child(
                    activate_button(
                        div()
                            .id("drop-merge")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(accent()))
                            .bg(rgb(palette().accent_bg))
                            .hover(|style| style.bg(rgb(palette().accent_hover))),
                        entity.clone(),
                        !self.modal_open(),
                        {
                            let paths = paths.clone();
                            move |this, cx| {
                                this.session.pending_drop = None;
                                this.merge_paths_now(&paths, cx);
                            }
                        },
                    )
                    .child("Merge"),
                )
                .child(
                    activate_button(
                        div()
                            .id("drop-cancel")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(border()))
                            .hover(|style| style.bg(rgb(palette().hover))),
                        entity.clone(),
                        !self.modal_open(),
                        |this, _cx| this.session.pending_drop = None,
                    )
                    .child("Cancel"),
                )
        });
        let reload_bar = self.session.reload_pending.then(|| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .bg(rgb(palette().warning_bg))
                .border_b_1()
                .border_color(rgb(palette().warning_border))
                .text_xs()
                .child("The open file changed on disk.")
                .child(
                    activate_button(
                        div()
                            .id("reload-file")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(accent()))
                            .bg(rgb(palette().accent_bg))
                            .hover(|style| style.bg(rgb(palette().accent_hover))),
                        entity.clone(),
                        !self.modal_open(),
                        |this, cx| {
                            this.session.reload_pending = false;
                            if let Some(path) = this.session.follow_path.clone() {
                                this.open_paths_now(&[path], cx);
                            }
                        },
                    )
                    .child("Reload"),
                )
                .child(
                    activate_button(
                        div()
                            .id("ignore-reload")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(border()))
                            .hover(|style| style.bg(rgb(palette().hover))),
                        entity.clone(),
                        !self.modal_open(),
                        |this, _cx| {
                            this.session.reload_pending = false;
                            this.session.source_stamp = this
                                .session
                                .follow_path
                                .as_ref()
                                .and_then(|path| trace_ops::file_stamp(path));
                        },
                    )
                    .child("Ignore"),
                )
        });
        let root = div()
            .id("root")
            .track_focus(&root_focus)
            .on_mouse_move(cx.listener(Self::on_root_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_root_mouse_up))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(bg()))
            .text_color(rgb(text()))
            .text_size(px(match self.ui.settings.table.font_size {
                0 => 12.,
                1 => 13.,
                2 => 15.,
                _ => 17.,
            }))
            .child(header)
            .children(confirm_bar)
            .children(drop_bar)
            .children(reload_bar)
            .children(loading_bar)
            .children(error_banner)
            .child(body)
            .children(if self.ui.show_help {
                Some(self.render_help(entity.clone(), cx))
            } else {
                None
            })
            .children(if self.ui.man_page.is_some() {
                Some(self.render_man(entity.clone(), cx))
            } else {
                None
            })
            .children(if self.ui.show_settings {
                Some(self.render_settings(entity.clone(), cx))
            } else {
                None
            })
            .children(if self.ui.show_export_menu {
                Some(self.render_export_menu(entity.clone(), cx))
            } else {
                None
            })
            .children(if self.ui.show_palette {
                Some(self.render_palette(entity.clone()))
            } else {
                None
            })
            .children(if self.ui.context_menu.is_some() {
                Some(self.render_context_menu(entity.clone(), cx))
            } else {
                None
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                if paths.paths().is_empty() {
                    return;
                }
                if this.session.loaded {
                    // A trace is open: let the user choose replace or merge.
                    this.session.pending_drop = Some(paths.paths().to_vec());
                    cx.notify();
                } else {
                    this.open_paths(paths.paths(), cx);
                }
            }))
            .on_key_down(cx.listener(Self::on_root_key_down))
            .children(if cfg!(debug_assertions) {
                // Measure before optimizing: the element-tree build time per frame.
                Some(
                    div()
                        .absolute()
                        .bottom_1()
                        .right_1()
                        .px_1()
                        .rounded_sm()
                        .bg(rgb(palette().surface))
                        .text_xs()
                        .text_color(rgb(muted()))
                        .child(format!("view {last_view_ms:.2} ms")),
                )
            } else {
                None
            });
        self.ui.view_ms = started.elapsed().as_secs_f32() * 1000.0;
        root
    }
}

/// Maps the zoom/pan state to an absolute time window.
fn timeline_window(zoom: f64, pan: f64, t_min: u64, t_max: u64) -> (f64, f64) {
    let full_span = t_max.saturating_sub(t_min) as f64;
    let span = (full_span / zoom.max(1.0)).max(1.0);
    let center = t_min as f64 + pan.clamp(0.0, 1.0) * full_span;
    let last_start = (t_max as f64 - span).max(t_min as f64);
    let start = (center - span / 2.0).clamp(t_min as f64, last_start);
    (start, start + span)
}

impl SyslumenApp {}

impl SyslumenApp {}

impl SyslumenApp {}

impl SyslumenApp {}

impl Drop for SyslumenApp {
    fn drop(&mut self) {
        if self.ui.settings_pending {
            self.ui.settings.save();
        }
    }
}

#[cfg(test)]
mod tests;
