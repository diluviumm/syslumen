use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, AnyView, App, Bounds, ClipboardItem, Context, Entity, ExternalPaths, FocusHandle,
    IntoElement, KeyDownEvent, Render, SharedString, Window, canvas, div, fill, point, prelude::*,
    px, rgb, rgba, size, uniform_list,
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
const TOOLTIP_DELAY: Duration = Duration::from_millis(600);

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
}

impl Tab {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "events" => Some(Self::Events),
            "timeline" => Some(Self::Timeline),
            "summary" => Some(Self::Summary),
            _ => None,
        }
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
}

impl SyslumenApp {
    pub fn new(
        trace: Option<Trace>,
        label: impl Into<SharedString>,
        tab: Tab,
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
        };
        this.apply_filter();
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

    fn tooltip_builder(
        tip: Entity<TooltipView>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        move |_, _| tip.clone().into()
    }

    fn open_path(&mut self, path: &Path, cx: &mut Context<Self>) {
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
        let path = path.to_path_buf();
        self.loading = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let read_path = path.clone();
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    std::fs::read_to_string(&read_path).map(|text| syslumen::model::parse(&text))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                match loaded {
                    Ok(trace) => {
                        let label = path
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("trace")
                            .to_owned();
                        this.load_trace(trace, label.into());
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

    fn apply_filter(&mut self) {
        let query = self.query.to_ascii_lowercase();
        let min_duration = MIN_DURATIONS[self.min_duration_index];
        let errors_only = self.errors_only;
        let text = self.trace.text.as_str();

        let mut visible = Vec::with_capacity(self.trace.events.len());
        let mut lanes: HashMap<u32, Vec<u32>> = HashMap::new();
        for (index, event) in self.trace.events.iter().enumerate() {
            if errors_only && !event.flags.contains(EventFlags::ERROR) {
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

        self.visible = Arc::new(visible);
        self.lanes = Arc::new(lanes);
    }

    fn on_search_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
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
        let close_tip = self.tip("Close the detail panel.", cx);
        let index = self.selected?;
        let event = self.trace.events.get(index)?;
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
                                        .id("copy-raw")
                                        .px_2()
                                        .py_0p5()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(BORDER))
                                        .text_xs()
                                        .hover(|style| style.bg(rgb(0x1b2430)))
                                        .tooltip(Self::tooltip_builder(copy_tip.clone()))
                                        .tooltip_show_delay(TOOLTIP_DELAY)
                                        .on_click({
                                            let raw = event.raw.as_str(text).to_owned();
                                            move |_, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    raw.clone(),
                                                ));
                                            }
                                        })
                                        .child("copy"),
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
                                        .tooltip_show_delay(TOOLTIP_DELAY)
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
            .tooltip_show_delay(TOOLTIP_DELAY)
            .on_click(move |_, _, cx| {
                entity.update(cx, |this, cx| {
                    this.tab = tab;
                    cx.notify();
                });
            })
            .child(label)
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
            .tooltip_show_delay(TOOLTIP_DELAY)
            .on_click(move |_, _, cx| {
                entity.update(cx, |this, cx| {
                    action(this);
                    cx.notify();
                });
            })
            .child(label)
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
            .child(div().w(px(88.)).child("time"))
            .child(div().w(px(52.)).child("pid"))
            .child(div().w(px(120.)).child("syscall"))
            .child(div().flex_1().child("args"))
            .child(div().w(px(90.)).child("result"))
            .child(div().w(px(72.)).text_right().child("duration"));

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
                            .h(px(22.))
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
                            .tooltip_show_delay(TOOLTIP_DELAY)
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.selected = Some(event_index);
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
                            .child(
                                div()
                                    .w(px(120.))
                                    .flex_shrink_0()
                                    .truncate()
                                    .child(event.name.as_str(text).to_owned()),
                            )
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
                        row
                    })
                    .collect::<Vec<_>>()
            })
            .size_full()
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
                            let share = (MAX_DRAWN_BLOCKS / lane_count.max(1)).max(1);
                            let stride = (count / share).max(1);
                            for &event_index in lane.events[first..last].iter().step_by(stride) {
                                let event = &trace.events[event_index as usize];
                                let left = ((event.t_ns as f64 - start) / window_span) as f32;
                                let width = (event.dur_ns.unwrap_or(0) as f64 / window_span) as f32;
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

    fn render_welcome(&self, entity: Entity<Self>, demo_tip: Entity<TooltipView>) -> AnyElement {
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
                    .id("open-demo")
                    .mt_2()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(PANEL))
                    .hover(|style| style.bg(rgb(0x1b2430)))
                    .tooltip(Self::tooltip_builder(demo_tip))
                    .tooltip_show_delay(TOOLTIP_DELAY)
                    .on_click({
                        let entity = entity.clone();
                        move |_, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.load_demo(cx);
                            });
                        }
                    })
                    .child("Open the bundled demo trace"),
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
        let min_duration = MIN_DURATIONS[self.min_duration_index];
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
        let tip_demo = self.tip(
            "Open the bundled sample trace to explore Syslumen without a file.",
            cx,
        );
        let tip_clear = self.tip("Clear the filter text.", cx);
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
                            .id("help-button")
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(BORDER))
                            .text_xs()
                            .hover(|style| style.bg(rgb(0x1b2430)))
                            .tooltip(Self::tooltip_builder(tip_help))
                            .tooltip_show_delay(TOOLTIP_DELAY)
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.show_help = !this.show_help;
                                        cx.notify();
                                    });
                                }
                            })
                            .child("? help"),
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
                    .tooltip_show_delay(TOOLTIP_DELAY)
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
                            .tooltip_show_delay(TOOLTIP_DELAY)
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
                    .tooltip_show_delay(TOOLTIP_DELAY)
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
                    .tooltip_show_delay(TOOLTIP_DELAY)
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
            .child(
                div()
                    .text_color(rgb(MUTED))
                    .child(format!("{visible_count} / {} events", trace.events.len())),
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
                            .bg(rgb(PANEL))
                            .overflow_hidden()
                            .child(detail),
                    );
                }
                panes.into_any_element()
            }
            Tab::Timeline => self.render_timeline(entity.clone(), cx),
            Tab::Summary => self.render_summary(),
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
            self.render_welcome(entity.clone(), tip_demo)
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

        div()
            .id("root")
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
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                if let Some(path) = paths.paths().first() {
                    this.open_path(path, cx);
                }
            }))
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
