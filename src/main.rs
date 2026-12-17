use std::ops::Range;

use gpui::{
    App, Bounds, Context, Render, Window, WindowBounds, WindowOptions, canvas, div, fill, point,
    prelude::*, px, rgb, size, uniform_list,
};
use gpui_platform::application;

const ROWS: usize = 100_000;

struct Spike {
    rows: usize,
}

impl Spike {
    fn new() -> Self {
        Self { rows: ROWS }
    }
}

impl Render for Spike {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows;
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x0e1116))
            .text_color(rgb(0xd7dde6))
            .text_sm()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(rgb(0x1f2731))
                    .child("Syscillator - GPUI spike")
                    .child(format!("{rows} events")),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .overflow_hidden()
                    .child(
                        div()
                            .w(px(320.))
                            .h_full()
                            .border_r_1()
                            .border_color(rgb(0x1f2731))
                            .child(canvas(
                                |_, _, _| (),
                                |bounds, _, window, _| {
                                    window.paint_quad(fill(bounds, rgb(0x11161d)));
                                    let n = 48u32;
                                    let gap = px(2.);
                                    let w = (bounds.size.width - gap * (n as f32 + 1.0)) / n as f32;
                                    for i in 0..n {
                                        let ratio = ((i * 37) % 97) as f32 / 97.0;
                                        let h = px(ratio * bounds.size.height.as_f32() * 0.8 + 8.0);
                                        let x = bounds.origin.x + gap + (w + gap) * i as f32;
                                        let y = bounds.origin.y + bounds.size.height - h;
                                        window.paint_quad(fill(
                                            Bounds::new(point(x, y), size(w, h)),
                                            rgb(0x36c692),
                                        ));
                                    }
                                },
                            )),
                    )
                    .child(div().flex_1().h_full().child(uniform_list(
                        "events",
                        rows,
                        move |range: Range<usize>, _window, _cx| {
                            range
                                .map(|i| {
                                    div()
                                        .h(px(22.))
                                        .px_2()
                                        .flex()
                                        .items_center()
                                        .border_b_1()
                                        .border_color(rgb(0x151c24))
                                        .child(format!(
                                            "{i:>7}  16:50:27.{:06}  openat(AT_FDCWD, \"/etc/ld.so.cache\", O_RDONLY) = 3",
                                            i % 1_000_000
                                        ))
                                })
                                .collect::<Vec<_>>()
                        },
                    ))),
            )
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let first = args.next();
    if first.as_deref() == Some("--summary") {
        let Some(path) = args.next() else {
            eprintln!("usage: syscillator --summary <trace-file>");
            std::process::exit(2);
        };
        let text = std::fs::read_to_string(&path).unwrap_or_else(|err| {
            eprintln!("failed to read {path}: {err}");
            std::process::exit(1);
        });
        let trace = syscillator::model::parse(&text);
        let summary = trace.summary();
        println!(
            "lines={} parsed={} unparsed={} events={} syscalls={} errors={}",
            trace.stats.lines,
            trace.stats.parsed,
            trace.stats.unparsed,
            trace.events.len(),
            summary.syscalls,
            summary.errors
        );
        for agg in summary.by_name.iter().take(15) {
            println!(
                "{:>8}  {:>10.3} ms  {:>5} err  {}",
                agg.count,
                agg.total_ns as f64 / 1e6,
                agg.errors,
                agg.name
            );
        }
        return;
    }

    application().run(|cx: &mut App| {
        cx.open_window(
            WindowOptions {
                focus: true,
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1200.), px(800.)),
                    cx,
                ))),
                ..Default::default()
            },
            |_, cx| cx.new(|_| Spike::new()),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
