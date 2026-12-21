//! Headless exporters: render a slice of events as CSV, JSON, Markdown, HTML
//! or Chrome Trace format.
//!
//! Everything here works on a [`Trace`] and a list of visible event indices,
//! so the GUI, the CLI and the fuzz target all share one implementation.

use std::io::Write;

use super::{Event, EventFlags, Ret, Trace};

/// The output format of an export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    /// Comma-separated values, one row per event.
    Csv,
    /// A JSON array of event objects.
    Json,
    /// A Markdown table with a header.
    Markdown,
    /// A self-contained HTML page with a client-side filter box.
    Html,
    /// Chrome Trace Event Format (chrome://tracing, Perfetto).
    ChromeTrace,
}

/// Every format, for tests and the fuzz target.
pub const ALL_FORMATS: [ExportFormat; 5] = [
    ExportFormat::Csv,
    ExportFormat::Json,
    ExportFormat::Markdown,
    ExportFormat::Html,
    ExportFormat::ChromeTrace,
];

/// Escapes one CSV cell and neutralizes spreadsheet formulas.
///
/// A cell that starts with `=`, `+`, `-`, `@`, tab or carriage return can be
/// executed as a formula when the file is opened in Excel or LibreOffice, so it
/// gets a leading apostrophe (the usual spreadsheet text marker).
pub fn csv_escape(value: &str) -> String {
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

/// Escapes a string for inclusion in a JSON string literal.
pub fn json_escape(value: &str) -> String {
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

/// Escapes a string for a Markdown table cell.
pub fn markdown_escape(value: &str) -> String {
    value.replace('|', "\\|").replace(['\n', '\r'], " ")
}

/// Escapes a string for HTML text and attribute values.
pub fn html_escape(value: &str) -> String {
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

/// Formats an absolute timestamp as `HH:MM:SS.mmm`.
pub fn format_time(t_ns: u64) -> String {
    let total_ms = t_ns / 1_000_000;
    let ms = total_ms % 1000;
    let secs = total_ms / 1000;
    let s = secs % 60;
    let m = (secs / 60) % 60;
    let h = (secs / 3600) % 24;
    format!("{h:02}:{m:02}:{s:02}.{ms:03}")
}

/// Formats a duration in nanoseconds with a fitting unit.
pub fn format_dur(dur: Option<u64>) -> String {
    match dur {
        Some(ns) if ns >= 1_000_000 => format!("{:.2} ms", ns as f64 / 1e6),
        Some(ns) if ns >= 1_000 => format!("{:.1} us", ns as f64 / 1e3),
        Some(ns) => format!("{ns} ns"),
        None => "-".to_owned(),
    }
}

/// The return value of an event as display text.
pub fn ret_text(event: &Event, text: &str) -> String {
    match &event.ret {
        Ret::Int(value) => value.to_string(),
        Ret::Errno(span) => format!("-1 {}", span.as_str(text)),
        Ret::Unknown => "?".to_owned(),
    }
}

const HTML_STYLE: &str = "body{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;margin:24px;color:#1b2229;background:#fff}\
h1{font-size:18px;margin:0 0 4px}.meta{color:#5c6672;font-size:12px;margin:0 0 12px}\
input{padding:6px 10px;width:min(360px,100%);margin:0 0 16px;border:1px solid #d3d8de;border-radius:6px}\
table{border-collapse:collapse;font-size:12px;width:100%}\
th,td{text-align:left;padding:3px 8px;border-bottom:1px solid #eef0f3;white-space:pre}\
th{position:sticky;top:0;background:#f6f7f9}tr.hit td{background:#fff3c4}tr.err td{background:#fbe3e1}tr.hit.err td{background:#f7dcc0}td:nth-child(2){text-align:right}\
h2{font-size:13px;margin:18px 0 6px}ul.findings{padding-left:18px;font-size:12px;margin:0 0 6px}ul.findings li{margin:2px 0}\
#s{margin-bottom:12px}#s td,#s th{text-align:right}#s td:first-child,#s th:first-child{text-align:left}";

const HTML_SCRIPT: &str = "document.getElementById('q').addEventListener('input',function(e){\
var q=e.target.value.toLowerCase();\
document.querySelectorAll('#t tbody tr').forEach(function(row){\
var hit=!q||row.textContent.toLowerCase().indexOf(q)>=0;\
row.hidden=!hit;\
row.classList.toggle('hit',!!q&&hit);});});";

/// Writes the events at `indices` of `trace` to `out` in the given format.
///
/// Indices out of range are skipped rather than panicking, so a caller race
/// between filtering and exporting can never crash the app.
pub fn write_export(
    out: &mut impl Write,
    format: ExportFormat,
    label: &str,
    trace: &Trace,
    indices: &[u32],
) -> std::io::Result<()> {
    let text = trace.text.as_str();
    let visible = || {
        indices
            .iter()
            .filter_map(|&index| trace.events.get(index as usize))
    };
    match format {
        ExportFormat::Csv => {
            writeln!(out, "time,pid,syscall,args,result,duration_ns,raw")?;
            for event in visible() {
                writeln!(
                    out,
                    "{},{},{},{},{},{},{}",
                    format_time(event.t_ns),
                    event.pid,
                    event.name.as_str(text),
                    csv_escape(event.args.as_str(text)),
                    csv_escape(&ret_text(event, text)),
                    event.dur_ns.unwrap_or(0),
                    csv_escape(event.raw.as_str(text)),
                )?;
            }
        }
        ExportFormat::Json => {
            write!(out, "[")?;
            for (position, event) in visible().enumerate() {
                if position > 0 {
                    write!(out, ",")?;
                }
                write!(
                    out,
                    "\n  {{\"time\":\"{}\",\"pid\":{},\"syscall\":\"{}\",\"args\":\"{}\",\"result\":\"{}\",\"duration_ns\":{},\"raw\":\"{}\"}}",
                    format_time(event.t_ns),
                    event.pid,
                    json_escape(event.name.as_str(text)),
                    json_escape(event.args.as_str(text)),
                    json_escape(&ret_text(event, text)),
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
            for event in visible() {
                writeln!(
                    out,
                    "| {} | {} | {} | {} | {} | {} |",
                    format_time(event.t_ns),
                    event.pid,
                    markdown_escape(event.name.as_str(text)),
                    markdown_escape(event.args.as_str(text)),
                    markdown_escape(&ret_text(event, text)),
                    format_dur(event.dur_ns),
                )?;
            }
        }
        ExportFormat::Html => {
            let summary = trace.summary();
            writeln!(out, "<!doctype html>")?;
            writeln!(
                out,
                "<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'\">"
            )?;
            writeln!(out, "<title>Syslumen - {}</title>", html_escape(label))?;
            writeln!(out, "<style>{HTML_STYLE}</style></head><body>")?;
            writeln!(out, "<h1>{}</h1>", html_escape(label))?;
            writeln!(
                out,
                "<p class=\"meta\">{} of {} events visible · {} syscalls · {} errors</p>",
                indices.len(),
                trace.events.len(),
                summary.syscalls,
                summary.errors
            )?;
            // The findings and the per-syscall table travel with the events,
            // so a shared report is readable on its own.
            let findings = super::insights::build(trace);
            if !findings.is_empty() {
                writeln!(out, "<h2>What stands out</h2><ul class=\"findings\">")?;
                for finding in &findings {
                    writeln!(out, "<li>{}</li>", html_escape(&finding.text))?;
                }
                writeln!(out, "</ul>")?;
            }
            writeln!(out, "<h2>Summary</h2>")?;
            writeln!(
                out,
                "<table id=\"s\"><thead><tr><th>syscall</th><th>calls</th><th>total</th><th>p95</th><th>errors</th></tr></thead><tbody>"
            )?;
            let mut ranked: Vec<&super::NameAgg> = summary.by_name.iter().collect();
            ranked.sort_by(|a, b| {
                b.total_ns
                    .cmp(&a.total_ns)
                    .then_with(|| a.name.cmp(&b.name))
            });
            for agg in ranked.iter().take(30) {
                writeln!(
                    out,
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    html_escape(&agg.name),
                    agg.count,
                    format_dur(Some(agg.total_ns)),
                    format_dur(Some(agg.percentile(0.95))),
                    agg.errors
                )?;
            }
            writeln!(out, "</tbody></table>")?;
            if let Some(rows) = super::summary::parse_strace_c(text) {
                writeln!(
                    out,
                    "<p class=\"meta\">{}</p>",
                    html_escape(&summary.strace_c_note(&rows))
                )?;
            }
            writeln!(
                out,
                "<input id=\"q\" type=\"search\" placeholder=\"filter events...\" autocomplete=\"off\">"
            )?;
            writeln!(
                out,
                "<table id=\"t\"><thead><tr><th>time</th><th>pid</th><th>syscall</th><th>args</th><th>result</th><th>duration</th></tr></thead><tbody>"
            )?;
            for event in visible() {
                let class = if event.flags.contains(EventFlags::ERROR) {
                    " class=\"err\""
                } else {
                    ""
                };
                writeln!(
                    out,
                    "<tr{class}><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    format_time(event.t_ns),
                    event.pid,
                    html_escape(event.name.as_str(text)),
                    html_escape(event.args.as_str(text)),
                    html_escape(&ret_text(event, text)),
                    format_dur(event.dur_ns),
                )?;
            }
            writeln!(out, "</tbody></table>")?;
            writeln!(out, "<script>{HTML_SCRIPT}</script>")?;
            writeln!(out, "</body></html>")?;
        }
        ExportFormat::ChromeTrace => {
            // Trace Event Format, as read by chrome://tracing and Perfetto.
            // Timestamps are microseconds; each thread is its own track.
            write!(out, "{{\"traceEvents\":[")?;
            let mut first = true;
            for event in visible() {
                if !first {
                    write!(out, ",")?;
                }
                first = false;
                let ts = event.t_ns as f64 / 1000.0;
                let args = format!(
                    "{{\"result\":\"{}\",\"args\":\"{}\"}}",
                    json_escape(&ret_text(event, text)),
                    json_escape(event.args.as_str(text)),
                );
                match event.dur_ns {
                    Some(dur) => write!(
                        out,
                        "\n  {{\"name\":\"{}\",\"cat\":\"syscall\",\"ph\":\"X\",\"ts\":{ts:.3},\"dur\":{:.3},\"pid\":{},\"tid\":{},\"args\":{args}}}",
                        json_escape(event.name.as_str(text)),
                        dur as f64 / 1000.0,
                        event.pid,
                        event.pid,
                    )?,
                    None => write!(
                        out,
                        "\n  {{\"name\":\"{}\",\"cat\":\"syscall\",\"ph\":\"i\",\"s\":\"t\",\"ts\":{ts:.3},\"pid\":{},\"tid\":{},\"args\":{args}}}",
                        json_escape(event.name.as_str(text)),
                        event.pid,
                        event.pid,
                    )?,
                }
            }
            writeln!(
                out,
                "\n],\"displayTimeUnit\":\"ms\",\"metadata\":{{\"source\":\"Syslumen\"}}}}"
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_are_safe() {
        assert_eq!(csv_escape("plain"), "plain");
        assert_eq!(csv_escape("a,b"), "\"a,b\"");
        assert_eq!(csv_escape("=cmd"), "'=cmd");
        assert_eq!(json_escape("a\"b\\c\nd"), "a\\\"b\\\\c\\nd");
        assert_eq!(markdown_escape("a|b\nc"), "a\\|b c");
        assert_eq!(html_escape("<a&b>"), "&lt;a&amp;b&gt;");
    }

    #[test]
    fn every_format_writes_something() {
        let trace = super::super::parse(
            "1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000004>\n",
        );
        let indices: Vec<u32> = (0..trace.events.len() as u32).collect();
        for format in ALL_FORMATS {
            let mut out = Vec::new();
            write_export(&mut out, format, "t.log", &trace, &indices).unwrap();
            assert!(!out.is_empty(), "{format:?} wrote nothing");
            assert!(std::str::from_utf8(&out).is_ok(), "{format:?} is not UTF-8");
        }
    }

    #[test]
    fn the_html_report_carries_the_summary_and_findings() {
        let mut text = String::from(
            "1 10:00:00.000000 openat(AT_FDCWD, \"/a<b>\", O_RDONLY) = 3 <0.000030>\n",
        );
        for i in 0..12 {
            text.push_str(&format!(
                "1 10:00:00.0000{i:02} openat(AT_FDCWD, \"/opt/lib{i}\", O_RDONLY) = -1 ENOENT (No such file or directory) <0.000010>\n"
            ));
        }
        let trace = super::super::parse(&text);
        let indices: Vec<u32> = (0..trace.events.len() as u32).collect();
        let mut out = Vec::new();
        write_export(&mut out, ExportFormat::Html, "t.log", &trace, &indices).unwrap();
        let html = String::from_utf8(out).unwrap();
        assert!(
            html.contains("<h2>What stands out</h2>"),
            "findings section"
        );
        assert!(html.contains("<h2>Summary</h2>"), "summary section");
        assert!(
            html.contains("Path probing"),
            "the enoent finding is rendered"
        );
        assert!(!html.contains("/a<b>"), "event args must be escaped");
        assert!(html.contains("a&lt;b&gt;"), "the escaped path is present");
    }

    #[test]
    fn out_of_range_indices_are_skipped() {
        let trace = super::super::parse("1 10:00:00.000000 read(3, \"x\", 1) = 1\n");
        let mut out = Vec::new();
        write_export(&mut out, ExportFormat::Csv, "t.log", &trace, &[0, 99]).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.lines().count(), 2, "header plus the one real event");
    }
}
