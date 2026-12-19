use super::*;

/// Escapes one CSV cell and neutralizes spreadsheet formulas.
///
/// A cell that starts with `=`, `+`, `-`, `@`, tab or carriage return can be
/// executed as a formula when the file is opened in Excel or LibreOffice, so it
/// gets a leading apostrophe (the usual spreadsheet text marker).
pub(super) fn json_escape(value: &str) -> String {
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

pub(super) fn markdown_escape(value: &str) -> String {
    value.replace('|', "\\|").replace(['\n', '\r'], " ")
}

pub(super) fn write_export(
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
        ExportFormat::Html => {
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
                "<p class=\"meta\">{} of {} events visible</p>",
                indices.len(),
                trace.events.len()
            )?;
            writeln!(
                out,
                "<input id=\"q\" type=\"search\" placeholder=\"filter events...\" autocomplete=\"off\">"
            )?;
            writeln!(
                out,
                "<table id=\"t\"><thead><tr><th>time</th><th>pid</th><th>syscall</th><th>args</th><th>result</th><th>duration</th></tr></thead><tbody>"
            )?;
            for &index in indices {
                let event = &trace.events[index as usize];
                let class = if event.flags.contains(EventFlags::ERROR) {
                    " class=\"err\""
                } else {
                    ""
                };
                writeln!(
                    out,
                    "<tr{class}><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    SyslumenApp::format_time(event.t_ns),
                    event.pid,
                    html_escape(event.name.as_str(text)),
                    html_escape(event.args.as_str(text)),
                    html_escape(&SyslumenApp::ret_text(event, text)),
                    SyslumenApp::format_dur(event.dur_ns),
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
            for &index in indices {
                let event = &trace.events[index as usize];
                if !first {
                    write!(out, ",")?;
                }
                first = false;
                let ts = event.t_ns as f64 / 1000.0;
                let args = format!(
                    "{{\"result\":\"{}\",\"args\":\"{}\"}}",
                    json_escape(&SyslumenApp::ret_text(event, text)),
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

pub(super) const HTML_STYLE: &str = "body{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;margin:24px;color:#1b2229;background:#fff}\
h1{font-size:18px;margin:0 0 4px}.meta{color:#5c6672;font-size:12px;margin:0 0 12px}\
input{padding:6px 10px;width:min(360px,100%);margin:0 0 16px;border:1px solid #d3d8de;border-radius:6px}\
table{border-collapse:collapse;font-size:12px;width:100%}\
th,td{text-align:left;padding:3px 8px;border-bottom:1px solid #eef0f3;white-space:pre}\
th{position:sticky;top:0;background:#f6f7f9}tr.hit td{background:#fff3c4}tr.err td{background:#fbe3e1}tr.hit.err td{background:#f7dcc0}td:nth-child(2){text-align:right}";

pub(super) const HTML_SCRIPT: &str = "document.getElementById('q').addEventListener('input',function(e){\
var q=e.target.value.toLowerCase();\
document.querySelectorAll('#t tbody tr').forEach(function(row){\
var hit=!q||row.textContent.toLowerCase().indexOf(q)>=0;\
row.hidden=!hit;\
row.classList.toggle('hit',!!q&&hit);});});";

pub(super) fn html_escape(value: &str) -> String {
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

pub(super) fn csv_escape(value: &str) -> String {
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
