use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::settings::{Density, SavedFilter, Settings};
use accesskit::Role;
use ashpd::desktop::file_chooser::{FileFilter, SelectedFiles};
use gpui::{
    AnyElement, AnyView, App, Bounds, ClipboardItem, Context, Div, Entity, ExternalPaths,
    FocusHandle, Hsla, IntoElement, KeyDownEvent, Render, ScrollStrategy, SharedString,
    UniformListScrollHandle, Window, canvas, div, fill, point, prelude::*, px, rgb, rgba, size,
    uniform_list,
};
use syslumen::model::{Event, EventFlags, EventKind, Ret, Summary, Trace};

const BG: u32 = 0x0e1116;
const PANEL: u32 = 0x11161d;
const BORDER: u32 = 0x1f2731;
const MUTED: u32 = 0x8b98a9;
const TEXT: u32 = 0xd7dde6;
const ERROR_TEXT: u32 = 0xff9b9b;
const ROW_ALT: u32 = 0x10151b;
const SELECTED: u32 = 0x1b2a3a;
const ACCENT: u32 = 0x36c692;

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
    error: Option<SharedString>,
    show_help: bool,
    show_settings: bool,
    settings: Settings,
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
    bookmarks: Arc<HashSet<usize>>,
    bookmarked_only: bool,
    compare: Option<Arc<Trace>>,
    compare_label: Option<SharedString>,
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
        let trace = trace.unwrap_or(Trace {
            text: String::new(),
            events: Vec::new(),
            stats: Default::default(),
        });
        let summary = trace.summary();
        let t_min = trace.events.iter().map(|e| e.t_ns).min().unwrap_or(0);
        let t_max = trace.events.iter().map(|e| e.t_ns).max().unwrap_or(1);
        let mut this = Self {
            trace: Arc::new(trace),
            label: label.into(),
            summary,
            loaded,
            loading: false,
            error: None,
            show_help: false,
            show_settings: false,
            settings: Settings::load(),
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
            bookmarks: Arc::new(HashSet::new()),
            bookmarked_only: false,
            compare: None,
            compare_label: None,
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
            this.follow_generation += 1;
            this.last_len = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
            this.spawn_follow(path, cx);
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
        for path in paths {
            if let Ok(meta) = std::fs::metadata(path)
                && meta.len() > 512 * 1024 * 1024
            {
                self.error = Some(
                    format!(
                        "{} is {:.0} MB. Streaming huge files is not implemented yet; open a trace under 512 MB.",
                        path.display(),
                        meta.len() as f64 / 1e6
                    )
                    .into(),
                );
                cx.notify();
                return;
            }
        }

        let paths = paths.to_vec();
        self.loading = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let read_paths = paths.clone();
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    let mut texts = Vec::with_capacity(read_paths.len());
                    for path in &read_paths {
                        texts.push(std::fs::read_to_string(path)?);
                    }
                    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
                    Ok::<_, std::io::Error>(syslumen::model::parse_many(&refs))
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
                        this.load_trace(trace, label.into());
                        this.settings.last_file = Some(paths[0].display().to_string());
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
                        this.error =
                            Some(format!("Could not open {}: {err}", paths[0].display()).into());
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
                    this.error = Some(message.into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn export_visible(&mut self, cx: &mut Context<Self>) {
        let csv = self.visible_csv();
        cx.spawn(async move |this, cx| {
            let mut chosen = None;
            let mut error = None;
            match SelectedFiles::save_file()
                .title("Export visible events")
                .accept_label("Save")
                .current_name("syslumen-export.csv")
                .modal(true)
                .filter(FileFilter::new("CSV").glob("*.csv"))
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
            if let Some(path) = &chosen
                && let Err(err) = std::fs::write(path, csv.as_bytes())
            {
                error = Some(format!("Could not write {}: {err}", path.display()));
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(message) = error {
                    this.error = Some(message.into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn visible_csv(&self) -> String {
        let text = self.trace.text.as_str();
        let mut out = String::from("time,pid,syscall,args,result,duration_ns,raw\n");
        for &index in self.visible.iter() {
            let event = &self.trace.events[index as usize];
            out.push_str(&format!(
                "{},{},{},{},{},{},{}\n",
                Self::format_time(event.t_ns),
                event.pid,
                event.name.as_str(text),
                csv_escape(event.args.as_str(text)),
                csv_escape(&Self::ret_text(event, text)),
                event.dur_ns.unwrap_or(0),
                csv_escape(event.raw.as_str(text)),
            ));
        }
        out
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
        if self.bookmarked_only {
            self.apply_filter();
        }
        cx.notify();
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

    fn toggle_follow(&mut self, cx: &mut Context<Self>) {
        self.follow = !self.follow;
        self.follow_generation += 1;
        if self.follow {
            match self.follow_path.clone() {
                Some(path) => {
                    self.last_len = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
                    self.spawn_follow(path, cx);
                }
                None => {
                    self.follow = false;
                    self.error = Some("Open a trace file first to follow it.".into());
                }
            }
        }
        cx.notify();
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

                let read_path = path.clone();
                let parsed = cx
                    .background_executor()
                    .spawn(async move {
                        std::fs::read_to_string(&read_path)
                            .map(|text| syslumen::model::parse(&text))
                    })
                    .await;
                let Ok(trace) = parsed else {
                    continue;
                };

                let keep_going = this
                    .update(cx, |this, cx| {
                        if this.follow && this.follow_generation == generation {
                            this.last_len = len;
                            this.update_trace(trace);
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
        let bookmarks = self.bookmarks.clone();
        let text = self.trace.text.as_str();

        let mut visible = Vec::with_capacity(self.trace.events.len());
        let mut lanes: HashMap<u32, Vec<u32>> = HashMap::new();
        for (index, event) in self.trace.events.iter().enumerate() {
            if errors_only && !event.flags.contains(EventFlags::ERROR) {
                continue;
            }
            if bookmarked_only && !bookmarks.contains(&index) {
                continue;
            }
            if min_duration > 0 && event.dur_ns.unwrap_or(0) < min_duration {
                continue;
            }
            if !query.is_empty() {
                let name = event.name.as_str(text);
                let args = event.args.as_str(text);
                let pid_hit = query
                    .parse::<u32>()
                    .map(|pid| pid == event.pid)
                    .unwrap_or(false);
                if !contains_ci(name, &query) && !contains_ci(args, &query) && !pid_hit {
                    continue;
                }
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

    fn select_visible(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.visible.is_empty() {
            return;
        }
        let index = index.min(self.visible.len() - 1);
        self.selected = Some(self.visible[index] as usize);
        self.copied = false;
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
        if self.focus.is_focused(window) {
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
            self.apply_filter();
            cx.notify();
        }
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

    fn render_detail(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let copy_tip = self.tip("Copy this raw trace line to the clipboard.", cx);
        let bookmark_tip = self.tip("Bookmark this event, or press b while it is selected.", cx);
        let close_tip = self.tip("Close the detail panel.", cx);
        let index = self.selected?;
        let event = self.trace.events.get(index)?;
        let bookmarked = self.bookmarks.contains(&index);
        let text = self.trace.text.as_str();

        let name = event.name.as_str(text).to_owned();
        let mut args = event.args.as_str(text).to_owned();
        if let Some(tail) = event.args_tail {
            args.push_str(" ... ");
            args.push_str(tail.as_str(text));
        }
        let kind = match event.kind {
            EventKind::Syscall => "syscall",
            EventKind::Exit => "exit",
            EventKind::Signal => "signal",
        };
        let mut flags = String::new();
        if event.flags.contains(EventFlags::ERROR) {
            flags.push_str("ERROR ");
        }
        if event.flags.contains(EventFlags::UNFINISHED) {
            flags.push_str("UNFINISHED ");
        }
        if event.flags.contains(EventFlags::PAIRED) {
            flags.push_str("PAIRED ");
        }
        if event.flags.contains(EventFlags::RESUMED) {
            flags.push_str("RESUMED ");
        }

        let flags = if flags.trim_end().is_empty() {
            "none".to_owned()
        } else {
            flags.trim_end().to_owned()
        };

        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(div().text_base().child(name))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .id("bookmark")
                                        .px_2()
                                        .py_0p5()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(if bookmarked {
                                            0xffb454
                                        } else {
                                            BORDER
                                        }))
                                        .text_xs()
                                        .hover(|style| style.bg(rgb(0x1b2430)))
                                        .tooltip(Self::tooltip_builder(bookmark_tip))
                                        .tooltip_show_delay(Self::tooltip_delay())
                                        .on_click({
                                            let entity = entity.clone();
                                            move |_, _, cx| {
                                                entity.update(cx, |this, cx| {
                                                    this.toggle_bookmark(index, cx);
                                                });
                                            }
                                        })
                                        .child(if bookmarked { "starred" } else { "star" }),
                                )
                                .child(
                                    div()
                                        .id("copy-raw")
                                        .px_2()
                                        .py_0p5()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(BORDER))
                                        .text_xs()
                                        .hover(|style| style.bg(rgb(0x1b2430)))
                                        .tooltip(Self::tooltip_builder(copy_tip.clone()))
                                        .tooltip_show_delay(Self::tooltip_delay())
                                        .on_click({
                                            let raw = event.raw.as_str(text).to_owned();
                                            let entity = entity.clone();
                                            move |_, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    raw.clone(),
                                                ));
                                                entity.update(cx, |this, cx| {
                                                    this.copied = true;
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .child(if self.copied { "copied" } else { "copy" }),
                                )
                                .child(
                                    div()
                                        .id("close-detail")
                                        .px_2()
                                        .py_0p5()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(BORDER))
                                        .text_xs()
                                        .hover(|style| style.bg(rgb(0x1b2430)))
                                        .tooltip(Self::tooltip_builder(close_tip.clone()))
                                        .tooltip_show_delay(Self::tooltip_delay())
                                        .on_click({
                                            let entity = entity.clone();
                                            move |_, _, cx| {
                                                entity.update(cx, |this, cx| {
                                                    this.selected = None;
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .child("close"),
                                ),
                        ),
                )
                .child(Self::kv("Line", event.line_no.to_string()))
                .child(Self::kv("Type", kind.to_owned()))
                .child(Self::kv("Thread", event.pid.to_string()))
                .child(Self::kv("Time", Self::format_time(event.t_ns)))
                .child(Self::kv("Duration", Self::format_dur(event.dur_ns)))
                .child(Self::kv("Result", Self::ret_text(event, text)))
                .child(Self::kv("Flags", flags))
                .child(div().text_xs().text_color(rgb(MUTED)).child("Arguments"))
                .child(div().text_xs().child(args))
                .child(div().text_xs().text_color(rgb(MUTED)).child("Raw line"))
                .child(div().text_xs().child(event.raw.as_str(text).to_owned()))
                .into_any_element(),
        )
    }

    fn tab_button(
        entity: Entity<Self>,
        id: &'static str,
        label: &'static str,
        tab: Tab,
        active: Tab,
        tip: Entity<TooltipView>,
    ) -> impl IntoElement {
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
            .py_0p5()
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

    #[allow(clippy::too_many_arguments)]
    fn sort_header(
        entity: Entity<Self>,
        tip: Entity<TooltipView>,
        id: &'static str,
        label: &'static str,
        column: SortColumn,
        sort: Option<(SortColumn, bool)>,
        width: f32,
        right: bool,
    ) -> impl IntoElement {
        let marker = match sort {
            Some((active, ascending)) if active == column => {
                if ascending {
                    " ^"
                } else {
                    " v"
                }
            }
            _ => "",
        };
        let mut cell = div()
            .id(id)
            .w(px(width))
            .flex_shrink_0()
            .px_1()
            .rounded_sm()
            .hover(|style| style.bg(rgb(0x1a2430)))
            .tooltip(Self::tooltip_builder(tip))
            .tooltip_show_delay(Self::tooltip_delay())
            .on_click({
                let entity = entity.clone();
                move |_, _, cx| {
                    entity.update(cx, |this, cx| {
                        this.sort = match this.sort {
                            Some((active, ascending)) if active == column => {
                                if ascending {
                                    Some((column, false))
                                } else {
                                    None
                                }
                            }
                            _ => Some((column, true)),
                        };
                        this.apply_filter();
                        cx.notify();
                    });
                }
            });
        if right {
            cell = cell.text_right();
        }
        cell.child(format!("{label}{marker}"))
    }

    pub fn root_focus(&self) -> FocusHandle {
        self.root_focus.clone()
    }

    fn render_events(
        &mut self,
        trace: Arc<Trace>,
        visible: Arc<Vec<u32>>,
        entity: Entity<Self>,
        selected: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row_tip = self.tip("Click a row to inspect its arguments and raw line.", cx);
        let row_height = self.settings.density.row_height();
        let bookmarks = self.bookmarks.clone();
        let time_tip = self.tip("When the syscall started (strace -tt). Click to sort.", cx);
        let pid_tip = self.tip(
            "Thread id that made the call (strace -f prints it). Click to sort.",
            cx,
        );
        let syscall_tip = self.tip("Name of the system call. Click to sort.", cx);
        let args_tip = self.tip(
            "Arguments exactly as strace printed them: paths, flags, buffers.",
            cx,
        );
        let result_tip = self.tip(
            "What the kernel returned. -1 means it failed and the errno follows. Click to sort.",
            cx,
        );
        let duration_tip = self.tip("How long the call took (strace -T). Click to sort.", cx);
        let sort = self.sort;
        let column_header = div()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .text_xs()
            .text_color(rgb(MUTED))
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(Self::sort_header(
                entity.clone(),
                time_tip,
                "col-time",
                "time",
                SortColumn::Time,
                sort,
                88.0,
                false,
            ))
            .child(Self::sort_header(
                entity.clone(),
                pid_tip,
                "col-pid",
                "pid",
                SortColumn::Pid,
                sort,
                52.0,
                false,
            ))
            .child(Self::sort_header(
                entity.clone(),
                syscall_tip,
                "col-syscall",
                "syscall",
                SortColumn::Syscall,
                sort,
                120.0,
                false,
            ))
            .child(
                div()
                    .id("col-args")
                    .flex_1()
                    .px_1()
                    .tooltip(Self::tooltip_builder(args_tip))
                    .tooltip_show_delay(Self::tooltip_delay())
                    .child("args"),
            )
            .child(Self::sort_header(
                entity.clone(),
                result_tip,
                "col-result",
                "result",
                SortColumn::Result,
                sort,
                90.0,
                false,
            ))
            .child(Self::sort_header(
                entity.clone(),
                duration_tip,
                "col-duration",
                "duration",
                SortColumn::Duration,
                sort,
                72.0,
                true,
            ));

        let rows = if visible.is_empty() {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(MUTED))
                .child("no events match the current filter")
                .into_any_element()
        } else {
            let row_tip = row_tip.clone();
            uniform_list("events", visible.len(), move |range, _window, _cx| {
                range
                    .map(|i| {
                        let event_index = visible[i] as usize;
                        let event = &trace.events[event_index];
                        let text = trace.text.as_str();
                        let is_error = event.flags.contains(EventFlags::ERROR);
                        let is_bookmarked = bookmarks.contains(&event_index);
                        let is_selected = selected == Some(event_index);
                        let background = if is_selected {
                            SELECTED
                        } else if is_error {
                            0x2a1518
                        } else if event_index.is_multiple_of(2) {
                            BG
                        } else {
                            ROW_ALT
                        };

                        let mut row = div()
                            .h(px(row_height))
                            .px_2()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .border_b_1()
                            .border_color(rgb(0x151c24))
                            .bg(rgb(background))
                            .id(("row", event_index))
                            .hover(|style| style.bg(rgb(0x18222e)))
                            .tooltip(Self::tooltip_builder(row_tip.clone()))
                            .tooltip_show_delay(Self::tooltip_delay())
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.selected = Some(event_index);
                                        this.copied = false;
                                        cx.notify();
                                    });
                                }
                            })
                            .child(
                                div()
                                    .w(px(88.))
                                    .flex_shrink_0()
                                    .child(Self::format_time(event.t_ns)),
                            )
                            .child(
                                div()
                                    .w(px(52.))
                                    .flex_shrink_0()
                                    .child(event.pid.to_string()),
                            )
                            .child(div().w(px(120.)).flex_shrink_0().truncate().child(format!(
                                "{}{}",
                                if is_bookmarked { "★ " } else { "" },
                                event.name.as_str(text)
                            )))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(event.args.as_str(text).to_owned()),
                            )
                            .child(
                                div()
                                    .w(px(90.))
                                    .flex_shrink_0()
                                    .truncate()
                                    .child(Self::ret_text(event, text)),
                            )
                            .child(
                                div()
                                    .w(px(72.))
                                    .flex_shrink_0()
                                    .text_right()
                                    .child(Self::format_dur(event.dur_ns)),
                            );

                        if is_error {
                            row = row.text_color(rgb(ERROR_TEXT));
                        }
                        row = row
                            .role(Role::Row)
                            .aria_selected(selected == Some(event_index))
                            .aria_label(format!(
                                "{} {} {}",
                                Self::format_time(event.t_ns),
                                event.name.as_str(text),
                                Self::ret_text(event, text)
                            ));
                        row
                    })
                    .collect::<Vec<_>>()
            })
            .size_full()
            .track_scroll(&self.scroll_handle)
            .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .font_family("monospace")
            .child(column_header)
            .child(div().flex_1().overflow_hidden().child(rows))
            .into_any_element()
    }

    fn render_timeline(&mut self, entity: Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let zoom_out_tip = self.tip("Zoom out and show a wider time range.", cx);
        let zoom_in_tip = self.tip("Zoom in to inspect a narrow time range.", cx);
        let pan_left_tip = self.tip("Move the visible time range to the left.", cx);
        let pan_right_tip = self.tip("Move the visible time range to the right.", cx);
        let reset_tip = self.tip("Reset zoom and pan to the whole trace.", cx);
        let lanes = self.lanes.clone();
        let trace = self.trace.clone();
        let zoom = self.zoom;
        let pan = self.pan;
        let (start, end) = timeline_window(zoom, pan, self.t_min, self.t_max);
        let window_span = (end - start).max(1.0);
        let controls = div()
            .flex()
            .items_center()
            .gap_1()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(Self::control_button(
                entity.clone(),
                "zoom-out",
                "-",
                |this| {
                    this.zoom = (this.zoom / 2.0).max(1.0);
                },
                zoom_out_tip.clone(),
            ))
            .child(Self::control_button(
                entity.clone(),
                "zoom-in",
                "+",
                |this| {
                    this.zoom = (this.zoom * 2.0).min(512.0);
                },
                zoom_in_tip.clone(),
            ))
            .child(Self::control_button(
                entity.clone(),
                "pan-left",
                "<",
                |this| {
                    this.pan = (this.pan - 0.25 / this.zoom).max(0.0);
                },
                pan_left_tip.clone(),
            ))
            .child(Self::control_button(
                entity.clone(),
                "pan-right",
                ">",
                |this| {
                    this.pan = (this.pan + 0.25 / this.zoom).min(1.0);
                },
                pan_right_tip.clone(),
            ))
            .child(Self::control_button(
                entity.clone(),
                "zoom-reset",
                "reset",
                |this| {
                    this.zoom = 1.0;
                    this.pan = 0.5;
                },
                reset_tip.clone(),
            ))
            .child(div().ml_2().text_xs().text_color(rgb(MUTED)).child(format!(
                "{} - {}  ({})  |  {} lanes",
                Self::format_time(start as u64),
                Self::format_time(end as u64),
                Self::format_dur(Some(window_span as u64)),
                lanes.len()
            )));

        let labels = div()
            .w(px(64.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .children(lanes.iter().map(|lane| {
                div()
                    .h(px(16.))
                    .flex()
                    .items_center()
                    .px_1()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(lane.pid.to_string())
            }));

        let chart = div().flex().flex_1().overflow_hidden().child(labels).child(
            div().flex_1().child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        window.paint_quad(fill(bounds, rgb(0x0b0f14)));
                        if bounds.size.height <= px(0.) || lanes.is_empty() {
                            return;
                        }
                        let lane_height = px(16.);
                        let max_lanes =
                            ((bounds.size.height / lane_height) as f32).max(1.0) as usize;
                        let lane_count = lanes.len().min(max_lanes);

                        for step in 0..=8 {
                            let x = bounds.origin.x + bounds.size.width * (step as f32 / 8.0);
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(x, bounds.origin.y),
                                    size(px(1.), bounds.size.height),
                                ),
                                rgb(0x1e2733),
                            ));
                        }

                        for (lane_index, lane) in lanes.iter().take(lane_count).enumerate() {
                            let y = bounds.origin.y + lane_height * lane_index as f32;
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(bounds.origin.x, y),
                                    size(bounds.size.width, lane_height),
                                ),
                                rgb(if lane_index.is_multiple_of(2) {
                                    0x0f151b
                                } else {
                                    0x11181f
                                }),
                            ));
                            let first = lane.events.partition_point(|&e| {
                                (trace.events[e as usize].t_ns as f64) < start
                            });
                            let last = lane.events.partition_point(|&e| {
                                (trace.events[e as usize].t_ns as f64) <= end
                            });
                            let count = last.saturating_sub(first);
                            if count == 0 {
                                continue;
                            }
                            let columns = bounds.size.width.as_f32().max(1.0) as usize;
                            if count > columns * 2 {
                                // Too many calls to draw one by one: aggregate per
                                // pixel column so density stays visible at any zoom.
                                let mut buckets = vec![0u32; columns];
                                let mut colors = vec![0u32; columns];
                                for &event_index in &lane.events[first..last] {
                                    let event = &trace.events[event_index as usize];
                                    let left = ((event.t_ns as f64 - start) / window_span)
                                        .clamp(0.0, 0.999_999);
                                    let column = (left * columns as f64) as usize;
                                    buckets[column] += 1;
                                    colors[column] = Self::category_color(
                                        event.name.as_str(trace.text.as_str()),
                                    );
                                }
                                for (column, &hits) in buckets.iter().enumerate() {
                                    if hits == 0 {
                                        continue;
                                    }
                                    let mut color: Hsla = rgb(colors[column]).into();
                                    color.a = (0.35 + (hits as f32).ln_1p() * 0.2).min(1.0);
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(bounds.origin.x + px(column as f32), y + px(1.)),
                                            size(px(1.), lane_height - px(2.)),
                                        ),
                                        color,
                                    ));
                                }
                            } else {
                                let share = (MAX_DRAWN_BLOCKS / lane_count.max(1)).max(1);
                                let stride = (count / share).max(1);
                                for &event_index in lane.events[first..last].iter().step_by(stride)
                                {
                                    let event = &trace.events[event_index as usize];
                                    let left = ((event.t_ns as f64 - start) / window_span) as f32;
                                    let width =
                                        (event.dur_ns.unwrap_or(0) as f64 / window_span) as f32;
                                    let x = bounds.origin.x + bounds.size.width * left;
                                    let w = (bounds.size.width * width).max(px(3.));
                                    let rect = Bounds::new(
                                        point(x, y + px(1.)),
                                        size(w, lane_height - px(2.)),
                                    );
                                    window.paint_quad(fill(
                                        rect,
                                        rgb(Self::category_color(
                                            event.name.as_str(trace.text.as_str()),
                                        )),
                                    ));
                                }
                            }
                        }
                    },
                )
                .size_full(),
            ),
        );

        let axis = div()
            .flex()
            .px_3()
            .py_1()
            .text_xs()
            .text_color(rgb(MUTED))
            .child(div().w(px(64.)).flex_shrink_0())
            .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_between()
                    .child(Self::format_time(start as u64))
                    .child(Self::format_time(((start + end) / 2.0) as u64))
                    .child(Self::format_time(end as u64)),
            );

        let legend = div()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_1()
            .border_t_1()
            .border_color(rgb(BORDER))
            .text_xs()
            .text_color(rgb(MUTED))
            .child(Self::legend_item(0x36c692, "file"))
            .child(Self::legend_item(0x4aa8ff, "I/O"))
            .child(Self::legend_item(0xb18cff, "memory"))
            .child(Self::legend_item(0xffb454, "process"))
            .child(Self::legend_item(0xff7b72, "sync"))
            .child(Self::legend_item(0x5ad1d1, "network"))
            .child(Self::legend_item(0x6b7686, "other"));

        div()
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .child(controls)
            .child(chart)
            .child(axis)
            .child(legend)
            .into_any_element()
    }

    fn legend_item(color: u32, label: &'static str) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(div().size_2().rounded_sm().bg(rgb(color)))
            .child(label)
    }

    fn render_welcome(
        &self,
        entity: Entity<Self>,
        demo_tip: Entity<TooltipView>,
        open_tip: Entity<TooltipView>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .p_8()
            .child(div().text_3xl().child("Syslumen"))
            .child(
                div()
                    .text_color(rgb(MUTED))
                    .child("A native explorer for strace output"),
            )
            .child(
                div()
                    .mt_4()
                    .w(px(560.))
                    .p_6()
                    .rounded_lg()
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(0x33404f))
                    .bg(rgb(PANEL))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(div().text_lg().child("Drop a trace file here"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .text_center()
                            .child("Generate one with: strace -f -tt -T -y -o trace.log <program>"),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child("or run: syslumen trace.log"),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .mt_2()
                    .child(
                        div()
                            .id("open-file-welcome")
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(ACCENT))
                            .bg(rgb(0x14301f))
                            .hover(|style| style.bg(rgb(0x1a4029)))
                            .tooltip(Self::tooltip_builder(open_tip))
                            .tooltip_show_delay(Self::tooltip_delay())
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.pick_file(cx);
                                    });
                                }
                            })
                            .child("Open a file..."),
                    )
                    .child(
                        div()
                            .id("open-demo")
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(BORDER))
                            .bg(rgb(PANEL))
                            .hover(|style| style.bg(rgb(0x1b2430)))
                            .tooltip(Self::tooltip_builder(demo_tip))
                            .tooltip_show_delay(Self::tooltip_delay())
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.load_demo(cx);
                                    });
                                }
                            })
                            .child("Open the bundled demo trace"),
                    ),
            )
            .into_any_element()
    }

    fn load_demo(&mut self, cx: &mut Context<Self>) {
        let trace = syslumen::model::parse(include_str!("../samples/demo.log"));
        self.load_trace(trace, "demo.log".into());
        cx.notify();
    }

    fn render_help(&self, entity: Entity<Self>) -> AnyElement {
        let section = |title: &'static str, body: &'static str| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_sm().child(title))
                .child(div().text_xs().text_color(rgb(MUTED)).child(body))
        };

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(rgba(0x000000cc))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(680.))
                    .max_h(px(780.))
                    .overflow_hidden()
                    .rounded_lg()
                    .bg(rgb(0x11161d))
                    .border_1()
                    .border_color(rgb(0x2a3440))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_4()
                            .py_3()
                            .border_b_1()
                            .border_color(rgb(BORDER))
                            .child(div().text_base().child("Help"))
                            .child(
                                div()
                                    .id("close-help")
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(BORDER))
                                    .text_xs()
                                    .hover(|style| style.bg(rgb(0x1b2430)))
                                    .on_click({
                                        let entity = entity.clone();
                                        move |_, _, cx| {
                                            entity.update(cx, |this, cx| {
                                                this.show_help = false;
                                                cx.notify();
                                            });
                                        }
                                    })
                                    .child("close"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .p_4()
                            .overflow_hidden()
                            .child(section(
                                "What am I looking at?",
                                "strace records every system call a program makes. A system call is a request from the program to the kernel: open a file, read data, allocate memory, start a thread. Each row is one call with its arguments, result and duration.",
                            ))
                            .child(section(
                                "Open a trace",
                                "Drag a file anywhere into this window, or start Syslumen from a terminal with a path: syslumen trace.log. No file yet? Use the bundled demo trace on the welcome screen.",
                            ))
                            .child(section(
                                "The three tabs",
                                "Events is the full table. Timeline draws calls over time, one lane per thread: a wider block means a slower call. Summary ranks syscalls by how often they run and how much time they take.",
                            ))
                            .child(section(
                                "Filtering",
                                "The text box matches the syscall name, its arguments (including file paths) or the thread id. errors only keeps calls that returned -1. The duration chip hides calls faster than the chosen threshold.",
                            ))
                            .child(section(
                                "Reading a row",
                                "result is what the kernel returned: a positive number is often a file descriptor, -1 means it failed (the errno follows). duration is how long the call took. Click any row to see the full arguments and the raw trace line.",
                            ))
                            .child(section(
                                "Colors in the timeline",
                                "Green: file and filesystem. Blue: read and write. Purple: memory. Orange: process and thread. Red: locks and signals. Teal: network. Grey: everything else.",
                            ))
                            .child(section(
                                "Good first steps",
                                "Turn on errors only, click a red row and read the raw line. Then clear the filter and look at the slowest syscalls: futex, nanosleep and poll are usually waiting, while openat, stat and read are usually working.",
                            ))
                            .child(section(
                                "Coming from a terminal?",
                                "Generate a trace with: strace -f -tt -T -y -o trace.log your-command. The flags matter: -tt gives timestamps, -T gives durations, -y resolves file descriptors to paths.",
                            )),
                    ),
            )
            .into_any_element()
    }

    fn render_settings(&self, entity: Entity<Self>) -> AnyElement {
        let section = |title: &'static str, body: Div| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_sm().child(title))
                .child(body)
        };
        let chip = |id: &'static str,
                    label: &'static str,
                    active: bool,
                    entity: Entity<Self>,
                    apply: fn(&mut Self)| {
            div()
                .id(id)
                .px_3()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(rgb(if active { ACCENT } else { BORDER }))
                .bg(rgb(if active { 0x14301f } else { PANEL }))
                .text_color(rgb(if active { 0x8ff0c3 } else { TEXT }))
                .hover(|style| style.bg(rgb(0x1b2430)))
                .on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| {
                        apply(this);
                        this.settings.save();
                        cx.notify();
                    });
                })
                .child(label)
        };

        let density = self.settings.density;
        let delay = self.settings.tooltip_delay_ms;
        let restore = self.settings.restore_last;
        let path = Settings::path()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "~/.config/syslumen/config.json".to_owned());

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(rgba(0x000000cc))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(560.))
                    .rounded_lg()
                    .bg(rgb(0x11161d))
                    .border_1()
                    .border_color(rgb(0x2a3440))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_4()
                            .py_3()
                            .border_b_1()
                            .border_color(rgb(BORDER))
                            .child(div().text_base().child("Settings"))
                            .child(
                                div()
                                    .id("close-settings")
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(BORDER))
                                    .text_xs()
                                    .hover(|style| style.bg(rgb(0x1b2430)))
                                    .on_click({
                                        let entity = entity.clone();
                                        move |_, _, cx| {
                                            entity.update(cx, |this, cx| {
                                                this.show_settings = false;
                                                cx.notify();
                                            });
                                        }
                                    })
                                    .child("close"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .p_4()
                            .child(section(
                                "Row density",
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(chip(
                                        "density-compact",
                                        Density::Compact.label(),
                                        density == Density::Compact,
                                        entity.clone(),
                                        |this| this.settings.density = Density::Compact,
                                    ))
                                    .child(chip(
                                        "density-comfortable",
                                        Density::Comfortable.label(),
                                        density == Density::Comfortable,
                                        entity.clone(),
                                        |this| this.settings.density = Density::Comfortable,
                                    )),
                            ))
                            .child(section(
                                "Tooltip delay",
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(chip(
                                        "tip-instant",
                                        "Instant",
                                        delay == 0,
                                        entity.clone(),
                                        |this| {
                                            this.settings.tooltip_delay_ms = 0;
                                            TOOLTIP_DELAY_MS.store(0, Ordering::Relaxed);
                                        },
                                    ))
                                    .child(chip(
                                        "tip-normal",
                                        "Normal (600 ms)",
                                        delay == 600,
                                        entity.clone(),
                                        |this| {
                                            this.settings.tooltip_delay_ms = 600;
                                            TOOLTIP_DELAY_MS.store(600, Ordering::Relaxed);
                                        },
                                    ))
                                    .child(chip(
                                        "tip-slow",
                                        "Slow (1.2 s)",
                                        delay == 1200,
                                        entity.clone(),
                                        |this| {
                                            this.settings.tooltip_delay_ms = 1200;
                                            TOOLTIP_DELAY_MS.store(1200, Ordering::Relaxed);
                                        },
                                    )),
                            ))
                            .child(section(
                                "Restore the last trace on launch",
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(chip(
                                        "restore-on",
                                        "On",
                                        restore,
                                        entity.clone(),
                                        |this| this.settings.restore_last = true,
                                    ))
                                    .child(chip(
                                        "restore-off",
                                        "Off",
                                        !restore,
                                        entity.clone(),
                                        |this| this.settings.restore_last = false,
                                    )),
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child(format!("Saved to {path}")),
                            ),
                    ),
            )
            .into_any_element()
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
                        this.error = Some(message.into());
                        cx.notify();
                    });
                }
                return;
            };
            let read_path = path.clone();
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    std::fs::read_to_string(&read_path).map(|text| syslumen::model::parse(&text))
                })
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
                        this.error =
                            Some(format!("Could not open {}: {err}", path.display()).into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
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

    fn render_diff(&mut self, entity: Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let tip_compare = self.tip("Choose a second trace to compare against the open one.", cx);
        let compare_entity = entity.clone();
        let compare_button = move || {
            let entity = compare_entity.clone();
            div()
                .id("compare-button")
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(rgb(BORDER))
                .bg(rgb(PANEL))
                .text_xs()
                .hover(|style| style.bg(rgb(0x1b2430)))
                .tooltip(Self::tooltip_builder(tip_compare.clone()))
                .tooltip_show_delay(Self::tooltip_delay())
                .on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| {
                        this.pick_compare(cx);
                    });
                })
                .child("Compare with a trace...")
        };

        let Some(rows) = self.diff_rows() else {
            return div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .size_full()
                .text_color(rgb(MUTED))
                .child(
                    div()
                        .text_lg()
                        .text_color(rgb(TEXT))
                        .child("Compare two traces"),
                )
                .child(
                    div()
                        .text_xs()
                        .child("Open a second trace to see per-syscall differences."),
                )
                .child(compare_button())
                .into_any_element();
        };

        let label = self.compare_label.as_deref().unwrap_or("comparison");
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(div().text_sm().child(format!("Diff against {label}")))
            .child(compare_button())
            .child(
                div()
                    .id("clear-compare")
                    .px_2()
                    .py_0p5()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .text_xs()
                    .hover(|style| style.bg(rgb(0x1b2430)))
                    .on_click({
                        let entity = entity.clone();
                        move |_, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.compare = None;
                                this.compare_label = None;
                                this.tab = Tab::Events;
                                cx.notify();
                            });
                        }
                    })
                    .child("clear"),
            );

        let table_header = div()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_1()
            .text_xs()
            .text_color(rgb(MUTED))
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(div().w(px(180.)).child("syscall"))
            .child(div().w(px(72.)).text_right().child("this"))
            .child(div().w(px(72.)).text_right().child("other"))
            .child(div().w(px(72.)).text_right().child("delta"))
            .child(div().w(px(96.)).text_right().child("this time"))
            .child(div().w(px(96.)).text_right().child("other time"))
            .child(div().flex_1().text_right().child("errors"));

        let table = div()
            .id("diff-table")
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .children(rows.iter().map(|row| {
                let delta = row.base_calls as i64 - row.other_calls as i64;
                let error_delta = row.base_errors as i64 - row.other_errors as i64;
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_1()
                    .text_xs()
                    .border_b_1()
                    .border_color(rgb(0x1a222b))
                    .child(div().w(px(180.)).truncate().child(row.name.clone()))
                    .child(
                        div()
                            .w(px(72.))
                            .text_right()
                            .child(row.base_calls.to_string()),
                    )
                    .child(
                        div()
                            .w(px(72.))
                            .text_right()
                            .child(row.other_calls.to_string()),
                    )
                    .child(
                        div()
                            .w(px(72.))
                            .text_right()
                            .text_color(rgb(if delta > 0 {
                                ACCENT
                            } else if delta < 0 {
                                MUTED
                            } else {
                                TEXT
                            }))
                            .child(format!("{delta:+}")),
                    )
                    .child(
                        div()
                            .w(px(96.))
                            .text_right()
                            .child(Self::format_dur(Some(row.base_ns))),
                    )
                    .child(
                        div()
                            .w(px(96.))
                            .text_right()
                            .child(Self::format_dur(Some(row.other_ns))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_right()
                            .text_color(rgb(if error_delta > 0 { ERROR_TEXT } else { MUTED }))
                            .child(format!("{error_delta:+}")),
                    )
            }));

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(table_header)
            .child(table)
            .into_any_element()
    }

    fn render_summary(&self) -> AnyElement {
        let max_count = self
            .summary
            .by_name
            .iter()
            .map(|a| a.count)
            .max()
            .unwrap_or(1)
            .max(1) as f32;

        let mut rows = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .flex_1()
            .w_full()
            .overflow_hidden();
        rows = rows.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .pb_2()
                .child(div().text_sm().child("Syscalls ranked by number of calls"))
                .child(div().text_xs().text_color(rgb(MUTED)).child(
                    "Time is the sum of the syscall durations. Errors are calls that returned -1.",
                )),
        );
        rows = rows.child(
            div()
                .flex()
                .gap_2()
                .text_xs()
                .text_color(rgb(MUTED))
                .pb_1()
                .child(div().w(px(140.)).child("syscall"))
                .child(div().w(px(180.)).child("share"))
                .child(div().w(px(60.)).text_right().child("calls"))
                .child(div().w(px(80.)).text_right().child("total time"))
                .child(div().w(px(50.)).text_right().child("errors")),
        );
        for agg in self.summary.by_name.iter().take(40) {
            let frac = agg.count as f32 / max_count;
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .child(div().w(px(140.)).truncate().child(agg.name.clone()))
                    .child(
                        div()
                            .w(px(180.))
                            .h(px(8.))
                            .bg(rgb(0x1a2129))
                            .rounded_sm()
                            .child(
                                div()
                                    .h_full()
                                    .w(px(180. * frac))
                                    .bg(rgb(ACCENT))
                                    .rounded_sm(),
                            ),
                    )
                    .child(div().w(px(60.)).text_right().child(agg.count.to_string()))
                    .child(
                        div()
                            .w(px(80.))
                            .text_right()
                            .child(Self::format_dur(Some(agg.total_ns))),
                    )
                    .child(
                        div()
                            .w(px(50.))
                            .text_right()
                            .text_color(if agg.errors > 0 {
                                rgb(ERROR_TEXT)
                            } else {
                                rgb(MUTED)
                            })
                            .child(agg.errors.to_string()),
                    ),
            );
        }
        rows.into_any_element()
    }
}

impl Render for SyslumenApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let trace = self.trace.clone();
        let visible = self.visible.clone();
        let entity = cx.entity();
        let selected = self.selected;
        let label = self.label.clone();
        let summary = self.summary.clone();
        let stats = trace.stats;
        let query = self.query.clone();
        let errors_only = self.errors_only;
        let follow = self.follow;
        let bookmarked_only = self.bookmarked_only;
        let bookmark_count = self.bookmarks.len();
        let min_duration = MIN_DURATIONS[self.min_duration_index];
        let has_filter = !query.is_empty() || errors_only || min_duration > 0;
        let saved_filters = self.settings.saved_filters.clone();
        let visible_count = visible.len();
        let focused = self.focus.is_focused(window);
        let focus = self.focus.clone();
        let active_tab = self.tab;
        let tip_search = self.tip(
            "Filter events by syscall name, file path, or thread id. Type to narrow the table.",
            cx,
        );
        let tip_errors = self.tip("Show only syscalls that returned an error.", cx);
        let tip_duration = self.tip(
            "Hide fast syscalls. Click to cycle: any, 10 us, 100 us, 1 ms, 10 ms.",
            cx,
        );
        let tip_help = self.tip("Open help: concepts, colors, filters and shortcuts.", cx);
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
        let tip_demo = self.tip(
            "Open the bundled sample trace to explore Syslumen without a file.",
            cx,
        );
        let tip_clear = self.tip("Clear the filter text.", cx);
        let tip_open = self.tip("Open a trace file from disk.", cx);
        let tip_export = self.tip("Save the filtered events as a CSV file.", cx);
        let tip_save_filter = self.tip("Save the current filter so it can be reused.", cx);
        let tip_saved_filter = self.tip("Apply this saved filter.", cx);
        let tip_delete_filter = self.tip("Remove this saved filter.", cx);
        let tip_bookmarks = self.tip(
            "Show only bookmarked events. Press b or use the star button to bookmark one.",
            cx,
        );
        let tip_follow = self.tip(
            "Reload the trace automatically as the file grows (like tail -f).",
            cx,
        );
        let tip_settings = self.tip(
            "Settings: row density, tooltip delay and restoring the last trace.",
            cx,
        );
        let detail = self.render_detail(entity.clone(), cx);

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
                    .child(
                        div()
                            .id("open-file")
                            .px_2()
                            .py_0p5()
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
                    )
                    .child(
                        div()
                            .id("settings-button")
                            .px_2()
                            .py_0p5()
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
                    )
                    .child(
                        div()
                            .id("help-button")
                            .px_2()
                            .py_0p5()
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
                            .aria_label("Open help"),
                    ),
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
                    .child("errors only"),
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
                    }),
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
                    .child(format!("bookmarks ({bookmark_count})")),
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
                    .child(if follow { "following" } else { "follow" }),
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
                    .child("Export CSV"),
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
                        .py_0p5()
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
            Tab::Summary => self.render_summary(),
            Tab::Diff => self.render_diff(entity.clone(), cx),
        };

        let body: AnyElement = if self.loaded {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .overflow_hidden()
                .child(filter_bar)
                .children(saved_row)
                .child(tab_bar)
                .child(content)
                .into_any_element()
        } else {
            self.render_welcome(entity.clone(), tip_demo, tip_open)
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

        div()
            .id("root")
            .track_focus(&root_focus)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_sm()
            .child(header)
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

fn ret_key(ret: &Ret) -> (u8, i64) {
    match ret {
        Ret::Int(value) => (0, *value),
        Ret::Errno(_) => (1, 0),
        Ret::Unknown => (2, 0),
    }
}

fn csv_escape(value: &str) -> String {
    if value.contains([',', '"', '\n']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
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

#[cfg(test)]
mod tests {
    use super::{contains_ci, timeline_window};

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
