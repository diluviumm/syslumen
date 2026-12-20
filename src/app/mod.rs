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
    UniformListScrollHandle, Window, canvas, div, fill, point, prelude::*, px, rgb, rgba, size,
    uniform_list,
};
use syslumen::model::{
    AppendState, Event, EventFlags, EventKind, NameAgg, Ret, Summary, Trace, TraceText,
    errno_description, fds, parse_stack, proctree,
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
use diff::*;
use export::*;
use keymap::*;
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
    trace: Arc<Trace>,
    label: SharedString,
    summary: Summary,
    loaded: bool,
    loading: bool,
    error: Option<AppError>,
    show_help: bool,
    show_settings: bool,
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
    query: String,
    errors_only: bool,
    min_duration_index: usize,
    visible: Arc<Vec<u32>>,
    lanes: Arc<Vec<Lane>>,
    t_min: u64,
    t_max: u64,
    /// 99th percentile of the event durations, for the slow-call highlight.
    p99_ns: u64,
    /// Last saved top row of the events list.
    last_scroll: usize,
    /// Applied filters, oldest first, and the position inside that list.
    filter_history: Vec<trace_ops::FilterSnapshot>,
    filter_history_pos: usize,
    restoring_history: bool,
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
    zoom: f64,
    pan: f64,
    tab: Tab,
    focus: FocusHandle,
    root_focus: FocusHandle,
    sort: Option<(SortColumn, bool)>,
    copied: bool,
    scroll_handle: UniformListScrollHandle,
    follow: bool,
    follow_path: Option<PathBuf>,
    follow_generation: u64,
    last_len: u64,
    follow_state: Option<AppendState>,
    filter_generation: u64,
    time_range: Option<(u64, u64)>,
    command: String,
    command_focus: FocusHandle,
    running_command: Option<String>,
    bookmarks: Arc<HashSet<usize>>,
    bookmarked_only: bool,
    notes: Arc<HashMap<usize, String>>,
    notes_only: bool,
    note_buffer: String,
    note_focus: FocusHandle,
    compare: Option<Arc<Trace>>,
    compare_label: Option<SharedString>,
    pending_open: Option<(Vec<PathBuf>, u64)>,
    /// Files dropped on a window that already shows a trace: replace or merge?
    pending_drop: Option<Vec<PathBuf>>,
    /// Size and mtime of the open file when it was read, to detect changes.
    source_stamp: Option<(u64, i64)>,
    /// The open file changed on disk; the user can reload or ignore it.
    reload_pending: bool,
    /// Progress and cancellation of the running open, if any.
    parse_control: Option<Arc<syslumen::model::ParseControl>>,
    /// Text typed into the Settings search box.
    settings_search: String,
    settings_search_focus: FocusHandle,
    slowest: Vec<u32>,
    errno_counts: Vec<(String, usize)>,
    timeline_geometry: std::rc::Rc<std::cell::Cell<(f32, f32, f64, f64)>>,
    timeline_brush: std::rc::Rc<std::cell::Cell<Option<(f32, f32)>>>,
    context_menu: Option<(usize, f32, f32)>,
    multi: HashSet<usize>,
    sort_secondary: Option<(SortColumn, bool)>,
    stdin_rx: Option<std::sync::mpsc::Receiver<String>>,
    stdin_streaming: bool,
    /// Byte offset where each merged source file starts, with its name.
    sources: Vec<(u32, String)>,
    hovered: Option<usize>,
    resizing: Option<(usize, f32)>,
    show_export_menu: bool,
    capturing_shortcut: Option<&'static str>,
    note_focused: bool,
    source_display: Option<String>,
    editing_color: Option<usize>,
    resizing_pane: Option<(f32, f32)>,
    duration_focus: FocusHandle,
    duration_input: String,
    custom_duration: Option<u64>,
    window_title: SharedString,
    status: Option<(SharedString, u64)>,
    status_generation: u64,
    last_filter: Option<trace_ops::FilterState>,
    trace_generation: u64,
    fd_report: cache::TraceCache<fds::FdReport>,
    process_tree: cache::TraceCache<Vec<proctree::ProcessNode>>,
    exec_times: cache::TraceCache<Vec<(String, u64, usize)>>,
    retry_loops: cache::TraceCache<Vec<(u32, String, usize, usize)>>,
    wall_time: cache::TraceCache<(u64, u64)>,
    flame: cache::Derived<u64, flame::FlameData>,
    diff: cache::Derived<(u64, usize), DiffData>,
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
            trace: Arc::new(trace),
            label: label.into(),
            summary,
            loaded,
            loading: false,
            error: None,
            show_help: false,
            show_settings: false,
            show_palette: false,
            palette_query: String::new(),
            palette_selected: 0,
            settings,
            last_window,
            settings_generation: 0,
            settings_pending: false,
            tooltips: HashMap::new(),
            selected: None,
            query: String::new(),
            errors_only: false,
            min_duration_index: 0,
            visible: Arc::new(Vec::new()),
            lanes: Arc::new(Vec::new()),
            t_min,
            t_max: t_max.max(t_min + 1),
            p99_ns,
            last_scroll: 0,
            filter_history: Vec::new(),
            filter_history_pos: 0,
            restoring_history: false,
            last_session,
            hidden_categories: HashSet::new(),
            hovered_flame: None,
            flame_zoom: None,
            flame_inverted: false,
            flame_color_by_module: false,
            diff_only_changed: false,
            summary_sort: None,
            summary_limit: 40,
            zoom: 1.0,
            pan: 0.5,
            tab,
            focus: cx.focus_handle(),
            root_focus: cx.focus_handle(),
            sort,
            copied: false,
            scroll_handle: UniformListScrollHandle::new(),
            follow,
            follow_path: source,
            follow_generation: 0,
            last_len: 0,
            follow_state: None,
            filter_generation: 0,
            time_range: None,
            command: String::new(),
            command_focus: cx.focus_handle(),
            running_command: None,
            bookmarks: Arc::new(HashSet::new()),
            bookmarked_only: false,
            notes: Arc::new(HashMap::new()),
            notes_only: false,
            note_buffer: String::new(),
            note_focus: cx.focus_handle(),
            compare: None,
            compare_label: None,
            pending_open: None,
            pending_drop: None,
            source_stamp: None,
            reload_pending: false,
            parse_control: None,
            settings_search: String::new(),
            slowest: Vec::new(),
            errno_counts: Vec::new(),
            timeline_geometry: std::rc::Rc::new(std::cell::Cell::new((0.0, 0.0, 0.0, 0.0))),
            timeline_brush: std::rc::Rc::new(std::cell::Cell::new(None)),
            context_menu: None,
            multi: HashSet::new(),
            sort_secondary: None,
            stdin_rx: None,
            stdin_streaming: false,
            sources: Vec::new(),
            hovered: None,
            resizing: None,
            show_export_menu: false,
            capturing_shortcut: None,
            note_focused: false,
            source_display: source_display.clone(),
            editing_color: None,
            resizing_pane: None,
            duration_focus: cx.focus_handle(),
            settings_search_focus: cx.focus_handle(),
            duration_input: String::new(),
            custom_duration: None,
            window_title: "Syslumen".into(),
            status: None,
            status_generation: 0,
            last_filter: None,
            trace_generation: 0,
            fd_report: cache::TraceCache::default(),
            process_tree: cache::TraceCache::default(),
            exec_times: cache::TraceCache::default(),
            retry_loops: cache::TraceCache::default(),
            wall_time: cache::TraceCache::default(),
            flame: cache::Derived::default(),
            diff: cache::Derived::default(),
            symbol_cache: HashMap::new(),
        };
        this.apply_filter();
        TOOLTIP_DELAY_MS.store(this.settings.tooltip_delay_ms, Ordering::Relaxed);
        if !this.loaded
            && this.settings.window.restore_last
            && let Some(path) = this.settings.window.last_file.clone()
        {
            this.open_paths(&[PathBuf::from(&path)], cx);
            // The filter fields are read when the trace finishes loading, so
            // they can be set right after the open request.
            let session = this.settings.window.last_session.clone();
            if let Some(tab) = session.tab.as_deref().and_then(Tab::from_name) {
                this.tab = tab;
            }
            this.query = session.filter;
            this.errors_only = session.errors_only;
            this.min_duration_index = session.min_duration_index;
            this.custom_duration = session.custom_duration;
        }
        if this.follow
            && let Some(path) = this.follow_path.clone()
        {
            this.start_follow(path, cx);
        }
        if let Some(display) = source_display {
            this.restore_bookmarks(&display);
            this.restore_notes(&display);
            this.settings.window.last_file = Some(display.clone());
            this.settings.window.remember_recent(&display);
            this.settings.save();
        }
        // The initial trace never goes through update_trace, so derive the
        // extra views here as well.
        this.recompute_insights();
        this
    }

    /// True while an overlay owns the keyboard.
    fn modal_open(&self) -> bool {
        self.show_help || self.show_settings || self.show_export_menu || self.show_palette
    }

    fn tip(&mut self, text: &'static str, cx: &mut Context<Self>) -> Entity<TooltipView> {
        if let Some(tip) = self.tooltips.get(text) {
            return tip.clone();
        }
        let tip = cx.new(|_| TooltipView { text: text.into() });
        self.tooltips.insert(text, tip.clone());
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
        let events = &self.trace.events;
        if self.sort.is_none() && self.sort_secondary.is_none() {
            // The visible list follows trace order, which is chronological,
            // so the nearest event sits on one side of the insertion point.
            let at = self
                .visible
                .partition_point(|&index| (events[index as usize].t_ns as f64) < time_ns);
            let before = at
                .checked_sub(1)
                .map(|position| self.visible[position] as usize);
            let after = self.visible.get(at).map(|&index| index as usize);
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
        self.visible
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
        let (left, width, start, end) = self.timeline_geometry.get();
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
        self.status_generation += 1;
        let generation = self.status_generation;
        self.status = Some((message.into(), generation));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .status
                    .as_ref()
                    .is_some_and(|(_, id)| *id == generation)
                {
                    this.status = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Applies the filter flags given on the command line.
    pub fn set_filter(&mut self, query: &str, errors_only: bool, min_duration_us: Option<u64>) {
        self.query = query.to_owned();
        self.errors_only |= errors_only;
        if let Some(us) = min_duration_us {
            self.custom_duration = Some(us.saturating_mul(1000));
        }
        self.apply_filter();
    }

    /// Switches the visible tab.
    pub fn select_tab(&mut self, tab: Tab) {
        self.tab = tab;
    }

    /// Loads a comparison trace and switches to the Diff tab.
    pub fn set_compare(&mut self, trace: Trace, label: impl Into<SharedString>) {
        self.compare = Some(Arc::new(trace));
        self.compare_label = Some(label.into());
        self.diff = cache::Derived::default();
        self.tab = Tab::Diff;
    }

    pub fn root_focus(&self) -> FocusHandle {
        self.root_focus.clone()
    }
}

impl Render for SyslumenApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.track_window_size(window, cx);
        let title: SharedString = if self.loaded {
            format!("Syslumen - {}", self.label).into()
        } else {
            "Syslumen".into()
        };
        if self.window_title != title {
            window.set_window_title(title.as_ref());
            self.window_title = title;
        }
        let trace = self.trace.clone();
        let visible = self.visible.clone();
        let entity = cx.entity();
        let selected = self.selected;
        let active_tab = self.tab;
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
                                    this.resizing_pane = Some((
                                        event.position.x.as_f32(),
                                        this.settings.table.detail_width,
                                    ));
                                    cx.notify();
                                }),
                            ),
                    );
                    panes = panes.child(
                        div()
                            .w(px(self.settings.table.detail_width))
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

        let body: AnyElement = if self.loaded {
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

        let error_banner = self.error.as_ref().map(|err| {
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

        let root_focus = self.root_focus.clone();

        let confirm_bar = self.pending_open.as_ref().map(|(paths, size)| {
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
                                this.pending_open = None;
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
                        |this, _cx| this.pending_open = None,
                    )
                    .child("Cancel"),
                )
        });

        let loading_bar = self
            .parse_control
            .clone()
            .map(|control| self.render_loading(control, entity.clone()));
        let drop_bar = self.pending_drop.as_ref().map(|paths| {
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
                                this.pending_drop = None;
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
                                this.pending_drop = None;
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
                        |this, _cx| this.pending_drop = None,
                    )
                    .child("Cancel"),
                )
        });
        let reload_bar = self.reload_pending.then(|| {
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
                            this.reload_pending = false;
                            if let Some(path) = this.follow_path.clone() {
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
                            this.reload_pending = false;
                            this.source_stamp = this
                                .follow_path
                                .as_ref()
                                .and_then(|path| trace_ops::file_stamp(path));
                        },
                    )
                    .child("Ignore"),
                )
        });
        div()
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
            .text_size(px(match self.settings.table.font_size {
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
            .children(if self.show_help {
                Some(self.render_help(entity.clone(), cx))
            } else {
                None
            })
            .children(if self.show_settings {
                Some(self.render_settings(entity.clone(), cx))
            } else {
                None
            })
            .children(if self.show_export_menu {
                Some(self.render_export_menu(entity.clone(), cx))
            } else {
                None
            })
            .children(if self.show_palette {
                Some(self.render_palette(entity.clone()))
            } else {
                None
            })
            .children(if self.context_menu.is_some() {
                Some(self.render_context_menu(entity.clone(), cx))
            } else {
                None
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                if paths.paths().is_empty() {
                    return;
                }
                if this.loaded {
                    // A trace is open: let the user choose replace or merge.
                    this.pending_drop = Some(paths.paths().to_vec());
                    cx.notify();
                } else {
                    this.open_paths(paths.paths(), cx);
                }
            }))
            .on_key_down(cx.listener(Self::on_root_key_down))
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
        if self.settings_pending {
            self.settings.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ExportFormat, QueryMatcher, Settings, SortColumn, SyslumenApp, Tab, contains_ci,
        csv_escape,
        follow::near_bottom,
        json_escape, markdown_escape, timeline_window,
        trace_ops::{self, first_arg, process_names},
        write_export,
    };

    #[test]
    fn time_per_executable_groups_by_process_name() {
        let text = "1 10:00:00.000000 execve(\"/usr/bin/sh\", [\"sh\"], 0x0) = 0 <0.000001>\n\
                    1 10:00:00.000010 read(3, \"x\", 1) = 1 <0.000010>\n\
                    2 10:00:00.000020 execve(\"/usr/bin/ls\", [\"ls\"], 0x0) = 0 <0.000002>\n\
                    2 10:00:00.000030 write(1, \"y\", 1) = 1 <0.000030>\n";
        let trace = syslumen::model::parse(text);
        let rows = trace_ops::time_per_executable(&trace);
        assert_eq!(rows.first().map(|row| row.0.as_str()), Some("ls"));
        assert_eq!(rows[0].1, 32_000, "ls: execve 2us + write 30us");
        assert_eq!(rows[0].2, 2);
        assert_eq!(rows[1].0, "sh");
        assert_eq!(rows[1].1, 11_000);
    }

    #[test]
    fn p99_duration_is_the_ninety_ninth_percentile() {
        let mut text = String::new();
        for index in 1..=100u64 {
            text.push_str(&format!(
                "1 10:00:00.000000 read(3, \"x\", 1) = 1 <0.000{:03}>\n",
                index
            ));
        }
        let trace = syslumen::model::parse(&text);
        let p99 = trace_ops::p99_duration(&trace);
        assert!(
            p99 >= 99_000,
            "p99 should sit in the slowest percentile: {p99}"
        );
        let empty = syslumen::model::parse("");
        assert_eq!(trace_ops::p99_duration(&empty), 0);
    }

    #[test]
    fn exec_names_come_from_the_last_execve() {
        assert_eq!(first_arg("\"/usr/bin/sh\", [\"sh\"]"), Some("/usr/bin/sh"));
        assert_eq!(first_arg("AT_FDCWD, \"/a\""), Some("AT_FDCWD"));
        // An escaped quote does not end the argument.
        assert_eq!(first_arg("\"a\\\"b\", x"), Some("a\\\"b"));
        let text = "1 10:00:00.000000 execve(\"/usr/bin/sh\", [\"sh\"], 0x0) = 0 <0.001>\n\
                    1 10:00:00.000100 execve(\"/usr/bin/ls\", [\"ls\"], 0x0) = 0 <0.001>\n\
                    2 10:00:00.000200 read(3, \"x\", 1) = 1 <0.000002>\n";
        let trace = syslumen::model::parse(text);
        let names = process_names(&trace);
        assert_eq!(names.get(&1).map(String::as_str), Some("ls"));
        assert_eq!(names.get(&2), None);
    }

    #[test]
    fn follow_jump_only_happens_at_the_bottom() {
        // Exactly at the bottom.
        assert!(near_bottom(500.0, 500.0, 24.0));
        // Within one row of it (the last row is partly visible).
        assert!(near_bottom(480.0, 500.0, 24.0));
        // Scrolled up: follow must not yank the view.
        assert!(!near_bottom(200.0, 500.0, 24.0));
        // Nothing to scroll.
        assert!(near_bottom(0.0, 0.0, 24.0));
    }

    #[test]
    fn csv_cells_are_escaped_and_sanitized() {
        assert_eq!(csv_escape("plain"), "plain");
        assert_eq!(csv_escape("a,b"), "\"a,b\"");
        assert_eq!(csv_escape("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_escape("line\nbreak"), "\"line\nbreak\"");
        assert_eq!(csv_escape("=cmd|' /C calc'!A0"), "'=cmd|' /C calc'!A0");
        assert_eq!(csv_escape("+SUM(A1)"), "'+SUM(A1)");
        assert_eq!(csv_escape("-2+3"), "'-2+3");
        assert_eq!(csv_escape("@import"), "'@import");
        assert_eq!(csv_escape("\tleading tab"), "'\tleading tab");
    }

    #[test]
    fn text_palette_meets_wcag_aa() {
        fn luminance(color: u32) -> f64 {
            let channel = |shift: u32| {
                let value = ((color >> shift) & 0xff) as f64 / 255.0;
                if value <= 0.039_28 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        }
        fn ratio(a: u32, b: u32) -> f64 {
            let (a, b) = (luminance(a), luminance(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        }
        for (name, palette) in [
            ("dark", &super::theme::DARK),
            ("light", &super::theme::LIGHT),
            ("high contrast", &super::theme::HIGH_CONTRAST),
        ] {
            for (foreground, background, label) in [
                (palette.text, palette.bg, "text on bg"),
                (palette.text, palette.panel, "text on panel"),
                (palette.muted, palette.bg, "muted on bg"),
                (palette.muted, palette.panel, "muted on panel"),
                (palette.muted, palette.selected, "muted on selected"),
                (palette.error_text, palette.bg, "error on bg"),
                (palette.error_text, palette.error_bg, "error on error bg"),
                (palette.accent, palette.bg, "accent on bg"),
                (palette.accent, palette.panel, "accent on panel"),
                (palette.warning, palette.warning_bg, "warning on warning bg"),
                (palette.text, palette.selected, "text on selected"),
                (palette.text, palette.surface, "text on surface"),
                (palette.muted, palette.row_alt, "muted on row alt"),
                (palette.muted, palette.canvas, "muted on canvas"),
                (palette.warning, palette.bg, "warning on bg"),
                (palette.error_text, palette.selected, "error on selected"),
                (
                    palette.accent_soft,
                    palette.accent_bg,
                    "accent text on accent bg",
                ),
                (palette.cat_file, palette.bg, "file category on bg"),
                (palette.cat_net, palette.bg, "net category on bg"),
                (palette.cat_mem, palette.bg, "memory category on bg"),
                (palette.cat_lock, palette.bg, "lock category on bg"),
            ] {
                let value = ratio(foreground, background);
                assert!(
                    value >= 4.5,
                    "{name}: {label} {foreground:06x} on {background:06x} is {value:.2}:1, below WCAG AA"
                );
            }
        }
    }

    #[test]
    fn export_cells_escape_per_format() {
        assert_eq!(json_escape("a\"b\\c\nd"), "a\\\"b\\\\c\\nd");
        assert_eq!(markdown_escape("a|b\nc"), "a\\|b c");
    }

    #[gpui::test]
    fn renders_overlays(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        let handle = gpui::AnyWindowHandle::from(window);
        for overlay in 0..4 {
            window
                .update(cx, |app, _, _| {
                    app.show_help = overlay == 0;
                    app.show_settings = overlay == 1;
                    app.show_export_menu = overlay == 2;
                    app.context_menu = (overlay == 3).then_some((0, 40.0, 40.0));
                })
                .unwrap();
            cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
                .unwrap();
        }
    }

    #[gpui::test]
    fn incremental_filter_matches_a_full_rebuild(cx: &mut gpui::TestAppContext) {
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        window
            .update(cx, |app, _, _| {
                for query in [
                    "o",
                    "op",
                    "open",
                    "openat",
                    "openat ",
                    "openat r",
                    "openat -",
                    "openat -r",
                    "openat -rea",
                    "openat -read",
                    "re:o",
                    "re:op",
                    "re:open",
                    "read",
                    "rea",
                    "read",
                ] {
                    app.query = query.to_owned();
                    app.errors_only = query.starts_with("re");
                    app.apply_filter();
                    let incremental = app.visible.clone();
                    app.last_filter = None;
                    app.apply_filter();
                    assert_eq!(incremental, app.visible, "query {query:?}");
                }
                app.query.clear();
                app.errors_only = false;
                for index in [2, 0] {
                    app.min_duration_index = index;
                    app.apply_filter();
                    let incremental = app.visible.clone();
                    app.last_filter = None;
                    app.apply_filter();
                    assert_eq!(incremental, app.visible, "duration index {index}");
                }
            })
            .unwrap();
    }

    #[gpui::test]
    fn dragging_a_column_handle_resizes_it(cx: &mut gpui::TestAppContext) {
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        let handle = gpui::AnyWindowHandle::from(window);
        let before = window
            .update(cx, |app, _, _| app.settings.table.column_widths[0])
            .unwrap();
        let mut visual = gpui::VisualTestContext::from_window(handle, cx);
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let bounds = visual
            .debug_bounds("resize-0")
            .expect("the time column resize handle is rendered");
        let start = bounds.center();
        let end = start + gpui::point(gpui::px(30.), gpui::px(0.));
        visual.simulate_mouse_down(start, gpui::MouseButton::Left, gpui::Modifiers::default());
        visual.simulate_mouse_move(end, gpui::MouseButton::Left, gpui::Modifiers::default());
        visual.simulate_mouse_up(end, gpui::MouseButton::Left, gpui::Modifiers::default());
        drop(visual);
        let after = window
            .update(cx, |app, _, _| app.settings.table.column_widths[0])
            .unwrap();
        assert!(
            after > before,
            "drag widened the column: {before} -> {after}"
        );
    }

    #[gpui::test]
    fn settings_chips_apply_their_value(cx: &mut gpui::TestAppContext) {
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(None, "no trace", Tab::Events, None, false, None, cx)
        });
        let handle = gpui::AnyWindowHandle::from(window);
        window
            .update(cx, |app, _, _| app.show_settings = true)
            .unwrap();
        let mut visual = gpui::VisualTestContext::from_window(handle, cx);
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let bounds = visual
            .debug_bounds("font-large")
            .expect("the font size chip is rendered");
        visual.simulate_click(bounds.center(), gpui::Modifiers::default());
        drop(visual);
        window
            .update(cx, |app, _, _| {
                assert_eq!(app.settings.table.font_size, 2);
            })
            .unwrap();
    }

    #[gpui::test]
    fn table_columns_can_be_hidden_and_reordered(cx: &mut gpui::TestAppContext) {
        use crate::settings::ColumnId;

        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(None, "no trace", Tab::Events, None, false, None, cx)
        });
        let handle = gpui::AnyWindowHandle::from(window);
        window
            .update(cx, |app, _, _| {
                app.show_settings = true;
                // Only the columns section renders, so its chips are in view.
                app.settings_search = "table columns".to_owned();
            })
            .unwrap();
        let mut visual = gpui::VisualTestContext::from_window(handle, cx);
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let click = |visual: &mut gpui::VisualTestContext, selector: &'static str| {
            let bounds = visual.debug_bounds(selector).expect("the chip is rendered");
            visual.simulate_click(bounds.center(), gpui::Modifiers::default());
            visual.update(|window, cx| window.draw(cx).clear(cx));
        };
        click(&mut visual, "column-pid"); // hide pid
        click(&mut visual, "column-time-right"); // move time one step right
        drop(visual);
        window
            .update(cx, |app, _, _| {
                assert!(!app.settings.table.columns.contains(&ColumnId::Pid));
                let columns = app.settings.table.visible_columns();
                assert_eq!(columns[0], ColumnId::Syscall);
                assert_eq!(columns[1], ColumnId::Time);
            })
            .unwrap();
    }

    #[gpui::test]
    fn selecting_an_event_syncs_the_note_buffer(cx: &mut gpui::TestAppContext) {
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        window
            .update(cx, |app, _, cx| {
                std::sync::Arc::make_mut(&mut app.notes).insert(3, "slow call".to_owned());
                app.select_event(3, cx);
                assert_eq!(app.selected, Some(3));
                assert_eq!(app.note_buffer, "slow call");
                app.select_event(0, cx);
                assert_eq!(app.selected, Some(0));
                assert!(app.note_buffer.is_empty());
            })
            .unwrap();
    }

    #[gpui::test]
    fn renders_the_sequence_diff(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let text = include_str!("../../samples/demo.log");
        let altered: String = text
            .lines()
            .enumerate()
            .filter(|(index, _)| index % 40 != 0)
            .map(|(_, line)| line)
            .collect::<Vec<_>>()
            .join("\n");
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(
                Some(syslumen::model::parse(text)),
                "demo.log",
                Tab::Diff,
                None,
                false,
                None,
                cx,
            )
        });
        let handle = gpui::AnyWindowHandle::from(window);
        window
            .update(cx, |app, _, _| {
                app.set_compare(syslumen::model::parse(&altered), "altered.log");
            })
            .unwrap();
        // The first frame starts the background diff; the second shows it.
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        window
            .update(cx, |app, _, _| {
                let data = app.diff_data().expect("diff data");
                assert!(!data.rows.is_empty());
                assert!(
                    data.sequence
                        .iter()
                        .any(|line| matches!(line, super::DiffLine::Removed { .. }))
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn resetting_settings_restores_defaults(cx: &mut gpui::TestAppContext) {
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(None, "no trace", Tab::Events, None, false, None, cx)
        });
        window
            .update(cx, |app, _, _| {
                app.settings.table.font_size = 3;
                app.settings.colors.theme = super::Theme::Light;
                app.settings
                    .keymap
                    .insert("errors".to_owned(), "q".to_owned());
                app.reset_all_settings();
                assert_eq!(app.settings.table.font_size, 1);
                assert_eq!(app.settings.colors.theme, super::Theme::Dark);
                assert!(app.settings.keymap.is_empty());
            })
            .unwrap();
    }

    #[gpui::test]
    fn cli_filter_narrows_the_table(cx: &mut gpui::TestAppContext) {
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        window
            .update(cx, |app, _, _| {
                let all = app.visible.len();
                app.set_filter("openat", false, None);
                assert!(app.visible.len() < all);
                assert!(app.visible.iter().all(|&index| {
                    app.trace.events[index as usize]
                        .name
                        .as_str(app.trace.text.as_str())
                        == "openat"
                }));
                app.set_filter("", true, None);
                assert!(app.errors_only);
                assert!(app.visible.iter().all(|&index| {
                    app.trace.events[index as usize]
                        .flags
                        .contains(super::EventFlags::ERROR)
                }));
                app.set_filter("", false, Some(1000));
                assert_eq!(app.custom_duration, Some(1_000_000));
            })
            .unwrap();
    }

    #[gpui::test]
    fn follow_appends_new_events(cx: &mut gpui::TestAppContext) {
        use std::io::Write as _;

        // A private directory: the follow loop reads the real file length.
        let dir = std::env::temp_dir().join(format!("syslumen-follow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("follow.log");
        std::fs::write(
            &path,
            "1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3\n",
        )
        .unwrap();
        let trace = syslumen::model::parse_file(&path).unwrap();
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(
                Some(trace),
                path.to_str().unwrap(),
                Tab::Events,
                None,
                false,
                None,
                cx,
            )
        });
        window
            .update(cx, |app, _, cx| {
                // start_follow assumes follow mode is already on (toggle_follow
                // normally flips it).
                app.follow = true;
                app.start_follow(path.clone(), cx);
            })
            .unwrap();

        // Append two events and let the 500 ms poll tick once.
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        writeln!(file, "1 10:00:00.000010 read(3, \"x\", 1) = 1").unwrap();
        writeln!(file, "1 10:00:00.000020 write(3, \"y\", 1) = 1").unwrap();
        drop(file);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
        cx.run_until_parked();

        window
            .update(cx, |app, _, cx| {
                assert_eq!(
                    app.trace.events.len(),
                    3,
                    "follow must append the new events"
                );
                assert_eq!(app.visible.len(), 3, "the table must grow with the trace");
                app.toggle_follow(cx); // stop the poll loop
            })
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn renders_the_flame_graph(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let text = "\
1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000004>
 > /lib/libc.so.6(open64+0x3b) [0x7f1]
 > /bin/cat(main+0x1a) [0x5501]
1 10:00:00.000010 read(3, \"x\", 1) = 1 <0.000002>
 > /lib/libc.so.6(read+0x10) [0x7f2]
 > /bin/cat(main+0x1a) [0x5501]
";
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(
                Some(syslumen::model::parse(text)),
                "stacks.log",
                Tab::Flame,
                None,
                false,
                None,
                cx,
            )
        });
        let handle = gpui::AnyWindowHandle::from(window);
        // The first frame starts the background build; the second shows it.
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        window
            .update(cx, |app, _, _| {
                let generation = app.trace_generation;
                let data = app
                    .flame
                    .ready(&generation)
                    .expect("the flame graph was built");
                assert_eq!(data.total_ns, 6_000);
                assert_eq!(data.stacks, 2);
                assert_eq!(data.tree.len(), 1);
            })
            .unwrap();
    }

    #[gpui::test]
    fn renders_empty_states(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(
                Some(syslumen::model::parse("")),
                "empty.log",
                Tab::Timeline,
                None,
                false,
                None,
                cx,
            )
        });
        for tab in [Tab::Timeline, Tab::Summary] {
            window
                .update(cx, |app, _, _| {
                    app.tab = tab;
                    app.apply_filter();
                })
                .unwrap();
            cx.update_window(gpui::AnyWindowHandle::from(window), |_, window, cx| {
                window.draw(cx).clear(cx)
            })
            .unwrap();
        }
    }

    #[gpui::test]
    fn renders_every_tab(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        for tab in [
            Tab::Events,
            Tab::Timeline,
            Tab::Summary,
            Tab::Diff,
            Tab::Flame,
        ] {
            window
                .update(cx, |app, _, _| {
                    app.tab = tab;
                    app.apply_filter();
                })
                .unwrap();
            cx.update_window(gpui::AnyWindowHandle::from(window), |_, window, cx| {
                window.draw(cx).clear(cx)
            })
            .unwrap();
        }

        window
            .update(cx, |app, window, _| {
                app.query = "openat".to_owned();
                app.apply_filter();
                assert!(!app.visible.is_empty());
                for &index in app.visible.iter() {
                    let event = &app.trace.events[index as usize];
                    assert!(
                        event
                            .name
                            .as_str(app.trace.text.as_str())
                            .contains("openat")
                    );
                }

                app.query.clear();
                app.sort = Some((SortColumn::Duration, false));
                app.apply_filter();
                let durations: Vec<u64> = app
                    .visible
                    .iter()
                    .map(|&index| app.trace.events[index as usize].dur_ns.unwrap_or(0))
                    .collect();
                assert!(durations.windows(2).all(|pair| pair[0] >= pair[1]));

                let mut csv = Vec::new();
                write_export(
                    &mut csv,
                    ExportFormat::Csv,
                    "demo.log",
                    &app.trace,
                    &app.visible,
                )
                .unwrap();
                let csv = String::from_utf8(csv).unwrap();
                assert!(csv.starts_with("time,pid,syscall,args,result,duration_ns,raw\n"));
                assert_eq!(csv.lines().count(), app.visible.len() + 1);
                let errno_total: usize = app.errno_counts.iter().map(|(_, count)| count).sum();
                assert_eq!(
                    errno_total,
                    app.trace
                        .events
                        .iter()
                        .filter(|event| matches!(event.ret, syslumen::model::Ret::Errno(_)))
                        .count()
                );
                assert!(app.slowest.len() <= 10);
                assert!(app.slowest.windows(2).all(|pair| {
                    app.trace.events[pair[0] as usize].dur_ns
                        >= app.trace.events[pair[1] as usize].dur_ns
                }));
                // The test window has a different size; do not persist it.
                assert_eq!(
                    app.settings.window.width,
                    window.bounds().size.width.as_f32()
                );
                app.settings_pending = false;
            })
            .unwrap();
    }

    #[test]
    fn export_format_snapshot() {
        let trace = syslumen::model::parse("1 10:00:00.000000 read(3, \"x\", 1) = 1 <0.000002>\n");
        let indices = [0u32];

        let mut csv = Vec::new();
        write_export(&mut csv, ExportFormat::Csv, "t.log", &trace, &indices).unwrap();
        assert_eq!(
            String::from_utf8(csv).unwrap(),
            r#"time,pid,syscall,args,result,duration_ns,raw
10:00:00.000,1,read,"3, ""x"", 1",1,2000,"1 10:00:00.000000 read(3, ""x"", 1) = 1 <0.000002>"
"#
        );

        let mut json = Vec::new();
        write_export(&mut json, ExportFormat::Json, "t.log", &trace, &indices).unwrap();
        assert_eq!(
            String::from_utf8(json).unwrap(),
            r#"[
  {"time":"10:00:00.000","pid":1,"syscall":"read","args":"3, \"x\", 1","result":"1","duration_ns":2000,"raw":"1 10:00:00.000000 read(3, \"x\", 1) = 1 <0.000002>"}
]
"#
        );

        let mut markdown = Vec::new();
        write_export(
            &mut markdown,
            ExportFormat::Markdown,
            "t.log",
            &trace,
            &indices,
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(markdown).unwrap(),
            r#"# t.log

1 of 1 events visible

| time | pid | syscall | args | result | duration |
|---|---|---|---|---|---|
| 10:00:00.000 | 1 | read | 3, "x", 1 | 1 | 2.0 us |
"#
        );
    }

    #[test]
    fn chrome_export_snapshot() {
        let trace = syslumen::model::parse("1 10:00:00.000000 read(3, \"x\", 1) = 1 <0.000002>\n");
        let mut chrome = Vec::new();
        write_export(
            &mut chrome,
            ExportFormat::ChromeTrace,
            "t.log",
            &trace,
            &[0u32],
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(chrome).unwrap(),
            r#"{"traceEvents":[
  {"name":"read","cat":"syscall","ph":"X","ts":36000000000.000,"dur":2.000,"pid":1,"tid":1,"args":{"result":"1","args":"3, \"x\", 1"}}
],"displayTimeUnit":"ms","metadata":{"source":"Syslumen"}}
"#
        );
    }

    #[test]
    fn export_writes_every_format() {
        let trace = syslumen::model::parse(
            "1 10:00:00.000000 openat(AT_FDCWD, \"/a,b<&>\", O_RDONLY) = 3 <0.000004>\n",
        );
        let indices = [0u32];

        let mut csv = Vec::new();
        write_export(&mut csv, ExportFormat::Csv, "t.log", &trace, &indices).unwrap();
        let csv = String::from_utf8(csv).unwrap();
        assert!(csv.starts_with("time,pid,syscall,args,result,duration_ns,raw\n"));
        assert!(csv.contains("openat"));
        assert_eq!(csv.lines().count(), 2);

        let mut json = Vec::new();
        write_export(&mut json, ExportFormat::Json, "t.log", &trace, &indices).unwrap();
        let json = String::from_utf8(json).unwrap();
        assert!(json.trim_start().starts_with('['));
        assert!(json.trim_end().ends_with(']'));
        assert!(json.contains("\"syscall\":\"openat\""));

        let mut markdown = Vec::new();
        write_export(
            &mut markdown,
            ExportFormat::Markdown,
            "t.log",
            &trace,
            &indices,
        )
        .unwrap();
        let markdown = String::from_utf8(markdown).unwrap();
        assert!(markdown.contains("| openat |"));

        let mut html = Vec::new();
        write_export(&mut html, ExportFormat::Html, "t.log", &trace, &indices).unwrap();
        let html = String::from_utf8(html).unwrap();
        assert!(html.starts_with("<!doctype html>"));
        // The report must not load anything from the network.
        assert!(html.contains("Content-Security-Policy"));
        assert!(html.contains("tr.hit td"));
        assert!(html.contains("classList.toggle('hit'"));
        assert!(html.contains("<td>openat</td>"));
        assert!(html.contains("&lt;&amp;&gt;"));
        assert!(!html.contains("<&>"));

        let mut chrome = Vec::new();
        write_export(
            &mut chrome,
            ExportFormat::ChromeTrace,
            "t.log",
            &trace,
            &indices,
        )
        .unwrap();
        let chrome: serde_json::Value =
            serde_json::from_slice(&chrome).expect("the Chrome trace export is valid JSON");
        let events = chrome["traceEvents"].as_array().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["name"], "openat");
        assert_eq!(events[0]["ph"], "X");
        assert_eq!(events[0]["pid"], 1);
        assert!(events[0]["dur"].as_f64().unwrap() > 0.0);
    }

    #[gpui::test]
    fn keyboard_shortcuts_update_state(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        let handle = gpui::AnyWindowHandle::from(window);
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        window
            .update(cx, |app, window, cx| window.focus(&app.root_focus, cx))
            .unwrap();

        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("e").unwrap());
        window
            .update(cx, |app, _, _| assert!(app.errors_only))
            .unwrap();

        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("2").unwrap());
        window
            .update(cx, |app, _, _| assert_eq!(app.tab, Tab::Timeline))
            .unwrap();

        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("1").unwrap());
        window
            .update(cx, |app, _, _| assert_eq!(app.tab, Tab::Events))
            .unwrap();
    }

    #[test]
    fn file_stamps_notice_a_change() {
        let path = std::env::temp_dir().join(format!("syslumen-stamp-{}.log", std::process::id()));
        std::fs::write(&path, "one\n").unwrap();
        let first = trace_ops::file_stamp(&path).expect("stamp of an existing file");
        std::fs::write(&path, "one\ntwo\n").unwrap();
        let second = trace_ops::file_stamp(&path).expect("stamp again");
        std::fs::remove_file(&path).unwrap();
        assert_ne!(first, second, "size and mtime feed the stamp");
        assert!(trace_ops::file_stamp(std::path::Path::new("/nonexistent/x")).is_none());
    }

    #[test]
    fn open_flags_are_decoded() {
        assert_eq!(
            trace_ops::decode_open_flags(0x241),
            "O_WRONLY|O_CREAT|O_TRUNC"
        );
        assert_eq!(trace_ops::decode_open_flags(0), "O_RDONLY");
        assert_eq!(
            trace_ops::decoded_flags("openat", "AT_FDCWD, \"/a\", 0x241, 0666").as_deref(),
            Some("O_WRONLY|O_CREAT|O_TRUNC")
        );
        assert_eq!(trace_ops::decoded_flags("read", "3, \"x\", 1"), None);
    }

    #[test]
    fn signals_and_access_modes_are_decoded() {
        assert_eq!(
            trace_ops::decoded_signal("kill", "1234, 15").as_deref(),
            Some("SIGTERM")
        );
        assert_eq!(
            trace_ops::decoded_signal("tgkill", "1234, 1234, 9").as_deref(),
            Some("SIGKILL")
        );
        assert_eq!(
            trace_ops::decoded_signal("kill", "1234, 0"),
            None,
            "signal 0 only probes the process"
        );
        assert_eq!(trace_ops::decoded_signal("read", "3, \"x\", 1"), None);
        assert_eq!(
            trace_ops::decoded_access_mode("access", "\"/etc\", 6").as_deref(),
            Some("R_OK|W_OK")
        );
        assert_eq!(
            trace_ops::decoded_access_mode("access", "\"/etc\", 0").as_deref(),
            Some("F_OK")
        );
        // Already symbolic: nothing to decode.
        assert_eq!(
            trace_ops::decoded_access_mode("access", "\"/etc\", R_OK"),
            None
        );
        // A faccessat2 mode is read at index 2, not the flags at index 3.
        assert_eq!(
            trace_ops::decoded_access_mode("faccessat2", "AT_FDCWD, \"/a\", 4, AT_EACCESS")
                .as_deref(),
            Some("R_OK")
        );
    }

    #[test]
    fn wall_time_separates_waiting_from_working() {
        let trace = syslumen::model::parse(
            "1 10:00:00.000000 futex(0x1, FUTEX_WAIT, 0, NULL) = 0 <0.000010>\n\
             1 10:00:00.000010 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000005>\n",
        );
        assert_eq!(trace_ops::wall_time(&trace), (10_000, 5_000));
    }

    #[test]
    fn repeated_failures_are_detected_as_loops() {
        let text = "1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = -1 ENOENT (No such file) <0.000001>\n\
                    1 10:00:00.000010 openat(AT_FDCWD, \"/a\", O_RDONLY) = -1 ENOENT (No such file) <0.000001>\n\
                    1 10:00:00.000020 openat(AT_FDCWD, \"/a\", O_RDONLY) = -1 ENOENT (No such file) <0.000001>\n\
                    1 10:00:00.000030 read(3, \"x\", 1) = 1 <0.000001>\n\
                    1 10:00:00.000040 read(3, \"x\", 1) = -1 EAGAIN (Try again) <0.000001>\n\
                    1 10:00:00.000050 read(3, \"x\", 1) = -1 EAGAIN (Try again) <0.000001>\n";
        let trace = syslumen::model::parse(text);
        let loops = trace_ops::retry_loops(&trace);
        assert_eq!(loops.len(), 1, "only the trio counts: {loops:?}");
        assert_eq!(loops[0].1, "openat");
        assert_eq!(loops[0].2, 3);
        assert_eq!(loops[0].3, 0, "the run starts at the first event");
    }

    #[test]
    fn repeated_failures_are_detected_as_loops_short() {
        // Two failures in a row are not a loop.
        let trace = syslumen::model::parse(
            "1 10:00:00.000000 read(3, \"x\", 1) = -1 EAGAIN (Try again) <0.000001>\n\
             1 10:00:00.000010 read(3, \"x\", 1) = -1 EAGAIN (Try again) <0.000001>\n",
        );
        assert!(trace_ops::retry_loops(&trace).is_empty());
    }

    #[test]
    fn syscall_categories_match_the_legend() {
        assert_eq!(SyslumenApp::category_of("read"), "I/O");
        assert_eq!(SyslumenApp::category_of("openat"), "file");
        assert_eq!(SyslumenApp::category_of("mmap"), "memory");
        assert_eq!(SyslumenApp::category_of("execve"), "process");
        assert_eq!(SyslumenApp::category_of("futex"), "sync");
        assert_eq!(SyslumenApp::category_of("socket"), "network");
        assert_eq!(SyslumenApp::category_of("something_else"), "other");
    }

    #[test]
    fn first_path_arg_skips_relative_arguments() {
        assert_eq!(
            trace_ops::first_path_arg("AT_FDCWD, \"/etc/ld.so.cache\", O_RDONLY"),
            Some("/etc/ld.so.cache")
        );
        assert_eq!(trace_ops::first_path_arg("3, \"x\", 1"), None);
        assert_eq!(
            trace_ops::first_path_arg("\"rel.txt\", \"/abs/file\""),
            Some("/abs/file")
        );
        assert_eq!(trace_ops::first_path_arg("no strings here"), None);
    }

    #[test]
    fn tab_names_round_trip() {
        for tab in [
            Tab::Events,
            Tab::Timeline,
            Tab::Summary,
            Tab::Diff,
            Tab::Flame,
        ] {
            assert_eq!(Tab::from_name(tab.name()), Some(tab));
        }
    }

    #[gpui::test]
    fn filter_history_moves_back_and_forward(cx: &mut gpui::TestAppContext) {
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        window
            .update(cx, |app, _, cx| {
                app.query = "open".to_owned();
                app.apply_filter();
                app.query = "read".to_owned();
                app.apply_filter();
                app.filter_history_back(cx);
                assert_eq!(app.query, "open");
                app.filter_history_back(cx);
                assert_eq!(app.query, "");
                app.filter_history_forward(cx);
                assert_eq!(app.query, "open");
                // Typing a new filter drops the redo entries.
                app.query = "write".to_owned();
                app.apply_filter();
                app.filter_history_forward(cx);
                assert_eq!(app.query, "write");
                // The sort is part of the history too.
                app.sort = Some((SortColumn::Duration, true));
                app.apply_filter();
                app.filter_history_back(cx);
                assert_eq!(app.sort, None, "the sort before the change is back");
            })
            .unwrap();
    }

    #[gpui::test]
    fn dropping_a_file_can_merge_it(cx: &mut gpui::TestAppContext) {
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        let path = std::env::temp_dir().join(format!("syslumen-merge-{}.log", std::process::id()));
        std::fs::write(
            &path,
            "1 10:00:00.500000 read(99, \"x\", 1) = 1 <0.000005>\n",
        )
        .unwrap();
        window
            .update(cx, |app, _, cx| {
                let before = app.trace.events.len();
                app.merge_paths_now(std::slice::from_ref(&path), cx);
                assert_eq!(
                    app.trace.events.len(),
                    before + 1,
                    "the dropped event is merged"
                );
                assert!(app.label.contains("demo.log + "), "{}", app.label);
                // The merged file is recorded as a source of the combined text.
                assert_eq!(app.sources.len(), 1);
                let (start, name) = app.sources[0].clone();
                assert_eq!(name, path.file_name().unwrap().to_str().unwrap());
                assert_eq!(
                    trace_ops::source_name(&app.sources, start),
                    Some(name.as_str())
                );
            })
            .unwrap();
        std::fs::remove_file(&path).unwrap();
    }

    #[gpui::test]
    fn every_tab_renders_at_two_times_scale(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        let handle = gpui::AnyWindowHandle::from(window);
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        cx.simulate_window_scale_factor_change(handle, 2.0);
        for tab in [
            Tab::Events,
            Tab::Timeline,
            Tab::Summary,
            Tab::Diff,
            Tab::Flame,
        ] {
            window.update(cx, |app, _, _| app.tab = tab).unwrap();
            cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
                .unwrap();
        }
    }

    #[gpui::test]
    fn the_command_palette_switches_tabs(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        let handle = gpui::AnyWindowHandle::from(window);
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        window
            .update(cx, |app, window, cx| window.focus(&app.root_focus, cx))
            .unwrap();

        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("ctrl-k").unwrap());
        window
            .update(cx, |app, _, _| assert!(app.show_palette))
            .unwrap();
        for key in ["s", "u", "m", "m", "a", "r", "y"] {
            cx.dispatch_keystroke(handle, gpui::Keystroke::parse(key).unwrap());
        }
        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("enter").unwrap());
        window
            .update(cx, |app, _, _| {
                assert!(!app.show_palette, "enter closes the palette");
                assert_eq!(app.tab, Tab::Summary);
            })
            .unwrap();
    }

    #[gpui::test]
    fn navigation_keys_jump(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        let handle = gpui::AnyWindowHandle::from(window);
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        window
            .update(cx, |app, window, cx| window.focus(&app.root_focus, cx))
            .unwrap();

        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("shift-g").unwrap());
        window
            .update(cx, |app, _, _| {
                assert_eq!(
                    app.selected,
                    Some(app.visible[app.visible.len() - 1] as usize)
                )
            })
            .unwrap();

        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("g").unwrap());
        window
            .update(cx, |app, _, _| {
                assert_eq!(app.selected, Some(app.visible[0] as usize))
            })
            .unwrap();

        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("pagedown").unwrap());
        window
            .update(cx, |app, _, _| {
                let expected = 20.min(app.visible.len() - 1);
                assert_eq!(app.selected, Some(app.visible[expected] as usize))
            })
            .unwrap();

        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("pageup").unwrap());
        window
            .update(cx, |app, _, _| {
                assert_eq!(app.selected, Some(app.visible[0] as usize))
            })
            .unwrap();
    }

    #[gpui::test]
    fn incremental_summary_and_visible_match_a_full_rebuild(cx: &mut gpui::TestAppContext) {
        let first = "1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000004>\n";
        let second = "1 10:00:00.000010 read(3, \"x\", 1) = -1 ENOENT <0.000002>\n";
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(
                Some(syslumen::model::parse(first)),
                "a.log",
                Tab::Events,
                None,
                false,
                None,
                cx,
            )
        });
        window
            .update(cx, |app, _, _| {
                let mut state = super::AppendState::from_trace(&app.trace, first.len());
                super::Arc::get_mut(&mut app.trace)
                    .unwrap()
                    .append(second, &mut state);
                app.extend_summary(1);
                assert_eq!(app.summary, app.trace.summary());
                app.extend_visible(1);
                assert_eq!(app.visible.len(), app.trace.events.len());
                assert_eq!(
                    app.lanes
                        .iter()
                        .map(|lane| lane.events.len())
                        .sum::<usize>(),
                    app.trace.events.len()
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn y_copies_the_selected_event(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        let handle = gpui::AnyWindowHandle::from(window);
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        window
            .update(cx, |app, window, cx| {
                window.focus(&app.root_focus, cx);
                app.selected = Some(3);
            })
            .unwrap();
        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("y").unwrap());
        window
            .update(cx, |app, _, cx| {
                assert!(app.copied);
                let expected = app.trace.events[3].raw.as_str(app.trace.text.as_str());
                let copied = cx.read_from_clipboard().and_then(|item| item.text());
                assert_eq!(copied.as_deref(), Some(expected));
            })
            .unwrap();
    }

    #[gpui::test]
    fn shortcuts_can_be_rebound(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        let handle = gpui::AnyWindowHandle::from(window);
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        window
            .update(cx, |app, window, cx| {
                window.focus(&app.root_focus, cx);
                app.settings
                    .keymap
                    .insert("errors".to_owned(), "q".to_owned());
            })
            .unwrap();

        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("e").unwrap());
        window
            .update(cx, |app, _, _| assert!(!app.errors_only))
            .unwrap();
        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("q").unwrap());
        window
            .update(cx, |app, _, _| assert!(app.errors_only))
            .unwrap();
    }

    #[gpui::test]
    fn ignores_modifier_only_keys_when_capturing(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        let handle = gpui::AnyWindowHandle::from(window);
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        window
            .update(cx, |app, window, cx| {
                window.focus(&app.root_focus, cx);
                app.show_settings = true;
                app.capturing_shortcut = Some("errors");
            })
            .unwrap();
        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("shift").unwrap());
        window
            .update(cx, |app, _, _| {
                assert!(!app.settings.keymap.contains_key("errors"));
                assert_eq!(app.capturing_shortcut, Some("errors"));
            })
            .unwrap();
    }

    #[gpui::test]
    fn imported_settings_apply(cx: &mut gpui::TestAppContext) {
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(None, "no trace", Tab::Events, None, false, None, cx)
        });
        window
            .update(cx, |app, _, cx| {
                let mut settings = Settings::default();
                settings.colors.theme = super::Theme::Light;
                settings.keymap.insert("errors".to_owned(), "q".to_owned());
                settings.table.font_size = 3;
                app.apply_imported_settings(settings, cx);
                assert_eq!(app.settings.colors.theme, super::Theme::Light);
                assert_eq!(
                    app.settings.keymap.get("errors").map(String::as_str),
                    Some("q")
                );
                assert_eq!(app.settings.table.font_size, 3);
            })
            .unwrap();
    }

    #[gpui::test]
    fn settings_search_filters_and_clears(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(None, "no trace", Tab::Events, None, false, None, cx)
        });
        let handle = gpui::AnyWindowHandle::from(window);
        window
            .update(cx, |app, _, _| app.show_settings = true)
            .unwrap();
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        window
            .update(cx, |app, window, cx| {
                window.focus(&app.settings_search_focus, cx)
            })
            .unwrap();
        for key in ["t", "h", "e", "m", "e"] {
            cx.dispatch_keystroke(handle, gpui::Keystroke::parse(key).unwrap());
        }
        window
            .update(cx, |app, _, _| assert_eq!(app.settings_search, "theme"))
            .unwrap();
        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("backspace").unwrap());
        window
            .update(cx, |app, _, _| assert_eq!(app.settings_search, "them"))
            .unwrap();
        // Escape closes the modal and forgets the search.
        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("escape").unwrap());
        window
            .update(cx, |app, _, _| {
                assert!(!app.show_settings);
                assert!(app.settings_search.is_empty());
            })
            .unwrap();
    }

    #[gpui::test]
    fn opening_a_file_clears_the_progress(cx: &mut gpui::TestAppContext) {
        let path = std::env::temp_dir().join(format!(
            "syslumen-open-{}-{}.log",
            std::process::id(),
            std::thread::current().name().unwrap_or("test")
        ));
        std::fs::write(&path, include_str!("../../samples/demo.log")).unwrap();
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(None, "no trace", Tab::Events, None, false, None, cx)
        });
        window
            .update(cx, |app, _, cx| {
                app.open_paths_now(std::slice::from_ref(&path), cx)
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |app, _, _| {
                assert!(app.loaded);
                assert!(app.parse_control.is_none());
                assert!(!app.loading);
                assert!(!app.trace.events.is_empty());
            })
            .unwrap();
        std::fs::remove_file(&path).unwrap();
    }

    #[gpui::test]
    fn cancelling_an_open_discards_it(cx: &mut gpui::TestAppContext) {
        let path = std::env::temp_dir().join(format!(
            "syslumen-cancel-{}-{}.log",
            std::process::id(),
            std::thread::current().name().unwrap_or("test")
        ));
        let mut text = String::new();
        for i in 0..2_000u32 {
            text.push_str(&format!(
                "1 10:00:00.{:06} read(3, \"x\", 1) = 1 <0.000001>\n",
                i % 1_000_000
            ));
        }
        std::fs::write(&path, text).unwrap();
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(None, "no trace", Tab::Events, None, false, None, cx)
        });
        window
            .update(cx, |app, _, cx| {
                app.open_paths_now(std::slice::from_ref(&path), cx);
                // Cancelled before the background parse gets to run.
                app.parse_control.as_ref().unwrap().cancel();
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |app, _, _| {
                assert!(!app.loaded);
                assert!(app.parse_control.is_none());
            })
            .unwrap();
        std::fs::remove_file(&path).unwrap();
    }

    #[gpui::test]
    fn export_is_disabled_without_visible_events(cx: &mut gpui::TestAppContext) {
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        window
            .update(cx, |app, _, cx| {
                app.query = "definitely-no-such-syscall".into();
                app.apply_filter();
                assert!(app.visible.is_empty());
                app.open_export_menu(cx);
                assert!(!app.show_export_menu);
                assert!(app.status.is_some());
            })
            .unwrap();
    }

    #[gpui::test]
    fn keyboard_shortcuts_drive_the_app(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        let handle = gpui::AnyWindowHandle::from(window);
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        window
            .update(cx, |app, window, cx| window.focus(&app.root_focus, cx))
            .unwrap();
        let press = |cx: &mut gpui::TestAppContext, key: &'static str| {
            cx.dispatch_keystroke(handle, gpui::Keystroke::parse(key).unwrap());
        };

        press(cx, "j");
        window
            .update(cx, |app, _, _| assert_eq!(app.selected, Some(0)))
            .unwrap();
        press(cx, "j");
        window
            .update(cx, |app, _, _| assert_eq!(app.selected, Some(1)))
            .unwrap();
        press(cx, "k");
        window
            .update(cx, |app, _, _| assert_eq!(app.selected, Some(0)))
            .unwrap();
        press(cx, "end");
        window
            .update(cx, |app, _, _| {
                assert_eq!(app.selected, Some(app.visible.len() - 1))
            })
            .unwrap();
        press(cx, "home");
        press(cx, "escape");
        window
            .update(cx, |app, _, _| assert_eq!(app.selected, None))
            .unwrap();

        for key in ["e", "x", "i"] {
            press(cx, key);
        }
        window
            .update(cx, |app, _, _| {
                assert!(app.errors_only && app.bookmarked_only && app.notes_only)
            })
            .unwrap();

        for (key, tab) in [
            ("2", Tab::Timeline),
            ("3", Tab::Summary),
            ("4", Tab::Diff),
            ("5", Tab::Flame),
            ("1", Tab::Events),
        ] {
            press(cx, key);
            window
                .update(cx, |app, _, _| assert_eq!(app.tab, tab))
                .unwrap();
        }
        cx.run_until_parked();

        press(cx, "s");
        window
            .update(cx, |app, _, _| assert!(app.show_settings))
            .unwrap();
        press(cx, "escape");
        window
            .update(cx, |app, _, _| assert!(!app.show_settings))
            .unwrap();
        press(cx, "/");
        window
            .update(cx, |app, window, _| assert!(app.focus.is_focused(window)))
            .unwrap();
        press(cx, "escape");
        press(cx, "?");
        window
            .update(cx, |app, _, _| assert!(app.show_help))
            .unwrap();
        press(cx, "escape");
        window
            .update(cx, |app, _, _| assert!(!app.show_help))
            .unwrap();
    }

    #[gpui::test]
    fn captures_a_new_shortcut(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        let handle = gpui::AnyWindowHandle::from(window);
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        window
            .update(cx, |app, window, cx| {
                window.focus(&app.root_focus, cx);
                app.show_settings = true;
                app.capturing_shortcut = Some("errors");
            })
            .unwrap();
        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("q").unwrap());
        window
            .update(cx, |app, _, _| {
                assert_eq!(
                    app.settings.keymap.get("errors").map(String::as_str),
                    Some("q")
                );
                assert!(app.capturing_shortcut.is_none());
            })
            .unwrap();
    }

    #[gpui::test]
    fn export_menu_sets_the_format(cx: &mut gpui::TestAppContext) {
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(None, "no trace", Tab::Events, None, false, None, cx)
        });
        window
            .update(cx, |app, _, _| {
                app.show_export_menu = true;
                app.set_export_format(ExportFormat::Html);
                assert_eq!(app.settings.export_format, ExportFormat::Html);
                assert!(!app.show_export_menu);
            })
            .unwrap();
    }

    #[gpui::test]
    fn go_home_clears_the_trace(cx: &mut gpui::TestAppContext) {
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        window
            .update(cx, |app, _, cx| {
                assert!(app.loaded);
                app.go_home(cx);
                assert!(!app.loaded);
                assert!(app.trace.events.is_empty());
                assert!(app.visible.is_empty());
                assert!(app.summary.by_name.is_empty());
                assert_eq!(app.label, "no trace open");
            })
            .unwrap();
    }

    #[gpui::test]
    fn note_input_does_not_trigger_shortcuts(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        let handle = gpui::AnyWindowHandle::from(window);
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        window
            .update(cx, |app, window, cx| {
                app.selected = Some(0);
                window.focus(&app.note_focus, cx);
            })
            .unwrap();
        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("e").unwrap());
        window
            .update(cx, |app, _, _| {
                assert!(
                    !app.errors_only,
                    "typing in the note must not toggle filters"
                )
            })
            .unwrap();
    }

    #[gpui::test]
    fn modals_swallow_shortcuts(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "demo.log", Tab::Events, None, false, None, cx)
        });
        let handle = gpui::AnyWindowHandle::from(window);
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        window
            .update(cx, |app, window, cx| window.focus(&app.root_focus, cx))
            .unwrap();

        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("s").unwrap());
        window
            .update(cx, |app, _, _| assert!(app.show_settings))
            .unwrap();

        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("e").unwrap());
        window
            .update(cx, |app, _, _| {
                assert!(!app.errors_only, "an open modal must swallow shortcuts")
            })
            .unwrap();

        cx.dispatch_keystroke(handle, gpui::Keystroke::parse("escape").unwrap());
        window
            .update(cx, |app, _, _| assert!(!app.show_settings))
            .unwrap();
    }

    #[gpui::test]
    fn resets_columns_and_the_table(cx: &mut gpui::TestAppContext) {
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(None, "no trace", Tab::Events, None, false, None, cx)
        });
        window
            .update(cx, |app, _, _| {
                app.settings.table.column_widths = [300.0, 300.0, 300.0, 300.0, 300.0];
                app.settings.table.detail_width = 700.0;
                app.reset_layout();
                assert_eq!(app.settings.table.detail_width, 320.0);
                app.settings.table.column_widths = [300.0, 300.0, 300.0, 300.0, 300.0];
                app.query = "openat".to_owned();
                app.sort = Some((SortColumn::Duration, false));
                app.reset_columns();
                assert_eq!(
                    app.settings.table.column_widths,
                    crate::settings::DEFAULT_COLUMN_WIDTHS
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn resizes_columns_within_limits(cx: &mut gpui::TestAppContext) {
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(None, "no trace", Tab::Events, None, false, None, cx)
        });
        window
            .update(cx, |app, _, _| {
                app.settings.table.column_widths[0] = 100.0;
                app.resize_by(0, 20.0, None);
                assert_eq!(app.settings.table.column_widths[0], 120.0);
                app.resize_by(0, -10_000.0, None);
                assert_eq!(app.settings.table.column_widths[0], 40.0);
                app.resize_by(0, 10_000.0, None);
                assert_eq!(app.settings.table.column_widths[0], super::MAX_COLUMN_WIDTH);
                // A limit keeps the args column from being squeezed away.
                app.settings.table.column_widths = crate::settings::DEFAULT_COLUMN_WIDTHS;
                let limit = super::column_limit(
                    942.0,
                    &app.settings.table.column_widths,
                    app.settings.table.args_width,
                    0,
                    &app.settings.table.visible_columns(),
                );
                app.resize_by(0, 10_000.0, Some(limit));
                assert_eq!(app.settings.table.column_widths[0], limit);
                let total: f32 = app.settings.table.column_widths.iter().sum::<f32>()
                    + app.settings.table.args_width;
                assert!(total <= super::available_width(942.0, 6) + 0.01);
                // Args itself can be dragged too, but never below its minimum.
                app.settings.table.args_width = 464.0;
                app.resize_by(5, 30.0, None);
                assert_eq!(app.settings.table.args_width, 494.0);
                app.resize_by(5, -10_000.0, None);
                assert_eq!(app.settings.table.args_width, super::ARGS_MIN_WIDTH);
                assert!(
                    super::column_limit(
                        200.0,
                        &crate::settings::DEFAULT_COLUMN_WIDTHS,
                        400.0,
                        0,
                        &crate::settings::ColumnId::ALL,
                    ) >= 40.0
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn custom_duration_filters_events(cx: &mut gpui::TestAppContext) {
        let trace = syslumen::model::parse(
            "1 10:00:00.000000 read(3, \"x\", 1) = 1 <0.000010>\n1 10:00:00.000010 write(3, \"x\", 1) = 1 <0.000100>\n",
        );
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "a.log", Tab::Events, None, false, None, cx)
        });
        window
            .update(cx, |app, _, _| {
                assert_eq!(app.visible.len(), 2);
                app.custom_duration = Some(50_000);
                app.apply_filter();
                assert_eq!(app.visible.len(), 1);
                app.custom_duration = None;
                app.apply_filter();
                assert_eq!(app.visible.len(), 2);
            })
            .unwrap();
    }

    #[gpui::test]
    fn maps_timeline_position_to_time(cx: &mut gpui::TestAppContext) {
        let trace = syslumen::model::parse(
            "1 10:00:00.000000 read(3, \"x\", 1) = 1 <0.000002>\n1 10:00:00.000500 write(3, \"x\", 1) = 1 <0.000002>\n",
        );
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "a.log", Tab::Timeline, None, false, None, cx)
        });
        window
            .update(cx, |app, _, _| {
                let t0 = app.trace.events[0].t_ns as f64;
                app.timeline_geometry
                    .set((0.0, 100.0, t0, t0 + 1_000_000.0));
                assert_eq!(
                    app.hovered_at(gpui::point(gpui::px(0.), gpui::px(10.))),
                    Some(0)
                );
                assert_eq!(
                    app.hovered_at(gpui::point(gpui::px(50.), gpui::px(10.))),
                    Some(1)
                );
                assert_eq!(
                    app.hovered_at(gpui::point(gpui::px(101.), gpui::px(10.))),
                    None
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn finds_the_nearest_timeline_event(cx: &mut gpui::TestAppContext) {
        let trace = syslumen::model::parse(
            "1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000004>\n1 10:00:00.001000 read(3, \"x\", 1) = 1 <0.000002>\n",
        );
        let second = trace.events[1].t_ns as f64;
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(trace), "a.log", Tab::Timeline, None, false, None, cx)
        });
        window
            .update(cx, |app, _, _| {
                assert_eq!(app.nearest_event(second), Some(1));
                assert_eq!(app.nearest_event(second - 1.0), Some(1));
                assert_eq!(app.nearest_event(0.0), Some(0));
                // A sorted view keeps the linear fallback correct.
                app.sort = Some((SortColumn::Time, true));
                app.apply_filter();
                assert_eq!(app.nearest_event(second), Some(1));
                assert_eq!(app.nearest_event(0.0), Some(0));
            })
            .unwrap();
    }

    #[gpui::test]
    fn rejects_traces_over_the_span_limit(cx: &mut gpui::TestAppContext) {
        let path = std::env::temp_dir().join(format!("syslumen-over4g-{}.log", std::process::id()));
        let file = std::fs::File::create(&path).unwrap();
        // Sparse: past the 4 GB span limit, no disk blocks.
        file.set_len(4_300_000_000).unwrap();
        drop(file);
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(None, "no trace", Tab::Events, None, false, None, cx)
        });
        window
            .update(cx, |app, _, cx| {
                app.open_paths(std::slice::from_ref(&path), cx);
                assert!(app.pending_open.is_none());
                assert!(matches!(app.error, Some(super::AppError::File { .. })));
                app.error = None;
            })
            .unwrap();
        std::fs::remove_file(&path).unwrap();
    }

    #[gpui::test]
    fn warns_before_opening_huge_traces(cx: &mut gpui::TestAppContext) {
        let path = std::env::temp_dir().join(format!("syslumen-huge-{}.log", std::process::id()));
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(1_600_000_000).unwrap();
        drop(file);
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(None, "no trace", Tab::Events, None, false, None, cx)
        });
        window
            .update(cx, |app, _, cx| {
                app.open_paths(std::slice::from_ref(&path), cx);
                assert!(app.pending_open.is_some());
                assert!(!app.loaded);
                app.pending_open = None;
            })
            .unwrap();
        std::fs::remove_file(&path).unwrap();
    }

    #[gpui::test]
    fn finds_the_first_sequence_difference(cx: &mut gpui::TestAppContext) {
        let base = syslumen::model::parse(
            "1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000004>\n1 10:00:00.000010 read(3, \"x\", 1) = 1 <0.000002>\n",
        );
        let other = syslumen::model::parse(
            "1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000004>\n1 10:00:00.000010 write(3, \"x\", 1) = 1 <0.000002>\n",
        );
        let window = cx.add_window(|_, cx| {
            SyslumenApp::new(Some(base), "a.log", Tab::Diff, None, false, None, cx)
        });
        window
            .update(cx, |app, _, _| {
                app.compare = Some(std::sync::Arc::new(other));
                let (index, a, b) = app.sequence_divergence().unwrap();
                assert_eq!(index, 1);
                assert!(a.starts_with("read"));
                assert!(b.starts_with("write"));
            })
            .unwrap();
    }

    #[test]
    fn field_and_negated_filters() {
        let trace = syslumen::model::parse(
            "1234 10:00:00.000000 openat(AT_FDCWD, \"/etc/passwd\", O_RDONLY) = 3 <0.000004>\n1234 10:00:00.000010 read(3, \"x\", 1) = -1 ENOENT (No such file or directory) <0.000002>\n",
        );
        let text = trace.text.as_str();
        let open = &trace.events[0];
        let read = &trace.events[1];
        let hit = |query: &str, event: &super::Event| QueryMatcher::new(query).matches(event, text);

        assert!(hit("openat", open));
        assert!(hit("pid:1234", open));
        assert!(!hit("pid:9999", open));
        assert!(hit("syscall:open", open));
        assert!(hit("path:etc", open));
        assert!(!hit("path:etc", read));
        assert!(hit("errno:enoent", read));
        assert!(!hit("-openat", open));
        assert!(hit("openat -read", open));
        assert!(!hit("openat -AT_FDCWD", open));
        assert!(hit("re:^open.*$", open));
        assert!(!hit("re:^read$", open));
        assert!(hit("re:^read$", read));
        assert!(!hit("-re:open", open));
        assert!(hit("re:(?i)OPENAT", open));
    }

    #[test]
    fn boolean_and_numeric_query_syntax() {
        let trace = syslumen::model::parse(
            "1234 10:00:00.000000 openat(AT_FDCWD, \"/etc/passwd\", O_RDONLY) = 3 <0.000004>\n1234 10:00:00.000010 read(3, \"x\", 1) = 1 <0.002000>\n",
        );
        let text = trace.text.as_str();
        let open = &trace.events[0];
        let read = &trace.events[1];
        let hit = |query: &str, event: &super::Event| QueryMatcher::new(query).matches(event, text);

        // OR, implicit AND and parentheses.
        assert!(hit("openat or nope", open));
        assert!(!hit("openat or nope", read));
        assert!(hit("(openat or read) pid:1234", read));
        assert!(!hit("(openat or read) -pid:1234", read));
        assert!(hit("not openat", read));
        assert!(!hit("not openat", open));
        assert!(!hit("-(openat or read)", open));
        // AND binds tighter than OR: read OR (openat AND duration>1000us).
        assert!(!hit("read or openat duration>1000", open));
        assert!(hit("read or openat duration>1000", read));

        // Numeric comparisons: 4us for open, 2000us for read.
        assert!(!hit("duration>1000", open));
        assert!(hit("duration>1000", read));
        assert!(hit("duration<10", open));
        assert!(hit("duration>=2000", read));
        assert!(hit("-duration>1000", open));
        assert!(hit("pid=1234", open));
        assert!(!hit("pid=9999", open));
        // Text fields accept '=' as well as ':'.
        assert!(hit("path=/etc", open));
        assert!(hit("syscall=openat", open));
        assert!(!hit("syscall=openat", read));
    }

    #[test]
    fn every_palette_role_round_trips() {
        let mut palette = super::palette();
        for role in crate::app::theme::PALETTE_ROLES {
            assert!(palette.set(role, 0x123456), "role {role} unknown");
            assert_eq!(palette.get(role), Some(0x123456));
        }
        assert_eq!(palette.get("nope"), None);
    }

    #[test]
    fn parses_palette_overrides() {
        let map = std::collections::HashMap::from([
            ("accent".to_owned(), "#ff0000".to_owned()),
            ("bad".to_owned(), "zz".to_owned()),
        ]);
        let parsed = super::parse_palette_overrides(&map);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].1, 0xff0000);
    }

    #[test]
    fn fits_columns_into_the_window() {
        let widths = [400.0, 400.0, 400.0, 400.0, 400.0];
        let all = crate::settings::ColumnId::ALL;
        let (fitted, args) = super::fit_columns(widths, 400.0, 942.0, &all);
        let total: f32 = fitted.iter().sum::<f32>() + args;
        assert!(total <= super::available_width(942.0, 6) + 0.01);
        assert!(args >= super::ARGS_MIN_WIDTH);
        assert!(fitted.iter().all(|width| *width >= super::MIN_COLUMN_WIDTH));
        // A wide window keeps the stored widths.
        assert_eq!(
            super::fit_columns(widths, 400.0, 4000.0, &all),
            (widths, 400.0)
        );
        // Hidden columns keep a zero width and give their space away.
        let without_pid_args = [
            crate::settings::ColumnId::Time,
            crate::settings::ColumnId::Syscall,
            crate::settings::ColumnId::Result,
            crate::settings::ColumnId::Duration,
        ];
        let (fitted, args) = super::fit_columns(widths, 400.0, 4000.0, &without_pid_args);
        assert_eq!(fitted[1], 0.0, "pid is hidden");
        assert_eq!(args, 0.0, "args is hidden");
        assert_eq!(fitted[0], 400.0, "the others keep their width");
    }

    #[test]
    fn case_insensitive_contains() {
        assert!(contains_ci("openat", "pen"));
        assert!(contains_ci("OpenAt", "openat"));
        assert!(!contains_ci("read", "open"));
        assert!(contains_ci("anything", ""));
        assert!(!contains_ci("abc", "abcd"));
    }

    #[test]
    fn timeline_window_clamps_and_zooms() {
        assert_eq!(timeline_window(1.0, 0.5, 0, 1000), (0.0, 1000.0));
        assert_eq!(timeline_window(2.0, 0.5, 0, 1000), (250.0, 750.0));
        assert_eq!(timeline_window(2.0, 0.0, 0, 1000), (0.0, 500.0));
        assert_eq!(timeline_window(2.0, 1.0, 0, 1000), (500.0, 1000.0));
        assert_eq!(timeline_window(10.0, 0.5, 10, 20), (14.5, 15.5));
    }

    #[test]
    fn wheel_zoom_keeps_the_time_under_the_cursor() {
        // Window 500..1000 at zoom 2, pan 1; the cursor sits in the middle.
        let (zoom, pan) = super::timeline::zoom_at(0, 1000, 2.0, 1.0, 0.5, 2.0);
        assert_eq!(zoom, 4.0);
        let (start, end) = timeline_window(zoom, pan, 0, 1000);
        assert!(
            ((start + end) / 2.0 - 750.0).abs() < 0.001,
            "anchor moved: {start}..{end}"
        );
        // At the maximum zoom the window cannot grow past the range.
        let (zoom, pan) = super::timeline::zoom_at(0, 1000, 512.0, 0.2, 0.0, 2.0);
        assert_eq!(zoom, 512.0);
        assert!((pan - 0.2).abs() < 0.001, "pan drifted: {pan}");
        // Zooming fully out recentres.
        let (zoom, pan) = super::timeline::zoom_at(0, 1000, 1.0, 0.9, 0.1, 0.5);
        assert_eq!((zoom, pan), (1.0, 0.5));
    }

    #[test]
    fn brush_maps_pixels_to_a_time_range() {
        // Full chart: 0..1000 px over 0..1s.
        let at = |x0, x1| super::timeline::brush_range(0.0, 1000.0, 0.0, 1_000_000.0, x0, x1);
        assert_eq!(at(250.0, 750.0), Some((250_000, 750_000)));
        // Dragged right to left gives the same ordered range.
        assert_eq!(at(750.0, 250.0), Some((250_000, 750_000)));
        // Outside the chart clamps to its edges.
        assert_eq!(
            super::timeline::brush_range(10.0, 100.0, 0.0, 1000.0, -50.0, 500.0),
            Some((0, 1000))
        );
        // A tiny drag is a click, not a brush.
        assert_eq!(at(100.0, 101.0), None);
    }

    #[test]
    fn shift_selection_covers_the_visible_range() {
        let visible = [5, 9, 12, 20];
        assert_eq!(super::input::selection_range(&visible, 9, 2), vec![9, 12]);
        assert_eq!(
            super::input::selection_range(&visible, 20, 0),
            vec![5, 9, 12, 20]
        );
        // An anchor that is not visible selects only the target.
        assert_eq!(super::input::selection_range(&visible, 7, 1), vec![9]);
        // A target out of range selects nothing.
        assert_eq!(
            super::input::selection_range(&visible, 5, 9),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn secondary_sort_orders_ties() {
        let trace = syslumen::model::parse(
            "1 10:00:00.000000 read(3, \"x\", 1) = 1 <0.000010>\n2 10:00:00.000010 write(1, \"y\", 1) = 1 <0.000002>\n1 10:00:00.000020 write(1, \"z\", 1) = 1 <0.000005>\n",
        );
        let text = trace.text.as_str();
        let [a, b, c] = [&trace.events[0], &trace.events[1], &trace.events[2]];
        // Same pid: the pid key ties and the duration key decides.
        assert_eq!(
            trace_ops::compare_events(SortColumn::Pid, a, c, text),
            std::cmp::Ordering::Equal
        );
        assert_eq!(
            trace_ops::compare_events(SortColumn::Duration, a, c, text),
            std::cmp::Ordering::Greater
        );
        assert_eq!(
            trace_ops::compare_events(SortColumn::Pid, a, b, text),
            std::cmp::Ordering::Less
        );
    }

    #[test]
    fn merged_sources_map_offsets_to_names() {
        let sources = vec![
            (0u32, "a.log".to_owned()),
            (100, "b.log".to_owned()),
            (250, "c.log".to_owned()),
        ];
        assert_eq!(trace_ops::source_name(&sources, 0), Some("a.log"));
        assert_eq!(trace_ops::source_name(&sources, 99), Some("a.log"));
        assert_eq!(trace_ops::source_name(&sources, 100), Some("b.log"));
        assert_eq!(trace_ops::source_name(&sources, 249), Some("b.log"));
        assert_eq!(trace_ops::source_name(&sources, 250), Some("c.log"));
        assert_eq!(trace_ops::source_name(&sources, 10_000), Some("c.log"));
        assert_eq!(trace_ops::source_name(&[], 5), None);
    }

    #[test]
    fn query_refinement_is_conservative() {
        assert!(super::trace_ops::query_refines("open", "openat"));
        assert!(super::trace_ops::query_refines("open", "open "));
        assert!(super::trace_ops::query_refines("open", "open -x"));
        assert!(super::trace_ops::query_refines(
            "path:etc",
            "path:etc/passwd"
        ));
        assert!(super::trace_ops::query_refines("read", "read"));
        // Growing a negated or regex term can match *more*, so no refinement.
        assert!(!super::trace_ops::query_refines("-read", "-readx"));
        assert!(!super::trace_ops::query_refines("re:a", "re:ab"));
        // Boolean syntax can widen after a shared prefix, so it rebuilds.
        assert!(!super::trace_ops::query_refines("open", "open or read"));
        assert!(!super::trace_ops::query_refines("open", "open ("));
        assert!(!super::trace_ops::query_refines("(open", "(open or read)"));
        // Not an extension at all.
        assert!(!super::trace_ops::query_refines("read", "open"));
        assert!(!super::trace_ops::query_refines("open ", "open"));
    }

    #[test]
    fn long_tokens_get_wrap_points() {
        assert_eq!(super::soft_wrap("short path"), "short path");
        let long = "a".repeat(40);
        let wrapped = super::soft_wrap(&long);
        assert!(wrapped.contains('\u{200B}'));
        assert_eq!(wrapped.replace('\u{200B}', ""), long);
        assert!(
            wrapped
                .split('\u{200B}')
                .all(|chunk| chunk.chars().count() <= 16)
        );
    }
}
