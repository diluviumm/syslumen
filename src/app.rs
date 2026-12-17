use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    AnyElement, Bounds, Context, Entity, FocusHandle, IntoElement, KeyDownEvent, Render,
    SharedString, Window, canvas, div, fill, point, prelude::*, px, rgb, size, uniform_list,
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
        trace: Trace,
        label: impl Into<SharedString>,
        tab: Tab,
        cx: &mut Context<Self>,
    ) -> Self {
        let summary = trace.summary();
        let t_min = trace.events.iter().map(|e| e.t_ns).min().unwrap_or(0);
        let t_max = trace.events.iter().map(|e| e.t_ns).max().unwrap_or(1);
        let mut this = Self {
            trace: Arc::new(trace),
            label: label.into(),
            summary,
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
                if let Some(text) = &keystroke.key_char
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

    fn render_detail(&self) -> Option<impl IntoElement> {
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

        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .child(div().text_base().child(name))
                .child(Self::kv("line", event.line_no.to_string()))
                .child(Self::kv("kind", kind.to_owned()))
                .child(Self::kv("pid", event.pid.to_string()))
                .child(Self::kv("time", Self::format_time(event.t_ns)))
                .child(Self::kv("duration", Self::format_dur(event.dur_ns)))
                .child(Self::kv("result", Self::ret_text(event, text)))
                .child(Self::kv("flags", flags.trim_end().to_owned()))
                .child(div().text_xs().text_color(rgb(MUTED)).child("args"))
                .child(div().text_xs().child(args))
                .child(div().text_xs().text_color(rgb(MUTED)).child("raw"))
                .child(div().text_xs().child(event.raw.as_str(text).to_owned())),
        )
    }

    fn tab_button(
        entity: Entity<Self>,
        id: &'static str,
        label: &'static str,
        tab: Tab,
        active: Tab,
    ) -> impl IntoElement {
        div()
            .id(id)
            .px_3()
            .py_1()
            .rounded_md()
            .bg(rgb(if tab == active { PANEL } else { BG }))
            .text_color(rgb(if tab == active { TEXT } else { MUTED }))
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
            .on_click(move |_, _, cx| {
                entity.update(cx, |this, cx| {
                    action(this);
                    cx.notify();
                });
            })
            .child(label)
    }

    fn render_events(
        &self,
        trace: Arc<Trace>,
        visible: Arc<Vec<u32>>,
        entity: Entity<Self>,
        selected: Option<usize>,
    ) -> AnyElement {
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
            .child(column_header)
            .child(div().flex_1().overflow_hidden().child(rows))
            .into_any_element()
    }

    fn render_timeline(&self, entity: Entity<Self>) -> AnyElement {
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
            ))
            .child(Self::control_button(
                entity.clone(),
                "zoom-in",
                "+",
                |this| {
                    this.zoom = (this.zoom * 2.0).min(512.0);
                },
            ))
            .child(Self::control_button(
                entity.clone(),
                "pan-left",
                "<",
                |this| {
                    this.pan = (this.pan - 0.25 / this.zoom).max(0.0);
                },
            ))
            .child(Self::control_button(
                entity.clone(),
                "pan-right",
                ">",
                |this| {
                    this.pan = (this.pan + 0.25 / this.zoom).min(1.0);
                },
            ))
            .child(Self::control_button(
                entity.clone(),
                "zoom-reset",
                "reset",
                |this| {
                    this.zoom = 1.0;
                    this.pan = 0.5;
                },
            ))
            .child(div().ml_2().text_xs().text_color(rgb(MUTED)).child(format!(
                "{} - {}  ({})  |  {} lanes",
                Self::format_time(start as u64),
                Self::format_time(end as u64),
                Self::format_dur(Some(window_span as u64)),
                lanes.len()
            )));

        let chart = div().flex_1().child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    window.paint_quad(fill(bounds, rgb(0x0b0f14)));
                    if bounds.size.height <= px(0.) || lanes.is_empty() {
                        return;
                    }
                    let lane_height = px(16.);
                    let max_lanes = ((bounds.size.height / lane_height) as f32).max(1.0) as usize;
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
                        let first = lane
                            .events
                            .partition_point(|&e| (trace.events[e as usize].t_ns as f64) < start);
                        let last = lane
                            .events
                            .partition_point(|&e| (trace.events[e as usize].t_ns as f64) <= end);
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
                            let rect =
                                Bounds::new(point(x, y + px(1.)), size(w, lane_height - px(2.)));
                            window.paint_quad(fill(
                                rect,
                                rgb(Self::category_color(event.name.as_str(trace.text.as_str()))),
                            ));
                        }
                    }
                },
            )
            .size_full(),
        );

        div()
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .child(controls)
            .child(chart)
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
                .gap_2()
                .text_xs()
                .text_color(rgb(MUTED))
                .pb_1()
                .child(div().w(px(140.)).child("syscall"))
                .child(div().w(px(180.)).child("count"))
                .child(div().w(px(60.)).text_right().child("calls"))
                .child(div().w(px(80.)).text_right().child("time"))
                .child(div().w(px(50.)).text_right().child("err")),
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
        let detail = self.render_detail();
        let query = self.query.clone();
        let errors_only = self.errors_only;
        let min_duration = MIN_DURATIONS[self.min_duration_index];
        let visible_count = visible.len();
        let focused = self.focus.is_focused(window);
        let focus = self.focus.clone();
        let active_tab = self.tab;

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
                    .child(div().text_color(rgb(MUTED)).child(label)),
            )
            .child(format!(
                "{} events  |  {} syscalls  |  {} errors  |  {} unparsed  |  {} paired",
                trace.events.len(),
                summary.syscalls,
                summary.errors,
                stats.unparsed,
                stats.paired
            ));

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
                            .text_color(rgb(if query.is_empty() { MUTED } else { TEXT }))
                            .child(if query.is_empty() {
                                "filter: syscall, path, pid...".to_owned()
                            } else {
                                format!("{query}|")
                            }),
                    ),
            )
            .child(
                div()
                    .id("errors-chip")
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
            ))
            .child(Self::tab_button(
                entity.clone(),
                "tab-timeline",
                "Timeline",
                Tab::Timeline,
                active_tab,
            ))
            .child(Self::tab_button(
                entity.clone(),
                "tab-summary",
                "Summary",
                Tab::Summary,
                active_tab,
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
            .child(guide("click", "select event"))
            .child(guide("type", "filter"))
            .child(guide("esc", "clear"))
            .child(guide("wheel", "scroll table"));

        let content: AnyElement = match active_tab {
            Tab::Events => {
                let table =
                    self.render_events(trace.clone(), visible.clone(), entity.clone(), selected);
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
            Tab::Timeline => self.render_timeline(entity.clone()),
            Tab::Summary => self.render_summary(),
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_sm()
            .child(header)
            .child(filter_bar)
            .child(tab_bar)
            .child(content)
            .child(footer)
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
