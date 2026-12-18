use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::settings::{Density, ExportFormat, SavedFilter, Settings};
use accesskit::Role;
use ashpd::desktop::file_chooser::{FileFilter, SelectedFiles};
use gpui::{
    AnyElement, AnyView, App, Bounds, ClipboardItem, Context, Div, Entity, ExternalPaths,
    FocusHandle, Hsla, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, Render,
    ScrollStrategy, SharedString, UniformListScrollHandle, Window, canvas, div, fill, point,
    prelude::*, px, rgb, rgba, size, uniform_list,
};
use syslumen::model::{
    AppendState, Event, EventFlags, EventKind, NameAgg, Ret, Summary, Trace, TraceText,
};

mod panels;
mod table;
mod timeline;

const BG: u32 = 0x0e1116;
const PANEL: u32 = 0x11161d;
const BORDER: u32 = 0x1f2731;
const MUTED: u32 = 0x8b98a9;
const TEXT: u32 = 0xd7dde6;
const ERROR_TEXT: u32 = 0xff9b9b;
const ROW_ALT: u32 = 0x10151b;
const SELECTED: u32 = 0x1b2a3a;
const ACCENT: u32 = 0x36c692;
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
            .bg(rgb(0x1f2731))
            .border_1()
            .border_color(rgb(0x33404f))
            .text_xs()
            .text_color(rgb(0xe6edf3))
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
    timeline_geometry: std::rc::Rc<std::cell::Cell<(f32, f32, f64, f64)>>,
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
            timeline_geometry: std::rc::Rc::new(std::cell::Cell::new((0.0, 0.0, 0.0, 0.0))),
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
                            texts.push(std::fs::read_to_string(path)?);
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
        self.label = label;
        self.loaded = true;
        self.error = None;
        self.selected = None;
        self.query.clear();
        self.errors_only = false;
        self.min_duration_index = 0;
        self.zoom = 1.0;
        self.pan = 0.5;
        self.apply_filter();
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
            && MIN_DURATIONS[self.min_duration_index] == 0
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
                Some(agg) => {
                    agg.count += 1;
                    agg.total_ns += duration;
                    if failed {
                        agg.errors += 1;
                    }
                }
                None => summary.by_name.push(NameAgg {
                    name: name.to_owned(),
                    count: 1,
                    total_ns: duration,
                    errors: usize::from(failed),
                }),
            }
        }
        summary
            .by_name
            .sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
        self.summary = summary;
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
        if self
            .selected
            .is_some_and(|index| index >= self.trace.events.len())
        {
            self.selected = None;
        }
        self.apply_filter();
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
        if self.min_duration_index > 0 {
            label.push_str(&format!(
                " + >= {}",
                Self::format_dur(Some(MIN_DURATIONS[self.min_duration_index]))
            ));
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
                window.focus(&self.root_focus, cx);
            }
            "enter" => self.save_note(cx),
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
        let min_duration = MIN_DURATIONS[self.min_duration_index];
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
        if self.focus.is_focused(window) || self.command_focus.is_focused(window) {
            return;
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
            "/" => window.focus(&self.focus, cx),
            "?" => {
                self.show_help = !self.show_help;
                cx.notify();
            }
            "b" => {
                if let Some(index) = self.selected {
                    self.toggle_bookmark(index, cx);
                }
            }
            "n" => {
                if self.selected.is_some() {
                    window.focus(&self.note_focus, cx);
                }
            }
            "e" => {
                self.errors_only = !self.errors_only;
                self.apply_filter();
                cx.notify();
            }
            "d" => {
                self.min_duration_index = (self.min_duration_index + 1) % MIN_DURATIONS.len();
                self.apply_filter();
                cx.notify();
            }
            "x" => {
                self.bookmarked_only = !self.bookmarked_only;
                self.apply_filter();
                cx.notify();
            }
            "f" => self.toggle_follow(cx),
            "o" => self.pick_file(cx),
            "s" => {
                self.show_settings = !self.show_settings;
                self.show_help = false;
                cx.notify();
            }
            "h" => {
                self.show_help = !self.show_help;
                self.show_settings = false;
                cx.notify();
            }
            "escape" => {
                if self.show_help {
                    self.show_help = false;
                } else if self.show_settings {
                    self.show_settings = false;
                } else if self.selected.is_some() {
                    self.selected = None;
                    self.copied = false;
                } else if !self.query.is_empty() {
                    self.query.clear();
                    self.apply_filter();
                }
                cx.notify();
            }
            _ => {}
        }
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
            "read" | "write" | "pread64" | "pwrite64" | "readv" | "writev" => 0x4aa8ff,
            "openat" | "open" | "close" | "stat" | "fstat" | "newfstatat" | "statx" | "access"
            | "lseek" | "getdents64" => 0x36c692,
            "mmap" | "mprotect" | "munmap" | "brk" | "mremap" => 0xb18cff,
            "clone" | "clone3" | "execve" | "exit" | "exit_group" | "wait4" => 0xffb454,
            "futex" | "rt_sigprocmask" | "rt_sigaction" | "nanosleep" | "clock_nanosleep" => {
                0xff7b72
            }
            "socket" | "connect" | "accept" | "accept4" | "sendto" | "recvfrom" | "bind"
            | "listen" => 0x5ad1d1,
            _ => 0x6b7686,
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
                    .text_color(rgb(MUTED))
                    .child(label.to_owned()),
            )
            .child(div().flex_1().child(value))
    }

    /// Makes a control reachable with Tab and activatable with Enter or Space.
    fn activate(
        el: gpui::Stateful<Div>,
        entity: Entity<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<Div> {
        el.tab_stop(true)
            .focus(|style| style.border_color(rgb(ACCENT)))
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
    ) -> impl IntoElement {
        let key_entity = entity.clone();
        Self::activate(
            div()
                .id(id)
                .px_3()
                .py_1()
                .rounded_md()
                .bg(rgb(if tab == active { PANEL } else { BG }))
                .text_color(rgb(if tab == active { TEXT } else { MUTED }))
                .hover(|style| style.bg(rgb(0x161d26)))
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
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .text_xs()
            .hover(|style| style.bg(rgb(0x1b2430)))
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
        let footer = self.render_footer();

        let content: AnyElement = match active_tab {
            Tab::Events => {
                let table = self.render_events(
                    trace.clone(),
                    visible.clone(),
                    entity.clone(),
                    selected,
                    cx,
                );
                let mut panes = div().flex().flex_1().overflow_hidden().child(table);
                if let Some(detail) = detail {
                    panes = panes.child(
                        div()
                            .w(px(320.))
                            .h_full()
                            .flex_shrink_0()
                            .border_l_1()
                            .border_color(rgb(BORDER))
                            .id("detail-pane")
                            .bg(rgb(PANEL))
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
                .bg(rgb(0x2a1518))
                .border_b_1()
                .border_color(rgb(0x4a2026))
                .text_xs()
                .text_color(rgb(ERROR_TEXT))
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
                .bg(rgb(0x2a2515))
                .border_b_1()
                .border_color(rgb(0x4a4020))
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
                        .border_color(rgb(ACCENT))
                        .bg(rgb(0x14301f))
                        .hover(|style| style.bg(rgb(0x1a4029)))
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
                        .border_color(rgb(BORDER))
                        .hover(|style| style.bg(rgb(0x1b2430)))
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
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_size(px(match self.settings.font_size {
                0 => 12.,
                2 => 15.,
                _ => 13.,
            }))
            .child(header)
            .children(confirm_bar)
            .children(error_banner)
            .child(body)
            .child(footer)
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
    }
    Ok(())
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

impl SyslumenApp {
    fn render_header(&mut self, entity: Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let label = self.label.clone();
        let trace = self.trace.clone();
        let summary = self.summary.clone();
        let stats = trace.stats;
        let tip_open = self.tip("Open a trace file from disk.", cx);
        let tip_settings = self.tip(
            "Settings: row density, tooltip delay and restoring the last trace.",
            cx,
        );
        let tip_help = self.tip("Open help: concepts, colors, filters and shortcuts.", cx);
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_base().child("Syslumen"))
                    .child(div().text_color(rgb(MUTED)).child(if self.loading {
                        "opening...".to_owned()
                    } else {
                        label.to_string()
                    }))
                    .children(self.status.as_ref().map(|(message, _)| {
                        div()
                            .text_xs()
                            .text_color(rgb(ACCENT))
                            .child(message.clone())
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .children(self.loaded.then(|| {
                        div().text_xs().text_color(rgb(MUTED)).child(format!(
                            "{} events  |  {} syscalls  |  {} errors  |  {} unparsed",
                            trace.events.len(),
                            summary.syscalls,
                            summary.errors,
                            stats.unparsed
                        ))
                    }))
                    .child(Self::activate(
                        div()
                            .id("open-file")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(BORDER))
                            .text_xs()
                            .hover(|style| style.bg(rgb(0x1b2430)))
                            .tooltip(Self::tooltip_builder(tip_open.clone()))
                            .tooltip_show_delay(Self::tooltip_delay())
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.pick_file(cx);
                                    });
                                }
                            })
                            .child("Open...")
                            .role(Role::Button)
                            .aria_label("Open a trace file"),
                        entity.clone(),
                        |this, cx| this.pick_file(cx),
                    ))
                    .child(Self::activate(
                        div()
                            .id("settings-button")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(BORDER))
                            .text_xs()
                            .hover(|style| style.bg(rgb(0x1b2430)))
                            .tooltip(Self::tooltip_builder(tip_settings))
                            .tooltip_show_delay(Self::tooltip_delay())
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.show_settings = !this.show_settings;
                                        this.show_help = false;
                                        cx.notify();
                                    });
                                }
                            })
                            .child("settings")
                            .role(Role::Button)
                            .aria_label("Open settings"),
                        entity.clone(),
                        |this, _cx| {
                            this.show_settings = !this.show_settings;
                            this.show_help = false;
                        },
                    ))
                    .child(Self::activate(
                        div()
                            .id("help-button")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(BORDER))
                            .text_xs()
                            .hover(|style| style.bg(rgb(0x1b2430)))
                            .tooltip(Self::tooltip_builder(tip_help))
                            .tooltip_show_delay(Self::tooltip_delay())
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.show_help = !this.show_help;
                                        this.show_settings = false;
                                        cx.notify();
                                    });
                                }
                            })
                            .child("? help")
                            .role(Role::Button)
                            .aria_label("Open help")
                            .aria_keyshortcuts("?"),
                        entity.clone(),
                        |this, _cx| {
                            this.show_help = !this.show_help;
                            this.show_settings = false;
                        },
                    )),
            );
        header.into_any_element()
    }
}

impl SyslumenApp {
    fn render_tabs(&mut self, entity: Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let active_tab = self.tab;
        let tip_events = self.tip(
            "Table of every syscall: time, thread, syscall, arguments, result, duration.",
            cx,
        );
        let tip_timeline = self.tip(
            "Syscalls over time, one lane per thread. Use the zoom controls.",
            cx,
        );
        let tip_summary = self.tip(
            "Syscalls ranked by how often they run and how much time they take.",
            cx,
        );
        let tip_diff = self.tip(
            "Compare the open trace against a second one, syscall by syscall.",
            cx,
        );
        let tab_bar = div()
            .flex()
            .items_center()
            .gap_1()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(Self::tab_button(
                entity.clone(),
                "tab-events",
                "Events",
                Tab::Events,
                active_tab,
                tip_events,
            ))
            .child(Self::tab_button(
                entity.clone(),
                "tab-timeline",
                "Timeline",
                Tab::Timeline,
                active_tab,
                tip_timeline,
            ))
            .child(Self::tab_button(
                entity.clone(),
                "tab-summary",
                "Summary",
                Tab::Summary,
                active_tab,
                tip_summary,
            ))
            .child(Self::tab_button(
                entity.clone(),
                "tab-diff",
                "Diff",
                Tab::Diff,
                active_tab,
                tip_diff,
            ));
        tab_bar.into_any_element()
    }
}

impl SyslumenApp {
    fn render_footer(&self) -> AnyElement {
        let guide = |key: &'static str, text: &'static str| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_xs()
                .text_color(rgb(MUTED))
                .child(
                    div()
                        .px_1()
                        .rounded_sm()
                        .bg(rgb(PANEL))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .child(key),
                )
                .child(text)
        };
        let footer = div()
            .flex()
            .items_center()
            .gap_4()
            .px_3()
            .py_1()
            .border_t_1()
            .border_color(rgb(BORDER))
            .child(guide("drop", "open a trace"))
            .child(guide("click", "select event"))
            .child(guide("type", "filter"))
            .child(guide("esc", "clear"))
            .child(guide("?", "help"));
        footer.into_any_element()
    }
}

impl SyslumenApp {
    fn render_filter_bar(
        &mut self,
        entity: Entity<Self>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let trace = self.trace.clone();
        let query = self.query.clone();
        let errors_only = self.errors_only;
        let follow = self.follow;
        let bookmarked_only = self.bookmarked_only;
        let bookmark_count = self.bookmarks.len();
        let notes_only = self.notes_only;
        let note_count = self.notes.len();
        let time_range = self.time_range;
        let export_label = format!("Export {}", self.settings.export_format.label());
        let min_duration = MIN_DURATIONS[self.min_duration_index];
        let has_filter = !query.is_empty() || errors_only || min_duration > 0;
        let saved_filters = self.settings.saved_filters.clone();
        let visible_count = self.visible.len();
        let focused = self.focus.is_focused(window);
        let focus = self.focus.clone();
        let tip_search = self.tip(
            "Filter events by syscall name, file path, or thread id. Type to narrow the table.",
            cx,
        );
        let tip_errors = self.tip("Show only syscalls that returned an error.", cx);
        let tip_duration = self.tip(
            "Hide fast syscalls. Click to cycle: any, 10 us, 100 us, 1 ms, 10 ms.",
            cx,
        );
        let tip_clear = self.tip("Clear the filter text.", cx);
        let tip_export = self.tip("Save the filtered events as a CSV file.", cx);
        let tip_save_filter = self.tip("Save the current filter so it can be reused.", cx);
        let tip_saved_filter = self.tip("Apply this saved filter.", cx);
        let tip_delete_filter = self.tip("Remove this saved filter.", cx);
        let tip_notes = self.tip(
            "Show only events that have a note. Add notes in the detail pane.",
            cx,
        );
        let tip_bookmarks = self.tip(
            "Show only bookmarked events. Press b or use the star button to bookmark one.",
            cx,
        );
        let tip_follow = self.tip(
            "Reload the trace automatically as the file grows (like tail -f).",
            cx,
        );
        let filter_bar = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .id("search")
                    .tooltip(Self::tooltip_builder(tip_search))
                    .tooltip_show_delay(Self::tooltip_delay())
                    .flex()
                    .items_center()
                    .w(px(380.))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(rgb(PANEL))
                    .border_1()
                    .border_color(rgb(if focused { ACCENT } else { BORDER }))
                    .track_focus(&focus)
                    .role(Role::TextInput)
                    .aria_label("Filter events")
                    .aria_value(query.clone())
                    .on_key_down(cx.listener(Self::on_search_key_down))
                    .on_click(cx.listener(|this, _, window, cx| {
                        window.focus(&this.focus, cx);
                    }))
                    .child(
                        div()
                            .flex_1()
                            .text_color(rgb(if query.is_empty() { MUTED } else { TEXT }))
                            .child(if query.is_empty() {
                                "filter: syscall, path, pid...".to_owned()
                            } else {
                                format!("{query}|")
                            }),
                    )
                    .children((!query.is_empty()).then(|| {
                        div()
                            .id("clear-filter")
                            .px_1()
                            .rounded_sm()
                            .text_color(rgb(MUTED))
                            .hover(|style| style.bg(rgb(0x1b2430)))
                            .tooltip(Self::tooltip_builder(tip_clear))
                            .tooltip_show_delay(Self::tooltip_delay())
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.query.clear();
                                        this.apply_filter();
                                        cx.notify();
                                    });
                                }
                            })
                            .child("x")
                    }))
                    .tab_stop(true)
                    .focus(|style| style.border_color(rgb(ACCENT)))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.query.clear();
                            this.apply_filter();
                            cx.notify();
                        }
                    })),
            )
            .child(
                div()
                    .id("errors-chip")
                    .tooltip(Self::tooltip_builder(tip_errors))
                    .tooltip_show_delay(Self::tooltip_delay())
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if errors_only { ACCENT } else { BORDER }))
                    .bg(rgb(if errors_only { 0x14301f } else { PANEL }))
                    .on_click({
                        let entity = entity.clone();
                        move |_, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.errors_only = !this.errors_only;
                                this.apply_filter();
                                cx.notify();
                            });
                        }
                    })
                    .child("errors only")
                    .tab_stop(true)
                    .focus(|style| style.border_color(rgb(ACCENT)))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.errors_only = !this.errors_only;
                            this.apply_filter();
                            cx.notify();
                        }
                    })),
            )
            .child(
                div()
                    .id("duration-chip")
                    .tooltip(Self::tooltip_builder(tip_duration))
                    .tooltip_show_delay(Self::tooltip_delay())
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if min_duration > 0 { ACCENT } else { BORDER }))
                    .bg(rgb(if min_duration > 0 { 0x14301f } else { PANEL }))
                    .on_click({
                        let entity = entity.clone();
                        move |_, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.min_duration_index =
                                    (this.min_duration_index + 1) % MIN_DURATIONS.len();
                                this.apply_filter();
                                cx.notify();
                            });
                        }
                    })
                    .child(if min_duration == 0 {
                        "any duration".to_owned()
                    } else {
                        format!(">= {}", Self::format_dur(Some(min_duration)))
                    })
                    .tab_stop(true)
                    .focus(|style| style.border_color(rgb(ACCENT)))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.min_duration_index =
                                (this.min_duration_index + 1) % MIN_DURATIONS.len();
                            this.apply_filter();
                            cx.notify();
                        }
                    })),
            )
            .children(has_filter.then(|| {
                div()
                    .id("save-filter")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(PANEL))
                    .hover(|style| style.bg(rgb(0x1b2430)))
                    .tooltip(Self::tooltip_builder(tip_save_filter))
                    .tooltip_show_delay(Self::tooltip_delay())
                    .on_click({
                        let entity = entity.clone();
                        move |_, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.save_current_filter(cx);
                            });
                        }
                    })
                    .child("+ save filter")
            }))
            .child(
                div()
                    .id("bookmark-chip")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if bookmarked_only { ACCENT } else { BORDER }))
                    .bg(rgb(if bookmarked_only { 0x14301f } else { PANEL }))
                    .tooltip(Self::tooltip_builder(tip_bookmarks))
                    .tooltip_show_delay(Self::tooltip_delay())
                    .on_click({
                        let entity = entity.clone();
                        move |_, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.bookmarked_only = !this.bookmarked_only;
                                this.apply_filter();
                                cx.notify();
                            });
                        }
                    })
                    .child(format!("bookmarks ({bookmark_count})"))
                    .tab_stop(true)
                    .focus(|style| style.border_color(rgb(ACCENT)))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.bookmarked_only = !this.bookmarked_only;
                            this.apply_filter();
                            cx.notify();
                        }
                    })),
            )
            .children(time_range.map(|(start, end)| {
                div()
                    .id("time-range-chip")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(ACCENT))
                    .bg(rgb(0x14301f))
                    .on_click({
                        let entity = entity.clone();
                        move |_, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.time_range = None;
                                this.apply_filter();
                                cx.notify();
                            });
                        }
                    })
                    .child(format!(
                        "{} - {}  x",
                        Self::format_time(start),
                        Self::format_time(end)
                    ))
            }))
            .child(
                div()
                    .id("notes-chip")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if notes_only { ACCENT } else { BORDER }))
                    .bg(rgb(if notes_only { 0x14301f } else { PANEL }))
                    .tooltip(Self::tooltip_builder(tip_notes))
                    .tooltip_show_delay(Self::tooltip_delay())
                    .on_click({
                        let entity = entity.clone();
                        move |_, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.notes_only = !this.notes_only;
                                this.apply_filter();
                                cx.notify();
                            });
                        }
                    })
                    .child(format!("notes ({note_count})"))
                    .tab_stop(true)
                    .focus(|style| style.border_color(rgb(ACCENT)))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.notes_only = !this.notes_only;
                            this.apply_filter();
                            cx.notify();
                        }
                    })),
            )
            .child(
                div()
                    .id("follow-chip")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if follow { ACCENT } else { BORDER }))
                    .bg(rgb(if follow { 0x14301f } else { PANEL }))
                    .tooltip(Self::tooltip_builder(tip_follow))
                    .tooltip_show_delay(Self::tooltip_delay())
                    .on_click({
                        let entity = entity.clone();
                        move |_, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.toggle_follow(cx);
                            });
                        }
                    })
                    .child(if follow { "following" } else { "follow" })
                    .tab_stop(true)
                    .focus(|style| style.border_color(rgb(ACCENT)))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.toggle_follow(cx);
                        }
                    })),
            )
            .child(
                div()
                    .id("export")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(PANEL))
                    .hover(|style| style.bg(rgb(0x1b2430)))
                    .tooltip(Self::tooltip_builder(tip_export))
                    .tooltip_show_delay(Self::tooltip_delay())
                    .on_click({
                        let entity = entity.clone();
                        move |_, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.export_visible(cx);
                            });
                        }
                    })
                    .child(export_label)
                    .tab_stop(true)
                    .focus(|style| style.border_color(rgb(ACCENT)))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.export_visible(cx);
                        }
                    })),
            )
            .child(
                div()
                    .text_color(rgb(MUTED))
                    .child(format!("{visible_count} / {} events", trace.events.len())),
            );

        let saved_row = (!saved_filters.is_empty()).then(|| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .border_b_1()
                .border_color(rgb(BORDER))
                .text_xs()
                .child(div().text_color(rgb(MUTED)).child("saved:"))
                .children(saved_filters.iter().enumerate().map(|(index, saved)| {
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(BORDER))
                        .bg(rgb(PANEL))
                        .child(
                            div()
                                .id(("saved-filter", index))
                                .px_1()
                                .rounded_sm()
                                .hover(|style| style.bg(rgb(0x1b2430)))
                                .tooltip(Self::tooltip_builder(tip_saved_filter.clone()))
                                .tooltip_show_delay(Self::tooltip_delay())
                                .on_click({
                                    let entity = entity.clone();
                                    move |_, _, cx| {
                                        entity.update(cx, |this, cx| {
                                            this.apply_saved_filter(index, cx);
                                        });
                                    }
                                })
                                .child(saved.label.clone()),
                        )
                        .child(
                            div()
                                .id(("delete-filter", index))
                                .px_1()
                                .rounded_sm()
                                .text_color(rgb(MUTED))
                                .hover(|style| style.bg(rgb(0x2a1518)).text_color(rgb(ERROR_TEXT)))
                                .tooltip(Self::tooltip_builder(tip_delete_filter.clone()))
                                .tooltip_show_delay(Self::tooltip_delay())
                                .on_click({
                                    let entity = entity.clone();
                                    move |_, _, cx| {
                                        entity.update(cx, |this, cx| {
                                            this.delete_saved_filter(index, cx);
                                        });
                                    }
                                })
                                .child("x"),
                        )
                }))
        });
        div()
            .flex()
            .flex_col()
            .child(filter_bar)
            .children(saved_row)
            .into_any_element()
    }
}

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
        ACCENT, BG, ERROR_TEXT, ExportFormat, MUTED, PANEL, QueryMatcher, SELECTED, SortColumn,
        SyslumenApp, TEXT, Tab, contains_ci, csv_escape, json_escape, markdown_escape,
        timeline_window, write_export,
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
        for (foreground, background) in [
            (TEXT, BG),
            (MUTED, BG),
            (MUTED, PANEL),
            (MUTED, SELECTED),
            (ERROR_TEXT, BG),
            (ACCENT, BG),
        ] {
            let ratio = ratio(foreground, background);
            assert!(
                ratio >= 4.5,
                "{foreground:06x} on {background:06x} is {ratio:.2}:1, below WCAG AA"
            );
        }
    }

    #[test]
    fn export_cells_escape_per_format() {
        assert_eq!(json_escape("a\"b\\c\nd"), "a\\\"b\\\\c\\nd");
        assert_eq!(markdown_escape("a|b\nc"), "a\\|b c");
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
    fn export_writes_every_format() {
        let trace = syslumen::model::parse(
            "1 10:00:00.000000 openat(AT_FDCWD, \"/a,b\", O_RDONLY) = 3 <0.000004>\n",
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
