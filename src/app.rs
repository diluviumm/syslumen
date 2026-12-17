use std::sync::Arc;

use gpui::{
    Context, FocusHandle, IntoElement, KeyDownEvent, Render, SharedString, Window, div,
    prelude::*, px, rgb, uniform_list,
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

pub struct SyslumenApp {
    trace: Arc<Trace>,
    label: SharedString,
    summary: Summary,
    selected: Option<usize>,
    query: String,
    errors_only: bool,
    min_duration_index: usize,
    visible: Arc<Vec<u32>>,
    focus: FocusHandle,
}

impl SyslumenApp {
    pub fn new(trace: Trace, label: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        let summary = trace.summary();
        let mut this = Self {
            trace: Arc::new(trace),
            label: label.into(),
            summary,
            selected: None,
            query: String::new(),
            errors_only: false,
            min_duration_index: 0,
            visible: Arc::new(Vec::new()),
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
        }
        self.visible = Arc::new(visible);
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
            .child(div().w(px(96.)).child("time"))
            .child(div().w(px(60.)).child("pid"))
            .child(div().w(px(150.)).child("syscall"))
            .child(div().flex_1().child("args"))
            .child(div().w(px(100.)).child("result"))
            .child(div().w(px(80.)).text_right().child("duration"));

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
                                    .w(px(96.))
                                    .flex_shrink_0()
                                    .child(Self::format_time(event.t_ns)),
                            )
                            .child(
                                div().w(px(60.)).flex_shrink_0().child(event.pid.to_string()),
                            )
                            .child(
                                div()
                                    .w(px(150.))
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
                                    .w(px(100.))
                                    .flex_shrink_0()
                                    .truncate()
                                    .child(Self::ret_text(event, text)),
                            )
                            .child(
                                div()
                                    .w(px(80.))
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
            .into_any_element()
        };

        let table = div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .child(column_header)
            .child(div().flex_1().overflow_hidden().child(rows));

        let detail_pane = div()
            .w(px(440.))
            .h_full()
            .flex_shrink_0()
            .border_l_1()
            .border_color(rgb(BORDER))
            .bg(rgb(PANEL))
            .overflow_hidden()
            .children(detail);

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_sm()
            .child(header)
            .child(filter_bar)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .overflow_hidden()
                    .child(table)
                    .child(detail_pane),
            )
    }
}

fn contains_ci(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    let needle = needle_lower.as_bytes();
    let hay = haystack.as_bytes();
    hay.windows(needle.len())
        .any(|window| window.iter().zip(needle).all(|(a, b)| a.eq_ignore_ascii_case(b)))
}

#[cfg(test)]
mod tests {
    use super::contains_ci;

    #[test]
    fn case_insensitive_contains() {
        assert!(contains_ci("openat", "pen"));
        assert!(contains_ci("OpenAt", "openat"));
        assert!(!contains_ci("read", "open"));
        assert!(contains_ci("anything", ""));
        assert!(!contains_ci("abc", "abcd"));
    }
}
