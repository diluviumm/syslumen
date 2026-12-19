use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::settings::{Density, ExportFormat, SavedFilter, Settings, Theme};
use accesskit::Role;
use ashpd::desktop::file_chooser::{FileFilter, SelectedFiles};
use gpui::{
    AnyElement, AnyView, App, Bounds, ClipboardItem, Context, Div, Entity, ExternalPaths,
    FocusHandle, Hsla, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Render, ScrollStrategy, SharedString, UniformListScrollHandle,
    Window, canvas, div, fill, point, prelude::*, px, rgb, rgba, size, uniform_list,
};
use syslumen::model::{
    AppendState, Event, EventFlags, EventKind, NameAgg, Ret, Summary, Trace, TraceText,
    errno_description,
};

mod chrome;
mod panels;
mod table;
mod theme;
mod timeline;

use theme::palette;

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

const MIN_COLUMN_WIDTH: f32 = 40.0;
const MAX_COLUMN_WIDTH: f32 = 1200.0;
/// The args column never shrinks below this, so its header cannot collapse.
const ARGS_MIN_WIDTH: f32 = 160.0;
const COLUMN_GAP: f32 = 8.0;
const COLUMN_PADDING: f32 = 16.0;

fn available_width(window_width: f32) -> f32 {
    (window_width - 5.0 * COLUMN_GAP - COLUMN_PADDING).max(200.0)
}

/// Fits the stored widths into the window, keeping args readable.
fn fit_columns(widths: [f32; 5], args_width: f32, window_width: f32) -> ([f32; 5], f32) {
    let available = available_width(window_width);
    let total: f32 = widths.iter().sum::<f32>() + args_width;
    if total <= available {
        return (widths, args_width);
    }
    let scale = available / total;
    let mut args = args_width * scale;
    let mut fixed_scale = scale;
    if args < ARGS_MIN_WIDTH {
        args = ARGS_MIN_WIDTH;
        let fixed: f32 = widths.iter().sum();
        fixed_scale = ((available - args) / fixed).max(0.0);
    }
    let widths = widths.map(|width| (width * fixed_scale).max(MIN_COLUMN_WIDTH));
    (widths, args)
}

/// Widest a column may become while the table still fits the window.
fn column_limit(window_width: f32, widths: &[f32; 5], args_width: f32, index: usize) -> f32 {
    let mut others: f32 = widths
        .iter()
        .enumerate()
        .filter(|(position, _)| *position != index)
        .map(|(_, width)| *width)
        .sum();
    let reserve = if index == 5 {
        0.0
    } else {
        others += args_width;
        ARGS_MIN_WIDTH
    };
    (available_width(window_width) - reserve - others).max(MIN_COLUMN_WIDTH)
}

/// Global shortcuts: action id, default key and the label shown in Settings.
const SHORTCUTS: &[(&str, &str, &str)] = &[
    ("search", "/", "Focus the filter"),
    ("help", "?", "Open help"),
    ("bookmark", "b", "Bookmark the selected event"),
    ("note", "n", "Focus the note field"),
    ("copy", "y", "Copy the selected line"),
    ("errors", "e", "Toggle errors only"),
    ("duration", "d", "Cycle the minimum duration"),
    ("bookmarks_only", "x", "Toggle bookmarks only"),
    ("notes_only", "i", "Toggle notes only"),
    ("follow", "f", "Follow the trace"),
    ("open", "o", "Open a trace"),
    ("settings", "s", "Open settings"),
];

/// Keys the app always uses, so they cannot be assigned to a shortcut.
const RESERVED_KEYS: &[&str] = &[
    "escape", "enter", "up", "down", "left", "right", "home", "end", "j", "k", "1", "2", "3", "4",
];

/// A translucent version of a color, for tinted chip backgrounds.
fn tint(color: u32) -> u32 {
    (color << 8) | 0x24
}

/// Reads the stored "#rrggbb" overrides into (role, color) pairs.
fn parse_palette_overrides(
    overrides: &std::collections::HashMap<String, String>,
) -> Vec<(String, u32)> {
    overrides
        .iter()
        .filter_map(|(role, hex)| {
            u32::from_str_radix(hex.trim_start_matches('#'), 16)
                .ok()
                .map(|color| (role.clone(), color))
        })
        .collect()
}

fn default_key(action: &str) -> &'static str {
    SHORTCUTS
        .iter()
        .find(|(id, _, _)| *id == action)
        .map(|(_, key, _)| *key)
        .unwrap_or("")
}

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
}

impl Tab {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "events" => Some(Self::Events),
            "timeline" => Some(Self::Timeline),
            "summary" => Some(Self::Summary),
            "diff" => Some(Self::Diff),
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
    settings: Settings,
    last_window: (f32, f32),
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
    notes: HashMap<usize, String>,
    notes_only: bool,
    note_buffer: String,
    note_focus: FocusHandle,
    compare: Option<Arc<Trace>>,
    compare_label: Option<SharedString>,
    pending_open: Option<(Vec<PathBuf>, u64)>,
    slowest: Vec<u32>,
    errno_counts: Vec<(String, usize)>,
    timeline_geometry: std::rc::Rc<std::cell::Cell<(f32, f32, f64, f64)>>,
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
        });
        let summary = trace.summary();
        let t_min = trace.events.iter().map(|e| e.t_ns).min().unwrap_or(0);
        let t_max = trace.events.iter().map(|e| e.t_ns).max().unwrap_or(1);
        let settings = Settings::load();
        theme::set_theme(settings.theme);
        theme::set_overrides(parse_palette_overrides(&settings.palette_overrides));
        let last_window = (settings.window_width, settings.window_height);
        let mut this = Self {
            trace: Arc::new(trace),
            label: label.into(),
            summary,
            loaded,
            loading: false,
            error: None,
            show_help: false,
            show_settings: false,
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
            notes: HashMap::new(),
            notes_only: false,
            note_buffer: String::new(),
            note_focus: cx.focus_handle(),
            compare: None,
            compare_label: None,
            pending_open: None,
            slowest: Vec::new(),
            errno_counts: Vec::new(),
            timeline_geometry: std::rc::Rc::new(std::cell::Cell::new((0.0, 0.0, 0.0, 0.0))),
            hovered: None,
            resizing: None,
            show_export_menu: false,
            capturing_shortcut: None,
            note_focused: false,
            source_display: source_display.clone(),
            editing_color: None,
            resizing_pane: None,
            duration_focus: cx.focus_handle(),
            duration_input: String::new(),
            custom_duration: None,
            window_title: "Syslumen".into(),
            status: None,
            status_generation: 0,
        };
        this.apply_filter();
        TOOLTIP_DELAY_MS.store(this.settings.tooltip_delay_ms, Ordering::Relaxed);
        if !this.loaded
            && this.settings.restore_last
            && let Some(path) = this.settings.last_file.clone()
        {
            this.open_paths(&[PathBuf::from(&path)], cx);
        }
        if this.follow
            && let Some(path) = this.follow_path.clone()
        {
            this.start_follow(path, cx);
        }
        if let Some(display) = source_display {
            this.restore_bookmarks(&display);
            this.restore_notes(&display);
            this.settings.last_file = Some(display.clone());
            this.settings.remember_recent(&display);
            this.settings.save();
        }
        // The initial trace never goes through update_trace, so derive the
        // extra views here as well.
        this.recompute_insights();
        this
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

    fn open_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let total_size: u64 = paths
            .iter()
            .filter_map(|path| std::fs::metadata(path).ok())
            .map(|meta| meta.len())
            .sum();
        if total_size > u32::MAX as u64 {
            self.error = Some(AppError::File {
                action: "Cannot open",
                path: format!("{} files", paths.len()),
                message: format!(
                    "the combined trace is {:.1} GB; spans are 32-bit, so at most 4 GB can be merged",
                    total_size as f64 / 1e9
                ),
            });
            cx.notify();
            return;
        }
        if total_size > MEMORY_WARNING_BYTES {
            self.pending_open = Some((paths.to_vec(), total_size));
            cx.notify();
            return;
        }
        self.open_paths_now(paths, cx);
    }

    fn open_paths_now(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let paths = paths.to_vec();
        crate::log::info(format_args!(
            "opening {} file(s): {}",
            paths.len(),
            paths
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ));
        self.loading = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let read_paths = paths.clone();
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    if read_paths.len() == 1 {
                        syslumen::model::parse_file(&read_paths[0])
                    } else {
                        let mut texts = Vec::with_capacity(read_paths.len());
                        for path in &read_paths {
                            let bytes = std::fs::read(path)?;
                            texts.push(String::from_utf8_lossy(&bytes).into_owned());
                        }
                        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
                        Ok::<_, std::io::Error>(syslumen::model::parse_many(&refs))
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                match loaded {
                    Ok(trace) => {
                        let label = paths
                            .iter()
                            .filter_map(|path| path.file_name().and_then(|name| name.to_str()))
                            .collect::<Vec<_>>()
                            .join(" + ");
                        crate::log::info(format_args!(
                            "loaded {} events from {label}",
                            trace.events.len()
                        ));
                        this.load_trace(trace, label.into());
                        this.restore_bookmarks(&paths[0].display().to_string());
                        this.restore_notes(&paths[0].display().to_string());
                        this.settings.last_file = Some(paths[0].display().to_string());
                        for path in &paths {
                            this.settings.remember_recent(&path.display().to_string());
                        }
                        this.settings.save();
                        this.follow_path = if paths.len() == 1 {
                            Some(paths[0].clone())
                        } else {
                            None
                        };
                        this.last_len = this
                            .follow_path
                            .as_ref()
                            .and_then(|path| std::fs::metadata(path).ok())
                            .map(|meta| meta.len())
                            .unwrap_or(0);
                        if this.follow
                            && let Some(path) = this.follow_path.clone()
                        {
                            this.follow_generation += 1;
                            this.spawn_follow(path, cx);
                        }
                    }
                    Err(err) => {
                        this.error = Some(AppError::File {
                            action: "Could not open",
                            path: paths[0].display().to_string(),
                            message: err.to_string(),
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_trace(&mut self, trace: Trace, label: SharedString) {
        self.label = label;
        self.loaded = true;
        self.error = None;
        self.selected = None;
        self.query.clear();
        self.errors_only = false;
        self.min_duration_index = 0;
        self.zoom = 1.0;
        self.pan = 0.5;
        self.update_trace(trace);
    }

    fn portal_error(err: &ashpd::Error) -> Option<String> {
        match err {
            ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled) => None,
            other => Some(other.to_string()),
        }
    }

    fn pick_file(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut chosen: Vec<PathBuf> = Vec::new();
            let mut error = None;
            match SelectedFiles::open_file()
                .title("Open a trace file")
                .accept_label("Open")
                .modal(true)
                .multiple(true)
                .filter(FileFilter::new("Trace files").glob("*.log").glob("*.txt"))
                .send()
                .await
            {
                Ok(request) => match request.response() {
                    Ok(files) => {
                        chosen = files
                            .uris()
                            .iter()
                            .filter_map(|uri| url::Url::parse(uri.as_str()).ok())
                            .filter_map(|url| url.to_file_path().ok())
                            .collect();
                    }
                    Err(err) => error = Self::portal_error(&err),
                },
                Err(err) => error = Self::portal_error(&err),
            }
            let _ = this.update(cx, |this, cx| {
                if !chosen.is_empty() {
                    this.open_paths(&chosen, cx);
                } else if let Some(message) = error {
                    this.error = Some(AppError::Portal(message));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn export_visible(&mut self, cx: &mut Context<Self>) {
        let format = self.settings.export_format;
        let label = self.label.to_string();
        let trace = self.trace.clone();
        let indices = self.visible.clone();
        cx.spawn(async move |this, cx| {
            let mut chosen = None;
            let mut error: Option<AppError> = None;
            match SelectedFiles::save_file()
                .title("Export visible events")
                .accept_label("Save")
                .current_name(format.file_name())
                .modal(true)
                .filter(FileFilter::new(format.label()).glob(format.glob()))
                .send()
                .await
            {
                Ok(request) => match request.response() {
                    Ok(files) => {
                        chosen = files
                            .uris()
                            .first()
                            .and_then(|uri| url::Url::parse(uri.as_str()).ok())
                            .and_then(|url| url.to_file_path().ok());
                    }
                    Err(err) => error = Self::portal_error(&err).map(AppError::Portal),
                },
                Err(err) => error = Self::portal_error(&err).map(AppError::Portal),
            }
            let mut written = None;
            if let Some(path) = &chosen {
                let write_path = path.clone();
                let label = label.clone();
                let trace = trace.clone();
                let task_indices = indices.clone();
                let count = indices.len();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let file = std::fs::File::create(&write_path)?;
                        let mut out = std::io::BufWriter::new(file);
                        write_export(&mut out, format, &label, &trace, &task_indices)?;
                        std::io::Write::flush(&mut out)
                    })
                    .await;
                match result {
                    Ok(()) => written = Some((path.clone(), count)),
                    Err(err) => {
                        error = Some(AppError::File {
                            action: "Could not write",
                            path: path.display().to_string(),
                            message: err.to_string(),
                        })
                    }
                }
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(message) = error {
                    this.error = Some(message);
                    cx.notify();
                } else if let Some((path, count)) = written {
                    this.set_status(format!("Exported {count} events to {}", path.display()), cx);
                }
            });
        })
        .detach();
    }

    /// True when the visible list can simply grow instead of being rebuilt.
    fn can_extend_visible(&self) -> bool {
        self.query.is_empty()
            && !self.errors_only
            && !self.bookmarked_only
            && !self.notes_only
            && self.time_range.is_none()
            && self
                .custom_duration
                .unwrap_or(MIN_DURATIONS[self.min_duration_index])
                == 0
            && self.sort.is_none()
    }

    fn extend_visible(&mut self, first_new: usize) {
        let trace = &self.trace;
        let visible = Arc::make_mut(&mut self.visible);
        let lanes = Arc::make_mut(&mut self.lanes);
        for (offset, event) in trace.events[first_new..].iter().enumerate() {
            let index = first_new + offset;
            visible.push(index as u32);
            match lanes.iter_mut().find(|lane| lane.pid == event.pid) {
                Some(lane) => lane.events.push(index as u32),
                None => lanes.push(Lane {
                    pid: event.pid,
                    events: vec![index as u32],
                }),
            }
        }
    }

    /// Adds the new events to the summary instead of recomputing it from all.
    fn extend_summary(&mut self, first_new: usize) {
        let mut summary = self.summary.clone();
        let events = &self.trace.events[first_new..];
        let text = self.trace.text.as_str();
        for event in events {
            if event.kind != EventKind::Syscall {
                continue;
            }
            let name = event.name.as_str(text);
            let failed = matches!(&event.ret, Ret::Errno(_));
            let duration = event.dur_ns.unwrap_or(0);
            summary.syscalls += 1;
            if failed {
                summary.errors += 1;
            }
            match summary.by_name.iter_mut().find(|agg| agg.name == name) {
                Some(agg) => agg.record(duration, failed),
                None => {
                    let mut agg = NameAgg::new(name.to_owned());
                    agg.record(duration, failed);
                    summary.by_name.push(agg);
                }
            }
        }
        summary
            .by_name
            .sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
        self.summary = summary;
    }

    /// Recomputes the summary extras from every event.
    fn recompute_insights(&mut self) {
        self.slowest = Vec::new();
        self.errno_counts = Vec::new();
        self.extend_insights(0);
    }

    /// Adds new events to the slowest list and the errno counts.
    fn extend_insights(&mut self, first_new: usize) {
        const SLOWEST: usize = 10;
        let mut errno: HashMap<String, usize> = self.errno_counts.iter().cloned().collect();
        let mut slowest = std::mem::take(&mut self.slowest);
        for index in first_new..self.trace.events.len() {
            let event = &self.trace.events[index];
            if let Some(duration) = event.dur_ns {
                let keep = slowest.len() < SLOWEST
                    || slowest.last().is_some_and(|&last| {
                        duration > self.trace.events[last as usize].dur_ns.unwrap_or(0)
                    });
                if keep {
                    slowest.push(index as u32);
                    slowest.sort_by_key(|&i| {
                        std::cmp::Reverse(self.trace.events[i as usize].dur_ns.unwrap_or(0))
                    });
                    slowest.truncate(SLOWEST);
                }
            }
            if let Ret::Errno(span) = &event.ret {
                *errno
                    .entry(span.as_str(self.trace.text.as_str()).to_owned())
                    .or_default() += 1;
            }
        }
        let mut errno_counts: Vec<(String, usize)> = errno.into_iter().collect();
        errno_counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        self.slowest = slowest;
        self.errno_counts = errno_counts;
    }

    fn update_trace(&mut self, trace: Trace) {
        self.summary = trace.summary();
        self.t_min = trace.events.iter().map(|e| e.t_ns).min().unwrap_or(0);
        self.t_max = trace
            .events
            .iter()
            .map(|e| e.t_ns)
            .max()
            .unwrap_or(1)
            .max(self.t_min + 1);
        self.trace = Arc::new(trace);
        self.recompute_insights();
        if self
            .selected
            .is_some_and(|index| index >= self.trace.events.len())
        {
            self.selected = None;
        }
        self.apply_filter();
    }

    /// Leaves the trace view and shows the welcome screen again.
    fn go_home(&mut self, cx: &mut Context<Self>) {
        self.follow = false;
        self.follow_generation += 1;
        self.follow_path = None;
        self.loaded = false;
        self.loading = false;
        self.error = None;
        self.label = "no trace open".into();
        self.trace = Arc::new(Trace {
            text: TraceText::Owned(String::new()),
            events: Vec::new(),
            stats: Default::default(),
        });
        self.summary = Summary::default();
        self.slowest.clear();
        self.errno_counts.clear();
        self.selected = None;
        self.query.clear();
        self.errors_only = false;
        self.bookmarked_only = false;
        self.notes_only = false;
        self.min_duration_index = 0;
        self.time_range = None;
        self.sort = None;
        self.zoom = 1.0;
        self.pan = 0.5;
        self.apply_filter();
        cx.notify();
    }

    fn toggle_bookmark(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut bookmarks = (*self.bookmarks).clone();
        if !bookmarks.remove(&index) {
            bookmarks.insert(index);
        }
        self.bookmarks = Arc::new(bookmarks);
        self.persist_bookmarks();
        if self.bookmarked_only {
            self.apply_filter();
        }
        cx.notify();
    }

    fn file_key(&self) -> Option<String> {
        self.follow_path
            .as_ref()
            .map(|path| path.display().to_string())
            .or_else(|| self.settings.last_file.clone())
    }

    fn persist_bookmarks(&mut self) {
        let Some(key) = self.file_key() else {
            return;
        };
        let mut list: Vec<usize> = self.bookmarks.iter().copied().collect();
        list.sort_unstable();
        if list.is_empty() {
            self.settings.bookmarks.remove(&key);
        } else {
            self.settings.bookmarks.insert(key, list);
        }
        self.settings.save();
    }

    fn restore_bookmarks(&mut self, key: &str) {
        let saved = self
            .settings
            .bookmarks
            .get(key)
            .cloned()
            .unwrap_or_default();
        let valid = saved
            .into_iter()
            .filter(|&index| index < self.trace.events.len())
            .collect();
        self.bookmarks = Arc::new(valid);
    }

    fn save_current_filter(&mut self, cx: &mut Context<Self>) {
        let mut label = if self.query.is_empty() {
            "all events".to_owned()
        } else {
            self.query.clone()
        };
        if self.errors_only {
            label.push_str(" + errors");
        }
        let min_duration = self
            .custom_duration
            .unwrap_or(MIN_DURATIONS[self.min_duration_index]);
        if min_duration > 0 {
            label.push_str(&format!(" + >= {}", Self::format_dur(Some(min_duration))));
        }
        let saved = SavedFilter {
            label,
            query: self.query.clone(),
            errors_only: self.errors_only,
            min_duration_index: self.min_duration_index,
        };
        if !self.settings.saved_filters.contains(&saved) {
            self.settings.saved_filters.push(saved);
            self.settings.save();
        }
        cx.notify();
    }

    fn apply_saved_filter(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(saved) = self.settings.saved_filters.get(index).cloned() {
            self.query = saved.query;
            self.errors_only = saved.errors_only;
            self.min_duration_index = saved.min_duration_index;
            self.apply_filter();
            cx.notify();
        }
    }

    fn delete_saved_filter(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.settings.saved_filters.len() {
            self.settings.saved_filters.remove(index);
            self.settings.save();
            cx.notify();
        }
    }

    fn restore_notes(&mut self, key: &str) {
        let mut notes = self.settings.notes.get(key).cloned().unwrap_or_default();
        notes.retain(|&index, _| index < self.trace.events.len());
        self.notes = notes;
    }

    fn persist_notes(&mut self) {
        let Some(key) = self.file_key() else {
            return;
        };
        if self.notes.is_empty() {
            self.settings.notes.remove(&key);
        } else {
            self.settings.notes.insert(key, self.notes.clone());
        }
        self.settings.save();
    }

    fn save_note(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.selected else {
            return;
        };
        let text = self.note_buffer.trim().to_owned();
        if text.is_empty() {
            self.notes.remove(&index);
        } else {
            self.notes.insert(index, text);
        }
        self.persist_notes();
        cx.notify();
    }

    fn on_note_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        match keystroke.key.as_str() {
            "backspace" => {
                self.note_buffer.pop();
            }
            "escape" => {
                self.note_buffer = self
                    .selected
                    .and_then(|index| self.notes.get(&index).cloned())
                    .unwrap_or_default();
                self.note_focused = false;
                window.focus(&self.root_focus, cx);
            }
            "enter" => {
                self.note_focused = false;
                self.save_note(cx);
            }
            _ => {
                if keystroke.modifiers.control && keystroke.key == "v" {
                    if let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.note_buffer.push_str(&pasted);
                    }
                } else if let Some(text) = &keystroke.key_char
                    && !text.is_empty()
                    && !text.chars().any(|c| c.is_control())
                {
                    self.note_buffer.push_str(text);
                }
            }
        }
        cx.notify();
    }

    fn toggle_follow(&mut self, cx: &mut Context<Self>) {
        self.follow = !self.follow;
        self.follow_generation += 1;
        if self.follow {
            match self.follow_path.clone() {
                Some(path) => self.start_follow(path, cx),
                None => {
                    self.follow = false;
                    self.error = Some(AppError::Follow(
                        "Open a trace file first to follow it.".to_owned(),
                    ));
                }
            }
        }
        cx.notify();
    }

    fn start_follow(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(trace) = Arc::get_mut(&mut self.trace)
            && matches!(&trace.text, TraceText::Mapped(_))
        {
            // A mapped file cannot grow in place: copy it once so appended
            // bytes can be parsed incrementally.
            let owned = trace.text.as_str().to_owned();
            trace.text = TraceText::Owned(owned);
        }
        let len = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        self.last_len = len;
        self.follow_state = Some(AppendState::from_trace(&self.trace, len as usize));
        self.follow_generation += 1;
        self.spawn_follow(path, cx);
    }

    fn spawn_follow(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let generation = self.follow_generation;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let state = this.update(cx, |this, _| {
                    (this.follow && this.follow_generation == generation).then_some(this.last_len)
                });
                let Ok(Some(last_len)) = state else {
                    break;
                };

                let read_path = path.clone();
                let len = cx
                    .background_executor()
                    .spawn(async move {
                        std::fs::metadata(&read_path)
                            .map(|meta| meta.len())
                            .unwrap_or(0)
                    })
                    .await;
                if len == last_len {
                    continue;
                }

                let shrunk = len < last_len;
                let read_path = path.clone();
                let bytes = if shrunk {
                    Vec::new()
                } else {
                    cx.background_executor()
                        .spawn(async move {
                            use std::io::{Read, Seek, SeekFrom};
                            let mut file = std::fs::File::open(&read_path)?;
                            file.seek(SeekFrom::Start(last_len))?;
                            let mut buffer = Vec::new();
                            file.read_to_end(&mut buffer)?;
                            Ok::<_, std::io::Error>(buffer)
                        })
                        .await
                        .unwrap_or_default()
                };
                let valid = match std::str::from_utf8(&bytes) {
                    Ok(_) => bytes.len(),
                    Err(err) => err.valid_up_to(),
                };
                if !shrunk && valid == 0 {
                    continue;
                }
                let chunk = std::str::from_utf8(&bytes[..valid])
                    .unwrap_or_default()
                    .to_owned();
                let consumed = valid as u64;

                let outcome = this
                    .update(cx, |this, cx| {
                        if !(this.follow && this.follow_generation == generation) {
                            return None;
                        }
                        if !shrunk {
                            let events_before = this.trace.events.len();
                            let mut appended = false;
                            if let Some(trace) = Arc::get_mut(&mut this.trace)
                                && matches!(&trace.text, TraceText::Owned(_))
                            {
                                if this.follow_state.is_none() {
                                    this.follow_state = Some(AppendState::from_trace(
                                        trace,
                                        this.last_len as usize,
                                    ));
                                }
                                if let Some(state) = this.follow_state.as_mut() {
                                    appended = trace.append(&chunk, state);
                                }
                            }
                            if appended {
                                crate::log::debug(format_args!(
                                    "follow: parsed {} new bytes",
                                    consumed
                                ));
                                this.last_len += consumed;
                                if let Some(max) = this.trace.events[events_before..]
                                    .iter()
                                    .map(|event| event.t_ns)
                                    .max()
                                {
                                    this.t_max = this.t_max.max(max);
                                }
                                if this.can_extend_visible() {
                                    this.extend_visible(events_before);
                                } else {
                                    this.apply_filter();
                                }
                                this.extend_summary(events_before);
                                this.extend_insights(events_before);
                                if !this.visible.is_empty() {
                                    this.scroll_handle.scroll_to_item(
                                        this.visible.len() - 1,
                                        ScrollStrategy::Bottom,
                                    );
                                }
                                cx.notify();
                                return Some(true);
                            }
                        }
                        Some(false)
                    })
                    .unwrap_or(None);
                match outcome {
                    None => break,
                    Some(true) => continue,
                    Some(false) => {}
                }

                // Fallback: the file shrank or the trace cannot grow in place.
                crate::log::debug(format_args!("follow: full reload of {} bytes", len));
                let read_path = path.clone();
                let parsed = cx
                    .background_executor()
                    .spawn(async move { syslumen::model::parse_file(&read_path) })
                    .await;
                let Ok(trace) = parsed else {
                    continue;
                };
                let keep_going = this
                    .update(cx, |this, cx| {
                        if this.follow && this.follow_generation == generation {
                            this.last_len = len;
                            this.update_trace(trace);
                            this.follow_state =
                                Some(AppendState::from_trace(&this.trace, len as usize));
                            if !this.visible.is_empty() {
                                this.scroll_handle
                                    .scroll_to_item(this.visible.len() - 1, ScrollStrategy::Bottom);
                            }
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    fn apply_filter(&mut self) {
        let query = self.query.to_ascii_lowercase();
        let min_duration = self
            .custom_duration
            .unwrap_or(MIN_DURATIONS[self.min_duration_index]);
        let errors_only = self.errors_only;
        let bookmarked_only = self.bookmarked_only;
        let notes_only = self.notes_only;
        let time_range = self.time_range;
        let bookmarks = self.bookmarks.clone();
        let text = self.trace.text.as_str();
        let matcher = QueryMatcher::new(&query);

        let mut visible = Vec::with_capacity(self.trace.events.len());
        let mut lanes: HashMap<u32, Vec<u32>> = HashMap::new();
        for (index, event) in self.trace.events.iter().enumerate() {
            if errors_only && !event.flags.contains(EventFlags::ERROR) {
                continue;
            }
            if bookmarked_only && !bookmarks.contains(&index) {
                continue;
            }
            if notes_only && !self.notes.contains_key(&index) {
                continue;
            }
            if let Some((start, end)) = time_range
                && (event.t_ns < start || event.t_ns > end)
            {
                continue;
            }
            if min_duration > 0 && event.dur_ns.unwrap_or(0) < min_duration {
                continue;
            }
            if !matcher.matches(event, text) {
                continue;
            }
            visible.push(index as u32);
            lanes.entry(event.pid).or_default().push(index as u32);
        }

        let mut lanes: Vec<Lane> = lanes
            .into_iter()
            .map(|(pid, events)| Lane { pid, events })
            .collect();
        lanes.sort_by(|a, b| b.events.len().cmp(&a.events.len()).then(a.pid.cmp(&b.pid)));

        if let Some((column, ascending)) = self.sort {
            let events = &self.trace.events;
            let text = self.trace.text.as_str();
            visible.sort_by(|&a, &b| {
                let ea = &events[a as usize];
                let eb = &events[b as usize];
                let ordering = match column {
                    SortColumn::Time => ea.t_ns.cmp(&eb.t_ns),
                    SortColumn::Pid => ea.pid.cmp(&eb.pid),
                    SortColumn::Syscall => ea.name.as_str(text).cmp(eb.name.as_str(text)),
                    SortColumn::Result => ret_key(&ea.ret).cmp(&ret_key(&eb.ret)),
                    SortColumn::Duration => ea.dur_ns.unwrap_or(0).cmp(&eb.dur_ns.unwrap_or(0)),
                };
                if ascending {
                    ordering
                } else {
                    ordering.reverse()
                }
            });
        }

        self.visible = Arc::new(visible);
        self.lanes = Arc::new(lanes);
    }

    fn nearest_event(&self, time_ns: f64) -> Option<usize> {
        self.visible
            .iter()
            .map(|&index| {
                let event = &self.trace.events[index as usize];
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

    fn set_export_format(&mut self, format: ExportFormat) {
        self.settings.export_format = format;
        self.settings.save();
        self.show_export_menu = false;
    }

    fn set_column_width(&mut self, index: usize, width: f32) {
        if let Some(slot) = self.settings.column_widths.get_mut(index) {
            *slot = width.clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH);
        }
    }

    fn reset_layout(&mut self) {
        self.settings.detail_width = 320.0;
        self.settings.column_widths = crate::settings::DEFAULT_COLUMN_WIDTHS;
        self.settings.args_width = Settings::default().args_width;
        self.settings.save();
    }

    fn set_palette_color(&mut self, role: &str, color: u32) {
        self.settings
            .palette_overrides
            .insert(role.to_owned(), format!("#{color:06x}"));
        self.settings.save();
        theme::set_overrides(parse_palette_overrides(&self.settings.palette_overrides));
    }

    fn reset_palette(&mut self) {
        self.settings.palette_overrides.clear();
        self.settings.save();
        theme::set_overrides(Vec::new());
    }

    fn reset_columns(&mut self) {
        self.settings.column_widths = crate::settings::DEFAULT_COLUMN_WIDTHS;
        self.settings.save();
    }

    fn resize_by(&mut self, index: usize, delta: f32, limit: Option<f32>) {
        if index == 5 {
            let mut width = self.settings.args_width + delta;
            if let Some(limit) = limit {
                width = width.min(limit);
            }
            self.settings.args_width = width.clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH);
            return;
        }
        let current = self
            .settings
            .column_widths
            .get(index)
            .copied()
            .unwrap_or(0.0);
        let mut width = current + delta;
        if let Some(limit) = limit {
            width = width.min(limit);
        }
        self.set_column_width(index, width);
    }

    fn on_root_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((start_x, start_width)) = self.resizing_pane {
            let delta = event.position.x.as_f32() - start_x;
            self.settings.detail_width = (start_width - delta).clamp(220.0, 720.0);
            cx.notify();
            return;
        }
        let Some((index, last_x)) = self.resizing else {
            return;
        };
        let window_width = window.bounds().size.width.as_f32();
        // Normalize first so a drag always matches what is on screen.
        let (fitted, fitted_args) = fit_columns(
            self.settings.column_widths,
            self.settings.args_width,
            window_width,
        );
        self.settings.column_widths = fitted;
        self.settings.args_width = fitted_args;
        let x = event.position.x.as_f32();
        let limit = column_limit(
            window_width,
            &self.settings.column_widths,
            self.settings.args_width,
            index,
        );
        self.resize_by(index, x - last_x, Some(limit));
        self.resizing = Some((index, x));
        cx.notify();
    }

    fn on_root_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.resizing.take().is_some() || self.resizing_pane.take().is_some() {
            self.settings.save();
            cx.notify();
        }
    }

    fn on_timeline_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hovered = self.hovered_at(event.position);
        if hovered != self.hovered {
            self.hovered = hovered;
            cx.notify();
        }
    }

    fn on_timeline_click(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (left, width, start, end) = self.timeline_geometry.get();
        if width <= 0.0 {
            return;
        }
        let x = event.position.x.as_f32();
        if x < left || x > left + width {
            return;
        }
        let fraction = ((x - left) / width) as f64;
        let time = start + fraction * (end - start);
        if let Some(index) = self.nearest_event(time) {
            self.selected = Some(index);
            self.note_buffer = self.notes.get(&index).cloned().unwrap_or_default();
            self.tab = Tab::Events;
            cx.notify();
        }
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

    /// Coalesces settings writes, for example while a window is resized.
    fn save_settings_soon(&mut self, cx: &mut Context<Self>) {
        self.settings_generation += 1;
        self.settings_pending = true;
        let generation = self.settings_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            let _ = this.update(cx, |this, _| {
                if this.settings_generation == generation {
                    this.settings_pending = false;
                    this.settings.save();
                }
            });
        })
        .detach();
    }

    fn track_window_size(&mut self, window: &Window, cx: &mut Context<Self>) {
        let bounds = window.bounds().size;
        let size = (bounds.width.as_f32(), bounds.height.as_f32());
        if size == self.last_window {
            return;
        }
        self.last_window = size;
        self.settings.window_width = size.0;
        self.settings.window_height = size.1;
        self.save_settings_soon(cx);
    }

    /// Coalesces keystrokes so a large trace is filtered once, not per key.
    fn schedule_filter(&mut self, cx: &mut Context<Self>) {
        self.filter_generation += 1;
        let generation = self.filter_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.filter_generation == generation {
                    this.apply_filter();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn select_visible(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.visible.is_empty() {
            return;
        }
        let index = index.min(self.visible.len() - 1);
        self.selected = Some(self.visible[index] as usize);
        self.copied = false;
        self.note_buffer = self
            .selected
            .and_then(|selected| self.notes.get(&selected).cloned())
            .unwrap_or_default();
        self.scroll_handle
            .scroll_to_item(index, ScrollStrategy::Center);
        cx.notify();
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.visible.is_empty() {
            return;
        }
        let len = self.visible.len() as isize;
        let current = self
            .selected
            .and_then(|selected| self.visible.iter().position(|&i| i as usize == selected))
            .map(|position| position as isize);
        let index = match current {
            Some(position) => (position + delta).clamp(0, len - 1),
            None => {
                if delta >= 0 {
                    0
                } else {
                    len - 1
                }
            }
        } as usize;
        self.select_visible(index, cx);
    }

    fn on_root_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A shortcut being recorded takes the next key.
        if let Some(action) = self.capturing_shortcut {
            self.capture_key(action, event, cx);
            return;
        }
        // An open modal owns the keyboard: only Escape does something.
        if self.show_help || self.show_settings || self.show_export_menu {
            if event.keystroke.key.as_str() == "escape" {
                self.show_help = false;
                self.show_settings = false;
                self.show_export_menu = false;
                cx.notify();
            }
            return;
        }
        if self.focus.is_focused(window)
            || self.command_focus.is_focused(window)
            || self.note_focus.is_focused(window)
            || self.duration_focus.is_focused(window)
        {
            return;
        }
        if self.note_focused && !self.note_focus.is_focused(window) {
            self.note_focused = false;
        }
        let keystroke = &event.keystroke;
        let typed = keystroke
            .key_char
            .as_deref()
            .unwrap_or(keystroke.key.as_str());
        match typed {
            "j" | "down" => self.move_selection(1, cx),
            "k" | "up" => self.move_selection(-1, cx),
            "home" => self.select_visible(0, cx),
            "end" => self.select_visible(usize::MAX, cx),
            "1" => {
                self.tab = Tab::Events;
                cx.notify();
            }
            "2" => {
                self.tab = Tab::Timeline;
                cx.notify();
            }
            "3" => {
                self.tab = Tab::Summary;
                cx.notify();
            }
            "4" => {
                self.tab = Tab::Diff;
                cx.notify();
            }
            "escape" => {
                if self.selected.is_some() {
                    self.selected = None;
                    self.copied = false;
                } else if !self.query.is_empty() {
                    self.query.clear();
                    self.apply_filter();
                }
                cx.notify();
            }
            _ => {
                if let Some(action) = self.action_for(typed) {
                    self.perform_action(action, window, cx);
                }
            }
        }
    }

    fn key_for(&self, action: &str) -> String {
        self.settings
            .keymap
            .get(action)
            .cloned()
            .unwrap_or_else(|| default_key(action).to_owned())
    }

    fn action_for(&self, key: &str) -> Option<&'static str> {
        SHORTCUTS
            .iter()
            .map(|(id, _, _)| *id)
            .find(|id| self.key_for(id) == key)
    }

    fn perform_action(&mut self, action: &str, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            "search" => window.focus(&self.focus, cx),
            "help" => {
                self.show_help = !self.show_help;
                self.show_settings = false;
                cx.notify();
            }
            "bookmark" => {
                if let Some(index) = self.selected {
                    self.toggle_bookmark(index, cx);
                }
            }
            "note" => {
                if self.selected.is_some() {
                    window.focus(&self.note_focus, cx);
                }
            }
            "copy" => {
                if let Some(index) = self.selected {
                    let raw = self.trace.events[index]
                        .raw
                        .as_str(self.trace.text.as_str())
                        .to_owned();
                    cx.write_to_clipboard(ClipboardItem::new_string(raw));
                    self.copied = true;
                    cx.notify();
                }
            }
            "errors" => {
                self.errors_only = !self.errors_only;
                self.apply_filter();
                cx.notify();
            }
            "duration" => {
                self.min_duration_index = (self.min_duration_index + 1) % MIN_DURATIONS.len();
                self.apply_filter();
                cx.notify();
            }
            "bookmarks_only" => {
                self.bookmarked_only = !self.bookmarked_only;
                self.apply_filter();
                cx.notify();
            }
            "notes_only" => {
                self.notes_only = !self.notes_only;
                self.apply_filter();
                cx.notify();
            }
            "follow" => self.toggle_follow(cx),
            "open" => self.pick_file(cx),
            "settings" => {
                self.show_settings = !self.show_settings;
                self.show_help = false;
                cx.notify();
            }
            _ => {}
        }
    }

    fn capture_key(&mut self, action: &'static str, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = event
            .keystroke
            .key_char
            .clone()
            .unwrap_or_else(|| event.keystroke.key.clone());
        if key == "escape" {
            self.capturing_shortcut = None;
            cx.notify();
            return;
        }
        if RESERVED_KEYS.contains(&key.as_str()) {
            return;
        }
        for (id, _, _) in SHORTCUTS {
            if *id != action && self.key_for(id) == key {
                self.settings.keymap.remove(*id);
            }
        }
        self.settings.keymap.insert(action.to_owned(), key);
        self.settings.save();
        self.capturing_shortcut = None;
        cx.notify();
    }

    fn on_duration_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        match keystroke.key.as_str() {
            "backspace" => {
                self.duration_input.pop();
            }
            "escape" => {
                self.duration_input.clear();
                window.focus(&self.root_focus, cx);
            }
            "enter" => {
                if let Ok(value) = self.duration_input.parse::<u64>() {
                    self.custom_duration = Some(value.saturating_mul(1000));
                }
                window.focus(&self.root_focus, cx);
                self.apply_filter();
            }
            _ => {
                if let Some(text) = &keystroke.key_char
                    && text.chars().all(|c| c.is_ascii_digit())
                    && self.duration_input.len() < 9
                {
                    self.duration_input.push_str(text);
                }
            }
        }
        cx.notify();
    }

    fn on_search_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        let mut changed = false;
        match keystroke.key.as_str() {
            "backspace" => changed = self.query.pop().is_some(),
            "escape" => {
                if !self.query.is_empty() {
                    self.query.clear();
                    changed = true;
                }
                window.focus(&self.root_focus, cx);
            }
            _ => {
                if keystroke.modifiers.control && keystroke.key == "v" {
                    if let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.query.push_str(&pasted);
                        changed = true;
                    }
                } else if let Some(text) = &keystroke.key_char
                    && !text.is_empty()
                    && !text.chars().any(|c| c.is_control())
                {
                    self.query.push_str(text);
                    changed = true;
                }
            }
        }
        if changed {
            self.schedule_filter(cx);
            cx.notify();
        }
    }

    fn on_command_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        match keystroke.key.as_str() {
            "backspace" => {
                self.command.pop();
            }
            "escape" => {
                self.command.clear();
                window.focus(&self.root_focus, cx);
            }
            "enter" => self.run_command(cx),
            _ => {
                if keystroke.modifiers.control && keystroke.key == "v" {
                    if let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.command.push_str(&pasted);
                    }
                } else if let Some(text) = &keystroke.key_char
                    && !text.is_empty()
                    && !text.chars().any(|c| c.is_control())
                {
                    self.command.push_str(text);
                }
            }
        }
        cx.notify();
    }

    fn run_command(&mut self, cx: &mut Context<Self>) {
        if self.running_command.is_some() {
            return;
        }
        let command = self.command.trim().to_owned();
        if command.is_empty() {
            return;
        }
        crate::log::info(format_args!("running under strace: {command}"));
        self.running_command = Some(command.clone());
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let run = command.clone();
            let result = cx
                .background_executor()
                .spawn(async move { syslumen::run::trace_command(&run) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.running_command = None;
                match result {
                    Ok((trace, status)) => {
                        this.load_trace(trace, format!("run: {command}").into());
                        if !status.success() {
                            this.error = Some(AppError::Command(format!(
                                "exited with {status}; the trace is still loaded"
                            )));
                        }
                    }
                    Err(err) => {
                        this.error =
                            Some(AppError::Command(format!("Could not run strace: {err}")));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn format_time(t_ns: u64) -> String {
        let total_ms = t_ns / 1_000_000;
        let ms = total_ms % 1000;
        let secs = total_ms / 1000;
        let s = secs % 60;
        let m = (secs / 60) % 60;
        let h = (secs / 3600) % 24;
        format!("{h:02}:{m:02}:{s:02}.{ms:03}")
    }

    fn format_dur(dur: Option<u64>) -> String {
        match dur {
            Some(ns) if ns >= 1_000_000 => format!("{:.2} ms", ns as f64 / 1e6),
            Some(ns) if ns >= 1_000 => format!("{:.1} us", ns as f64 / 1e3),
            Some(ns) => format!("{ns} ns"),
            None => "-".to_owned(),
        }
    }

    fn ret_text(event: &Event, text: &str) -> String {
        match &event.ret {
            Ret::Int(value) => value.to_string(),
            Ret::Errno(span) => format!("-1 {}", span.as_str(text)),
            Ret::Unknown => "?".to_owned(),
        }
    }

    fn category_color(name: &str) -> u32 {
        match name {
            "read" | "write" | "pread64" | "pwrite64" | "readv" | "writev" => palette().cat_file,
            "openat" | "open" | "close" | "stat" | "fstat" | "newfstatat" | "statx" | "access"
            | "lseek" | "getdents64" => palette().accent,
            "mmap" | "mprotect" | "munmap" | "brk" | "mremap" => palette().cat_mem,
            "clone" | "clone3" | "execve" | "exit" | "exit_group" | "wait4" => palette().warning,
            "futex" | "rt_sigprocmask" | "rt_sigaction" | "nanosleep" | "clock_nanosleep" => {
                palette().cat_lock
            }
            "socket" | "connect" | "accept" | "accept4" | "sendto" | "recvfrom" | "bind"
            | "listen" => palette().cat_net,
            _ => palette().muted_dim,
        }
    }

    fn kv(label: &str, value: String) -> impl IntoElement {
        div()
            .flex()
            .gap_2()
            .text_xs()
            .child(
                div()
                    .w(px(64.))
                    .flex_shrink_0()
                    .text_color(rgb(muted()))
                    .child(label.to_owned()),
            )
            .child(div().flex_1().child(value))
    }

    /// Makes a control reachable with Tab and activatable with Enter or Space.
    fn activate(
        el: gpui::Stateful<Div>,
        entity: Entity<Self>,
        focusable: bool,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<Div> {
        el.tab_stop(focusable)
            .focus(|style| style.border_color(rgb(accent())))
            .on_key_down({
                let entity = entity.clone();
                move |event: &KeyDownEvent, _window, cx| {
                    let key = event.keystroke.key.as_str();
                    if key == "enter" || key == "space" {
                        entity.update(cx, |this, cx| {
                            action(this, cx);
                            cx.notify();
                        });
                    }
                }
            })
    }

    fn tab_button(
        entity: Entity<Self>,
        id: &'static str,
        label: &'static str,
        tab: Tab,
        active: Tab,
        tip: Entity<TooltipView>,
        focusable: bool,
    ) -> impl IntoElement {
        let key_entity = entity.clone();
        Self::activate(
            div()
                .id(id)
                .px_3()
                .py_1()
                .rounded_md()
                .bg(rgb(if tab == active { panel() } else { bg() }))
                .text_color(rgb(if tab == active { text() } else { muted() }))
                .hover(|style| style.bg(rgb(palette().hover)))
                .tooltip(Self::tooltip_builder(tip))
                .tooltip_show_delay(Self::tooltip_delay())
                .on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| {
                        this.tab = tab;
                        cx.notify();
                    });
                })
                .child(label)
                .role(Role::Tab)
                .aria_selected(tab == active)
                .aria_label(format!("{label} tab"))
                .aria_keyshortcuts(match tab {
                    Tab::Events => "1",
                    Tab::Timeline => "2",
                    Tab::Summary => "3",
                    Tab::Diff => "4",
                }),
            key_entity,
            focusable,
            move |this, _cx| this.tab = tab,
        )
    }

    fn control_button(
        entity: Entity<Self>,
        id: &'static str,
        label: &'static str,
        action: fn(&mut Self),
        tip: Entity<TooltipView>,
    ) -> impl IntoElement {
        div()
            .id(id)
            .px_2()
            .py_1()
            .rounded_md()
            .bg(rgb(panel()))
            .border_1()
            .border_color(rgb(border()))
            .text_xs()
            .hover(|style| style.bg(rgb(palette().hover)))
            .tooltip(Self::tooltip_builder(tip))
            .tooltip_show_delay(Self::tooltip_delay())
            .on_click(move |_, _, cx| {
                entity.update(cx, |this, cx| {
                    action(this);
                    cx.notify();
                });
            })
            .child(label)
            .role(Role::Button)
            .aria_label(label)
    }

    pub fn root_focus(&self) -> FocusHandle {
        self.root_focus.clone()
    }

    fn load_demo(&mut self, cx: &mut Context<Self>) {
        let trace = syslumen::model::parse(include_str!("../../samples/demo.log"));
        self.load_trace(trace, "demo.log".into());
        cx.notify();
    }

    fn pick_compare(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut chosen = None;
            let mut error = None;
            match SelectedFiles::open_file()
                .title("Choose a trace to compare")
                .accept_label("Compare")
                .modal(true)
                .multiple(false)
                .filter(FileFilter::new("Trace files").glob("*.log").glob("*.txt"))
                .send()
                .await
            {
                Ok(request) => match request.response() {
                    Ok(files) => {
                        chosen = files
                            .uris()
                            .first()
                            .and_then(|uri| url::Url::parse(uri.as_str()).ok())
                            .and_then(|url| url.to_file_path().ok());
                    }
                    Err(err) => error = Self::portal_error(&err),
                },
                Err(err) => error = Self::portal_error(&err),
            }
            let Some(path) = chosen else {
                if let Some(message) = error {
                    let _ = this.update(cx, |this, cx| {
                        this.error = Some(AppError::Portal(message));
                        cx.notify();
                    });
                }
                return;
            };
            let read_path = path.clone();
            let loaded = cx
                .background_executor()
                .spawn(async move { syslumen::model::parse_file(&read_path) })
                .await;
            let label = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("trace")
                .to_owned();
            let _ = this.update(cx, |this, cx| {
                match loaded {
                    Ok(trace) => {
                        this.compare = Some(Arc::new(trace));
                        this.compare_label = Some(label.into());
                        this.tab = Tab::Diff;
                    }
                    Err(err) => {
                        this.error = Some(AppError::File {
                            action: "Could not open",
                            path: path.display().to_string(),
                            message: err.to_string(),
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// First event where the two traces differ, scanning at most 100k events.
    fn sequence_divergence(&self) -> Option<(usize, String, String)> {
        const SCAN_LIMIT: usize = 100_000;
        let other = self.compare.as_ref()?;
        let text = self.trace.text.as_str();
        let other_text = other.text.as_str();
        let mut index = 0;
        while index < self.trace.events.len() && index < other.events.len() && index < SCAN_LIMIT {
            let a = &self.trace.events[index];
            let b = &other.events[index];
            if a.name.as_str(text) != b.name.as_str(other_text)
                || a.args.as_str(text) != b.args.as_str(other_text)
            {
                return Some((
                    index,
                    format!("{} {}", a.name.as_str(text), a.args.as_str(text)),
                    format!(
                        "{} {}",
                        b.name.as_str(other_text),
                        b.args.as_str(other_text)
                    ),
                ));
            }
            index += 1;
        }
        if self.trace.events.len() == other.events.len() || index >= SCAN_LIMIT {
            None
        } else {
            Some((
                index,
                event_signature(self.trace.events.get(index), text),
                event_signature(other.events.get(index), other_text),
            ))
        }
    }

    fn diff_rows(&self) -> Option<Vec<DiffRow>> {
        let other = self.compare.as_ref()?;
        let other_summary = other.summary();
        let mut map: HashMap<&str, DiffRow> = HashMap::new();
        for agg in &self.summary.by_name {
            let row = map.entry(agg.name.as_str()).or_insert_with(|| DiffRow {
                name: agg.name.clone(),
                ..DiffRow::default()
            });
            row.base_calls = agg.count;
            row.base_ns = agg.total_ns;
            row.base_errors = agg.errors;
        }
        for agg in &other_summary.by_name {
            let row = map.entry(agg.name.as_str()).or_insert_with(|| DiffRow {
                name: agg.name.clone(),
                ..DiffRow::default()
            });
            row.other_calls = agg.count;
            row.other_ns = agg.total_ns;
            row.other_errors = agg.errors;
        }
        let mut rows: Vec<DiffRow> = map.into_values().collect();
        rows.sort_by(|a, b| {
            let a_delta = (a.base_calls as i64 - a.other_calls as i64).unsigned_abs();
            let b_delta = (b.base_calls as i64 - b.other_calls as i64).unsigned_abs();
            b_delta.cmp(&a_delta).then_with(|| a.name.cmp(&b.name))
        });
        Some(rows)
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
                                        this.settings.detail_width,
                                    ));
                                    cx.notify();
                                }),
                            ),
                    );
                    panes = panes.child(
                        div()
                            .w(px(self.settings.detail_width))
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
                    div()
                        .id("confirm-open")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(accent()))
                        .bg(rgb(palette().accent_bg))
                        .hover(|style| style.bg(rgb(palette().accent_hover)))
                        .on_click({
                            let entity = entity.clone();
                            let paths = paths.clone();
                            move |_, _, cx| {
                                entity.update(cx, |this, cx| {
                                    this.pending_open = None;
                                    this.open_paths_now(&paths, cx);
                                });
                            }
                        })
                        .child("Open anyway"),
                )
                .child(
                    div()
                        .id("cancel-open")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(border()))
                        .hover(|style| style.bg(rgb(palette().hover)))
                        .on_click({
                            let entity = entity.clone();
                            move |_, _, cx| {
                                entity.update(cx, |this, cx| {
                                    this.pending_open = None;
                                    cx.notify();
                                });
                            }
                        })
                        .child("Cancel"),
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
            .text_size(px(match self.settings.font_size {
                0 => 12.,
                2 => 15.,
                _ => 13.,
            }))
            .child(header)
            .children(confirm_bar)
            .children(error_banner)
            .child(body)
            .children(if self.show_help {
                Some(self.render_help(entity.clone()))
            } else {
                None
            })
            .children(if self.show_settings {
                Some(self.render_settings(entity.clone()))
            } else {
                None
            })
            .children(if self.show_export_menu {
                Some(self.render_export_menu(entity.clone()))
            } else {
                None
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                if !paths.paths().is_empty() {
                    this.open_paths(paths.paths(), cx);
                }
            }))
            .on_key_down(cx.listener(Self::on_root_key_down))
    }
}

#[derive(Clone, Debug, Default)]
struct DiffRow {
    name: String,
    base_calls: usize,
    other_calls: usize,
    base_ns: u64,
    other_ns: u64,
    base_errors: usize,
    other_errors: usize,
}

fn event_signature(event: Option<&Event>, text: &str) -> String {
    match event {
        Some(event) => format!("{} {}", event.name.as_str(text), event.args.as_str(text)),
        None => "<end>".to_owned(),
    }
}

fn ret_key(ret: &Ret) -> (u8, i64) {
    match ret {
        Ret::Int(value) => (0, *value),
        Ret::Errno(_) => (1, 0),
        Ret::Unknown => (2, 0),
    }
}

/// Escapes one CSV cell and neutralizes spreadsheet formulas.
///
/// A cell that starts with `=`, `+`, `-`, `@`, tab or carriage return can be
/// executed as a formula when the file is opened in Excel or LibreOffice, so it
/// gets a leading apostrophe (the usual spreadsheet text marker).
fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn markdown_escape(value: &str) -> String {
    value.replace('|', "\\|").replace(['\n', '\r'], " ")
}

fn write_export(
    out: &mut impl std::io::Write,
    format: ExportFormat,
    label: &str,
    trace: &Trace,
    indices: &[u32],
) -> std::io::Result<()> {
    let text = trace.text.as_str();
    match format {
        ExportFormat::Csv => {
            writeln!(out, "time,pid,syscall,args,result,duration_ns,raw")?;
            for &index in indices {
                let event = &trace.events[index as usize];
                writeln!(
                    out,
                    "{},{},{},{},{},{},{}",
                    SyslumenApp::format_time(event.t_ns),
                    event.pid,
                    event.name.as_str(text),
                    csv_escape(event.args.as_str(text)),
                    csv_escape(&SyslumenApp::ret_text(event, text)),
                    event.dur_ns.unwrap_or(0),
                    csv_escape(event.raw.as_str(text)),
                )?;
            }
        }
        ExportFormat::Json => {
            write!(out, "[")?;
            for (position, &index) in indices.iter().enumerate() {
                let event = &trace.events[index as usize];
                if position > 0 {
                    write!(out, ",")?;
                }
                write!(
                    out,
                    "\n  {{\"time\":\"{}\",\"pid\":{},\"syscall\":\"{}\",\"args\":\"{}\",\"result\":\"{}\",\"duration_ns\":{},\"raw\":\"{}\"}}",
                    SyslumenApp::format_time(event.t_ns),
                    event.pid,
                    json_escape(event.name.as_str(text)),
                    json_escape(event.args.as_str(text)),
                    json_escape(&SyslumenApp::ret_text(event, text)),
                    event.dur_ns.unwrap_or(0),
                    json_escape(event.raw.as_str(text)),
                )?;
            }
            writeln!(out, "\n]")?;
        }
        ExportFormat::Markdown => {
            writeln!(
                out,
                "# {label}\n\n{} of {} events visible\n\n| time | pid | syscall | args | result | duration |\n|---|---|---|---|---|---|",
                indices.len(),
                trace.events.len()
            )?;
            for &index in indices {
                let event = &trace.events[index as usize];
                writeln!(
                    out,
                    "| {} | {} | {} | {} | {} | {} |",
                    SyslumenApp::format_time(event.t_ns),
                    event.pid,
                    markdown_escape(event.name.as_str(text)),
                    markdown_escape(event.args.as_str(text)),
                    markdown_escape(&SyslumenApp::ret_text(event, text)),
                    SyslumenApp::format_dur(event.dur_ns),
                )?;
            }
        }
        ExportFormat::Html => {
            writeln!(out, "<!doctype html>")?;
            writeln!(
                out,
                "<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">"
            )?;
            writeln!(out, "<title>Syslumen - {}</title>", html_escape(label))?;
            writeln!(out, "<style>{HTML_STYLE}</style></head><body>")?;
            writeln!(out, "<h1>{}</h1>", html_escape(label))?;
            writeln!(
                out,
                "<p class=\"meta\">{} of {} events visible</p>",
                indices.len(),
                trace.events.len()
            )?;
            writeln!(
                out,
                "<input id=\"q\" type=\"search\" placeholder=\"filter events...\" autocomplete=\"off\">"
            )?;
            writeln!(
                out,
                "<table id=\"t\"><thead><tr><th>time</th><th>pid</th><th>syscall</th><th>args</th><th>result</th><th>duration</th></tr></thead><tbody>"
            )?;
            for &index in indices {
                let event = &trace.events[index as usize];
                let class = if event.flags.contains(EventFlags::ERROR) {
                    " class=\"err\""
                } else {
                    ""
                };
                writeln!(
                    out,
                    "<tr{class}><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    SyslumenApp::format_time(event.t_ns),
                    event.pid,
                    html_escape(event.name.as_str(text)),
                    html_escape(event.args.as_str(text)),
                    html_escape(&SyslumenApp::ret_text(event, text)),
                    SyslumenApp::format_dur(event.dur_ns),
                )?;
            }
            writeln!(out, "</tbody></table>")?;
            writeln!(out, "<script>{HTML_SCRIPT}</script>")?;
            writeln!(out, "</body></html>")?;
        }
    }
    Ok(())
}

const HTML_STYLE: &str = "body{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;margin:24px;color:#1b2229;background:#fff}\
h1{font-size:18px;margin:0 0 4px}.meta{color:#5c6672;font-size:12px;margin:0 0 12px}\
input{padding:6px 10px;width:min(360px,100%);margin:0 0 16px;border:1px solid #d3d8de;border-radius:6px}\
table{border-collapse:collapse;font-size:12px;width:100%}\
th,td{text-align:left;padding:3px 8px;border-bottom:1px solid #eef0f3;white-space:pre}\
th{position:sticky;top:0;background:#f6f7f9}tr.err td{background:#fbe3e1}td:nth-child(2){text-align:right}";

const HTML_SCRIPT: &str = "document.getElementById('q').addEventListener('input',function(e){\
var q=e.target.value.toLowerCase();\
document.querySelectorAll('#t tbody tr').forEach(function(row){\
row.hidden=q&&row.textContent.toLowerCase().indexOf(q)<0;});});";

fn html_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn csv_escape(value: &str) -> String {
    let value = match value.chars().next() {
        Some('=' | '+' | '-' | '@' | '\t' | '\r') => format!("'{value}"),
        _ => value.to_owned(),
    };
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

/// One parsed filter query, compiled once per filter change.
struct QueryMatcher {
    terms: Vec<QueryTerm>,
}

struct QueryTerm {
    negate: bool,
    kind: QueryKind,
}

enum QueryKind {
    Text(String),
    Field(String, String),
    Regex(regex::Regex),
}

impl QueryMatcher {
    /// Splits terms by spaces. A term is `re:<pattern>`, `field:value`, a plain
    /// substring, or any of those negated with a leading `-`.
    fn new(query: &str) -> Self {
        let terms = query
            .split_whitespace()
            .filter_map(|raw| {
                let (negate, term) = match raw.strip_prefix('-') {
                    Some(rest) => (true, rest),
                    None => (false, raw),
                };
                if term.is_empty() {
                    return None;
                }
                let kind = if let Some(pattern) = term.strip_prefix("re:") {
                    match regex::Regex::new(pattern) {
                        Ok(regex) => QueryKind::Regex(regex),
                        Err(_) => QueryKind::Text(term.to_owned()),
                    }
                } else if let Some((key, value)) = term.split_once(':') {
                    QueryKind::Field(key.to_owned(), value.to_owned())
                } else {
                    QueryKind::Text(term.to_owned())
                };
                Some(QueryTerm { negate, kind })
            })
            .collect();
        Self { terms }
    }

    fn matches(&self, event: &Event, text: &str) -> bool {
        self.terms.iter().all(|term| term.matches(event, text))
    }
}

impl QueryTerm {
    fn matches(&self, event: &Event, text: &str) -> bool {
        let matched = match &self.kind {
            QueryKind::Text(value) => {
                contains_ci(event.name.as_str(text), value)
                    || contains_ci(event.args.as_str(text), value)
                    || value.parse::<u32>().is_ok_and(|pid| pid == event.pid)
            }
            QueryKind::Field(key, value) => match key.as_str() {
                "pid" | "tid" | "thread" => event.pid.to_string().contains(value.as_str()),
                "syscall" | "name" => contains_ci(event.name.as_str(text), value),
                "path" | "arg" | "args" => contains_ci(event.args.as_str(text), value),
                "errno" | "error" => contains_ci(&SyslumenApp::ret_text(event, text), value),
                _ => {
                    contains_ci(event.name.as_str(text), key)
                        || contains_ci(event.args.as_str(text), key)
                }
            },
            QueryKind::Regex(regex) => {
                regex.is_match(event.name.as_str(text)) || regex.is_match(event.args.as_str(text))
            }
        };
        matched != self.negate
    }
}

fn contains_ci(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    let needle = needle_lower.as_bytes();
    let hay = haystack.as_bytes();
    hay.windows(needle.len()).any(|window| {
        window
            .iter()
            .zip(needle)
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
    })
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
        ExportFormat, QueryMatcher, SortColumn, SyslumenApp, Tab, contains_ci, csv_escape,
        json_escape, markdown_escape, timeline_window, write_export,
    };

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
        for overlay in 0..3 {
            window
                .update(cx, |app, _, _| {
                    app.show_help = overlay == 0;
                    app.show_settings = overlay == 1;
                    app.show_export_menu = overlay == 2;
                })
                .unwrap();
            cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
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
        for tab in [Tab::Events, Tab::Timeline, Tab::Summary, Tab::Diff] {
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
                    app.settings.window_width,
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
        assert!(html.contains("<td>openat</td>"));
        assert!(html.contains("&lt;&amp;&gt;"));
        assert!(!html.contains("<&>"));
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
                app.settings.column_widths = [300.0, 300.0, 300.0, 300.0, 300.0];
                app.settings.detail_width = 700.0;
                app.reset_layout();
                assert_eq!(app.settings.detail_width, 320.0);
                app.settings.column_widths = [300.0, 300.0, 300.0, 300.0, 300.0];
                app.query = "openat".to_owned();
                app.sort = Some((SortColumn::Duration, false));
                app.reset_columns();
                assert_eq!(
                    app.settings.column_widths,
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
                app.settings.column_widths[0] = 100.0;
                app.resize_by(0, 20.0, None);
                assert_eq!(app.settings.column_widths[0], 120.0);
                app.resize_by(0, -10_000.0, None);
                assert_eq!(app.settings.column_widths[0], 40.0);
                app.resize_by(0, 10_000.0, None);
                assert_eq!(app.settings.column_widths[0], super::MAX_COLUMN_WIDTH);
                // A limit keeps the args column from being squeezed away.
                app.settings.column_widths = crate::settings::DEFAULT_COLUMN_WIDTHS;
                let limit = super::column_limit(
                    942.0,
                    &app.settings.column_widths,
                    app.settings.args_width,
                    0,
                );
                app.resize_by(0, 10_000.0, Some(limit));
                assert_eq!(app.settings.column_widths[0], limit);
                let total: f32 =
                    app.settings.column_widths.iter().sum::<f32>() + app.settings.args_width;
                assert!(total <= super::available_width(942.0) + 0.01);
                // Args itself can be dragged too.
                app.settings.args_width = 464.0;
                app.resize_by(5, 30.0, None);
                assert_eq!(app.settings.args_width, 494.0);
                assert!(
                    super::column_limit(200.0, &crate::settings::DEFAULT_COLUMN_WIDTHS, 400.0, 0)
                        >= 40.0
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
            })
            .unwrap();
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
        let (fitted, args) = super::fit_columns(widths, 400.0, 942.0);
        let total: f32 = fitted.iter().sum::<f32>() + args;
        assert!(total <= super::available_width(942.0) + 0.01);
        assert!(args >= super::ARGS_MIN_WIDTH);
        assert!(fitted.iter().all(|width| *width >= super::MIN_COLUMN_WIDTH));
        // A wide window keeps the stored widths.
        assert_eq!(super::fit_columns(widths, 400.0, 4000.0), (widths, 400.0));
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
}
