use std::sync::Arc;

use gpui::{
    Context, IntoElement, Render, SharedString, Window, div, prelude::*, px, rgb, uniform_list,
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

pub struct SyslumenApp {
    trace: Arc<Trace>,
    label: SharedString,
    summary: Summary,
    selected: Option<usize>,
}

impl SyslumenApp {
    pub fn new(trace: Trace, label: impl Into<SharedString>) -> Self {
        let summary = trace.summary();
        Self {
            trace: Arc::new(trace),
            label: label.into(),
            summary,
            selected: None,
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
                .child(Self::kv(
                    "result",
                    Self::ret_text(event, text),
                ))
                .child(Self::kv("flags", flags.trim_end().to_owned()))
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child("args"),
                )
                .child(div().text_xs().child(args))
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child("raw"),
                )
                .child(div().text_xs().child(event.raw.as_str(text).to_owned())),
        )
    }
}

impl Render for SyslumenApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let trace = self.trace.clone();
        let entity = cx.entity();
        let selected = self.selected;
        let label = self.label.clone();
        let summary = self.summary.clone();
        let stats = trace.stats;
        let detail = self.render_detail();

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

        let table = div().flex().flex_col().flex_1().h_full().overflow_hidden().child(column_header).child(
            div().flex_1().overflow_hidden().child(uniform_list(
                "events",
                trace.events.len(),
                move |range, _window, _cx| {
                    range
                        .map(|i| {
                            let event = &trace.events[i];
                            let text = trace.text.as_str();
                            let is_error = event.flags.contains(EventFlags::ERROR);
                            let is_selected = selected == Some(i);
                            let background = if is_selected {
                                SELECTED
                            } else if is_error {
                                0x2a1518
                            } else if i % 2 == 0 {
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
                                .id(("row", i))
                                .on_click({
                                    let entity = entity.clone();
                                    move |_, _, cx| {
                                        entity.update(cx, |this, cx| {
                                            this.selected = Some(i);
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
                                .child(div().w(px(60.)).flex_shrink_0().child(event.pid.to_string()))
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
                },
            )),
        );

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
            .child(div().flex().flex_1().overflow_hidden().child(table).child(detail_pane))
    }
}
