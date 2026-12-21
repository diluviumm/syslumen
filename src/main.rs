mod app;
mod log;
mod settings;

use std::io::Write;

use gpui::{
    App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, point, prelude::*, px, size,
};
use gpui_platform::application;
use syslumen::model::{parse, parse_many};

fn main() {
    log::init_from_env();
    install_panic_hook();
    let mut args = std::env::args().skip(1);
    let first = args.next();

    if first.as_deref() == Some("--summary") {
        let mut path: Option<String> = None;
        let mut json = false;
        for arg in args {
            match arg.as_str() {
                "--json" => json = true,
                _ if path.is_none() => path = Some(arg),
                other => {
                    eprintln!("unexpected argument: {other}");
                    std::process::exit(2);
                }
            }
        }
        let path = match path {
            Some(path) => path,
            None if !std::io::IsTerminal::is_terminal(&std::io::stdin()) => "-".to_owned(),
            None => {
                eprintln!("usage: syslumen --summary <trace-file> [--json]");
                std::process::exit(2);
            }
        };
        let text = if path == "-" {
            read_stdin()
        } else {
            read_text(&path).unwrap_or_else(|err| {
                eprintln!("failed to read {path}: {err}");
                std::process::exit(1);
            })
        };
        let result = if json {
            print_summary_json(&text)
        } else {
            print_summary(&text)
        };
        match result {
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
    let mut sort = None;
    let mut follow = false;
    let mut paths: Vec<String> = Vec::new();
    let mut run: Option<String> = None;
    let mut compare: Vec<String> = Vec::new();
    let mut filter = String::new();
    let mut errors_only = false;
    let mut min_duration: Option<u64> = None;
    let mut export: Option<(settings::ExportFormat, String)> = None;
    let mut tab_given = false;
    let mut rest = first.into_iter().chain(args);
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--tab" => {
                tab_given = true;
                let Some(name) = rest.next() else {
                    eprintln!(
                        "usage: syslumen --tab <events|timeline|summary|diff|flame> <trace-file>"
                    );
                    std::process::exit(2);
                };
                tab = app::Tab::from_name(&name).unwrap_or_else(|| {
                    eprintln!(
                        "unknown tab: {name} (expected events, timeline, summary, diff or flame)"
                    );
                    std::process::exit(2);
                });
            }
            "--follow" => follow = true,
            "--filter" => {
                let Some(query) = rest.next() else {
                    eprintln!("usage: syslumen --filter <QUERY>");
                    std::process::exit(2);
                };
                filter = query;
            }
            "--errors" => errors_only = true,
            "--min-duration" => {
                let Some(value) = rest.next() else {
                    eprintln!("usage: syslumen --min-duration <MICROSECONDS>");
                    std::process::exit(2);
                };
                match value.parse::<u64>() {
                    Ok(us) => min_duration = Some(us),
                    Err(_) => {
                        eprintln!("invalid duration: {value} (expected microseconds)");
                        std::process::exit(2);
                    }
                }
            }
            "--export" => {
                let (Some(name), Some(path)) = (rest.next(), rest.next()) else {
                    eprintln!(
                        "usage: syslumen --export <csv|json|markdown|html|chrome> <FILE> <trace-file>"
                    );
                    std::process::exit(2);
                };
                let Some(format) = settings::ExportFormat::from_name(&name) else {
                    eprintln!(
                        "unknown export format: {name} (expected csv, json, markdown, html or chrome)"
                    );
                    std::process::exit(2);
                };
                export = Some((format, path));
            }
            "--compare" => {
                let Some(path) = rest.next() else {
                    eprintln!("usage: syslumen --compare <trace-file>");
                    std::process::exit(2);
                };
                compare.push(path);
            }
            "--run" => {
                let Some(command) = rest.next() else {
                    eprintln!("usage: syslumen --run <command>");
                    std::process::exit(2);
                };
                run = Some(command);
            }
            "--sort" => {
                let Some(value) = rest.next() else {
                    eprintln!(
                        "usage: syslumen --sort <time|pid|syscall|result|duration>[:asc|desc]"
                    );
                    std::process::exit(2);
                };
                let (name, direction) = value.split_once(':').unwrap_or((value.as_str(), ""));
                let Some(column) = app::SortColumn::from_name(name) else {
                    eprintln!("unknown sort column: {name}");
                    std::process::exit(2);
                };
                let ascending = match direction {
                    "asc" => true,
                    "desc" => false,
                    "" => column.default_ascending(),
                    _ => {
                        eprintln!("unknown sort direction: {direction} (expected asc or desc)");
                        std::process::exit(2);
                    }
                };
                sort = Some((column, ascending));
            }
            "--help" | "-h" => {
                print_help();
                return;
            }
            "--version" | "-V" => {
                println!("syslumen {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            _ => {
                if arg.starts_with('-') && arg != "-" {
                    eprintln!("unknown option: {arg}");
                    eprintln!("try: syslumen --help");
                    std::process::exit(2);
                }
                paths.push(arg);
            }
        }
    }

    if let Some((format, path)) = export {
        if paths.is_empty() && !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
            paths.push("-".to_owned());
        }
        if paths.is_empty() {
            eprintln!(
                "usage: syslumen --export <csv|json|markdown|html|chrome> <FILE> <trace-file>"
            );
            std::process::exit(2);
        }
        let (trace, label) = load_trace(&paths);
        let indices: Vec<u32> = (0..trace.events.len() as u32).collect();
        let result = (|| -> std::io::Result<()> {
            if path == "-" {
                let stdout = std::io::stdout();
                let mut out = std::io::BufWriter::new(stdout.lock());
                app::export_trace(&mut out, format, &label, &trace, &indices)
            } else {
                let file = std::fs::File::create(&path)?;
                let mut out = std::io::BufWriter::new(file);
                app::export_trace(&mut out, format, &label, &trace, &indices)
            }
        })();
        match result {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::BrokenPipe => {}
            Err(err) => {
                eprintln!("export to {path} failed: {err}");
                std::process::exit(1);
            }
        }
        return;
    }

    let stdin_source = paths.len() == 1 && paths[0] == "-";
    let single = paths.len() == 1 && !stdin_source;
    let has_run = run.is_some();
    let follow = follow && single && !has_run;
    let source_path = if single && !has_run {
        Some(std::path::PathBuf::from(&paths[0]))
    } else {
        None
    };
    let mut stdin_rx: Option<std::sync::mpsc::Receiver<String>> = None;
    let opened = if let Some(command) = run {
        match syslumen::run::trace_command(&command) {
            Ok((trace, status)) => {
                if !status.success() {
                    eprintln!("command exited with {status}");
                }
                Some((trace, format!("run: {command}")))
            }
            Err(err) => {
                eprintln!("could not run strace: {err}");
                std::process::exit(1);
            }
        }
    } else if paths.is_empty() {
        None
    } else if stdin_source {
        // Keep reading the pipe after the window opens: a producer that is
        // still writing keeps feeding the trace.
        let (initial, rx) = read_stdin_streaming();
        stdin_rx = Some(rx);
        Some((syslumen::model::parse(&initial), "stdin".to_owned()))
    } else {
        let (trace, label) = load_trace(&paths);
        Some((trace, label))
    };
    let (trace, label) = match opened {
        Some((trace, label)) => (Some(trace), label),
        None => (None, "no trace open".to_owned()),
    };
    let compare: Vec<(syslumen::model::Trace, String)> = compare
        .into_iter()
        .map(|path| {
            let trace =
                syslumen::model::parse_file(std::path::Path::new(&path)).unwrap_or_else(|err| {
                    eprintln!("failed to read {path}: {err}");
                    std::process::exit(1);
                });
            let label = std::path::Path::new(&path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(&path)
                .to_owned();
            (trace, label)
        })
        .collect();

    let startup = settings::Settings::load();
    application().run(move |cx: &mut App| {
        // Restore the last window position too, when one was recorded.
        let window_size = size(px(startup.window.width), px(startup.window.height));
        let window_bounds = match (startup.window.x, startup.window.y) {
            (Some(x), Some(y)) if x.is_finite() && y.is_finite() => {
                WindowBounds::Windowed(Bounds {
                    origin: point(px(x), px(y)),
                    size: window_size,
                })
            }
            _ => WindowBounds::Windowed(Bounds::centered(None, window_size, cx)),
        };
        cx.open_window(
            WindowOptions {
                focus: true,
                app_id: Some("syslumen".to_owned()),
                titlebar: Some(TitlebarOptions {
                    title: Some("Syslumen".into()),
                    ..Default::default()
                }),
                window_bounds: Some(window_bounds),
                ..Default::default()
            },
            move |window, cx| {
                let view = cx.new(|cx| {
                    app::SyslumenApp::new(trace, label, tab, sort, follow, source_path, cx)
                });
                if let Some(rx) = stdin_rx {
                    view.update(cx, |app, cx| app.follow_stdin(rx, cx));
                }
                if !filter.is_empty() || errors_only || min_duration.is_some() {
                    let filter = filter.clone();
                    view.update(cx, |app, cx| {
                        app.set_filter(&filter, errors_only, min_duration);
                        cx.notify();
                    });
                }
                if !compare.is_empty() {
                    view.update(cx, |app, cx| {
                        for (compare_trace, compare_label) in compare {
                            app.set_compare(compare_trace, compare_label);
                        }
                        // An explicit --tab wins over the Diff switch.
                        if tab_given {
                            app.select_tab(tab);
                        }
                        cx.notify();
                    });
                }
                window.focus(&view.read(cx).root_focus(), cx);
                view
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

fn print_help() {
    println!(
        "Syslumen - native syscall trace explorer

Usage:
  syslumen [OPTIONS] [FILE...]
  syslumen --summary <FILE>
  command | syslumen -

Arguments:
  FILE                  trace to open; \"-\" reads stdin; several files are
                        merged in time order

Options:
  --tab <NAME>          events | timeline | summary | diff | flame
  --sort <COLUMN>       time | pid | syscall | result | duration
                        add :asc or :desc to pick the direction
  --follow              reload the trace when the file grows
  --filter <QUERY>      start with a filter (same syntax as the search box)
  --errors              start with errors only
  --min-duration <US>   hide syscalls faster than US microseconds
  --compare <FILE>      open FILE as a comparison (repeatable); the Diff tab
                        switches between them
  --export <FORMAT> <FILE>
                        write the trace as csv | json | markdown | html |
                        chrome and exit; FILE \"-\" prints to stdout
  --run <COMMAND>       run a command under strace and open its trace
  --summary <FILE>      print a terminal summary and exit
                        add --json for machine-readable output
  -h, --help            show this help
  -V, --version         show the version

Examples:
  syslumen trace.log
  syslumen --tab timeline --sort duration:desc trace.log
  ssh host cat /var/log/app.log | syslumen -
  syslumen a.log b.log"
    );
}

fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = format!("Syslumen crashed: {info}");
        log::error(&message);
        if let Some(path) = crash_log_path() {
            write_crash_log(&path, &message);
        }
        default_hook(info);
    }));
}

fn crash_log_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".local/state"))
        })?;
    Some(base.join("syslumen").join("crash.log"))
}

fn write_crash_log(path: &std::path::Path, message: &str) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    else {
        return;
    };
    use std::io::Write;
    let _ = writeln!(file, "{message}");
}

fn read_text(path: &str) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Loads one trace from files (merged) or stdin, with its display label.
fn load_trace(paths: &[String]) -> (syslumen::model::Trace, String) {
    if paths.len() == 1 && paths[0] == "-" {
        return (syslumen::model::parse(&read_stdin()), "stdin".to_owned());
    }
    if paths.len() == 1 {
        let trace =
            syslumen::model::parse_file(std::path::Path::new(&paths[0])).unwrap_or_else(|err| {
                eprintln!("failed to read {}: {err}", paths[0]);
                std::process::exit(1);
            });
        let label = std::path::Path::new(&paths[0])
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&paths[0])
            .to_owned();
        return (trace, label);
    }
    // Spans are 32-bit, so the merged text must stay under 4 GB.
    let total_bytes: u64 = paths
        .iter()
        .filter_map(|path| std::fs::metadata(path).ok())
        .map(|meta| meta.len())
        .sum();
    if total_bytes > u32::MAX as u64 {
        eprintln!(
            "cannot merge {} files: {:.1} GB is more than the 4 GB span limit",
            paths.len(),
            total_bytes as f64 / 1e9
        );
        std::process::exit(1);
    }
    let mut texts = Vec::new();
    for path in paths {
        texts.push(read_text(path).unwrap_or_else(|err| {
            eprintln!("failed to read {path}: {err}");
            std::process::exit(1);
        }));
    }
    let label = paths
        .iter()
        .filter_map(|path| {
            std::path::Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
        })
        .collect::<Vec<_>>()
        .join(" + ");
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    (parse_many(&refs), label)
}

fn read_stdin() -> String {
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::stdin(), &mut bytes).unwrap_or_else(|err| {
        eprintln!("failed to read stdin: {err}");
        std::process::exit(1);
    });
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Reads stdin in a background thread and returns the first chunk plus a
/// receiver for the rest, so the GUI can follow a pipe that is still being
/// written. Chunks are complete UTF-8: an incomplete tail waits for the next
/// read.
fn read_stdin_streaming() -> (String, std::sync::mpsc::Receiver<String>) {
    use std::io::Read as _;

    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut buffer = [0u8; 8192];
        let mut carry: Vec<u8> = Vec::new();
        loop {
            match stdin.read(&mut buffer) {
                Ok(0) | Err(_) => {
                    if !carry.is_empty() {
                        let _ = tx.send(String::from_utf8_lossy(&carry).into_owned());
                    }
                    break;
                }
                Ok(n) => {
                    carry.extend_from_slice(&buffer[..n]);
                    let valid = match std::str::from_utf8(&carry) {
                        Ok(_) => carry.len(),
                        Err(err) => err.valid_up_to(),
                    };
                    if valid > 0 {
                        let chunk = String::from_utf8_lossy(&carry[..valid]).into_owned();
                        carry.drain(..valid);
                        if tx.send(chunk).is_err() {
                            break;
                        }
                    }
                }
            }
        }
    });
    // Block for the first chunk so the window opens with something to show.
    let first = rx.recv().unwrap_or_default();
    (first, rx)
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
    // The plain-word findings, so a headless run says the same things the
    // Summary tab does.
    for insight in syslumen::model::insights::build(&trace) {
        writeln!(out, "- {}", insight.text)?;
    }
    Ok(())
}

fn print_summary_json(text: &str) -> std::io::Result<()> {
    let trace = parse(text);
    let summary = trace.summary();
    let by_name: Vec<serde_json::Value> = summary
        .by_name
        .iter()
        .map(|agg| {
            serde_json::json!({
                "name": agg.name.as_str(),
                "count": agg.count,
                "total_ns": agg.total_ns,
                "errors": agg.errors,
            })
        })
        .collect();
    let findings: Vec<serde_json::Value> = syslumen::model::insights::build(&trace)
        .iter()
        .map(|insight| serde_json::json!({ "kind": insight.kind, "text": insight.text }))
        .collect();
    let value = serde_json::json!({
        "lines": trace.stats.lines,
        "parsed": trace.stats.parsed,
        "unparsed": trace.stats.unparsed,
        "events": trace.events.len(),
        "syscalls": summary.syscalls,
        "errors": summary.errors,
        "by_name": by_name,
        "findings": findings,
    });
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    serde_json::to_writer_pretty(&mut out, &value)?;
    writeln!(out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn crash_log_appends_messages() {
        let path = std::env::temp_dir().join(format!(
            "syslumen-crash-{}-{}.log",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        super::write_crash_log(&path, "first failure");
        super::write_crash_log(&path, "second failure");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("first failure"));
        assert!(text.contains("second failure"));
        std::fs::remove_file(&path).unwrap();
    }
}
