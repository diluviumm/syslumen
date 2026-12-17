mod app;

use std::io::Write;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_platform::application;
use syslumen::model::parse;

fn main() {
    let mut args = std::env::args().skip(1);
    let first = args.next();

    if first.as_deref() == Some("--summary") {
        let Some(path) = args.next() else {
            eprintln!("usage: syslumen --summary <trace-file>");
            std::process::exit(2);
        };
        let text = std::fs::read_to_string(&path).unwrap_or_else(|err| {
            eprintln!("failed to read {path}: {err}");
            std::process::exit(1);
        });
        match print_summary(&text) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::BrokenPipe => {}
            Err(err) => {
                eprintln!("error: {err}");
                std::process::exit(1);
            }
        }
        return;
    }

    let mut tab = app::Tab::Events;
    let path = if first.as_deref() == Some("--tab") {
        let Some(name) = args.next() else {
            eprintln!("usage: syslumen --tab <events|timeline|summary> <trace-file>");
            std::process::exit(2);
        };
        tab = app::Tab::from_name(&name).unwrap_or_else(|| {
            eprintln!("unknown tab: {name} (expected events, timeline or summary)");
            std::process::exit(2);
        });
        args.next()
    } else {
        first
    };

    let opened = path.map(|path| {
        let text = std::fs::read_to_string(&path).unwrap_or_else(|err| {
            eprintln!("failed to read {path}: {err}");
            std::process::exit(1);
        });
        let label = std::path::Path::new(&path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(path.as_str())
            .to_owned();
        (parse(&text), label)
    });
    let (trace, label) = match opened {
        Some((trace, label)) => (Some(trace), label),
        None => (None, "no trace open".to_owned()),
    };

    application().run(move |cx: &mut App| {
        cx.open_window(
            WindowOptions {
                focus: true,
                app_id: Some("syslumen".to_owned()),
                titlebar: Some(TitlebarOptions {
                    title: Some("Syslumen".into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1400.), px(900.)),
                    cx,
                ))),
                ..Default::default()
            },
            move |_, cx| cx.new(|cx| app::SyslumenApp::new(trace, label, tab, cx)),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

fn print_summary(text: &str) -> std::io::Result<()> {
    let trace = parse(text);
    let summary = trace.summary();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    writeln!(
        out,
        "lines={} parsed={} unparsed={} events={} syscalls={} errors={}",
        trace.stats.lines,
        trace.stats.parsed,
        trace.stats.unparsed,
        trace.events.len(),
        summary.syscalls,
        summary.errors
    )?;
    for agg in summary.by_name.iter().take(15) {
        writeln!(
            out,
            "{:>8}  {:>10.3} ms  {:>5} err  {}",
            agg.count,
            agg.total_ns as f64 / 1e6,
            agg.errors,
            agg.name
        )?;
    }
    Ok(())
}
