//! Parser for `perf script` and `ftrace` syscall traces.
//!
//! Both formats print one line per syscall entry and exit:
//!
//! ```text
//! bash 1234 [001] 12345.678901: syscalls:sys_enter_openat: dfd: 0xffffff9c, filename: /etc/ld.so.cache, flags: 0x80000
//! bash 1234 [001] 12345.678950: syscalls:sys_exit_openat: 0x3
//! ```
//!
//! Entries and exits are paired per pid; the exit fills in the return value
//! and the duration of the entry event.

use std::collections::HashMap;

use super::event::{
    Event, EventFlags, EventKind, ParseStats, Ret, Span, Trace, TraceText, UnparsedLine,
};
use super::parser::note_unparsed;

/// True when the text looks like perf/ftrace syscall output rather than strace.
///
/// Covers both the enter/exit form (`perf script`, `ftrace`) and the
/// one-line-per-call form (`perf trace`).
pub fn looks_like_perf(text: &str) -> bool {
    text.lines().take(50).any(|line| {
        (find_marker(line).is_some()
            && line
                .split_whitespace()
                .any(|token| timestamp_token(token.trim_end_matches(':')).is_some()))
            || trace_call(line, 0).is_some()
    })
}

/// Parses perf/ftrace output into a trace that owns its text.
pub fn parse_perf(text: &str) -> Trace {
    if text
        .lines()
        .take(50)
        .any(|line| find_marker(line).is_some())
    {
        let (events, stats, unparsed_lines) = parse_inner(text);
        return Trace {
            text: TraceText::Owned(text.to_owned()),
            events,
            stats,
            unparsed_lines,
        };
    }
    parse_perf_trace(text)
}

pub(super) fn parse_inner(text: &str) -> (Vec<Event>, ParseStats, Vec<UnparsedLine>) {
    let mut events: Vec<Event> = Vec::new();
    let mut stats = ParseStats::default();
    let mut unparsed_lines = Vec::new();
    let mut pending: HashMap<u32, usize> = HashMap::new();
    let mut offset = 0usize;

    for chunk in text.split_inclusive('\n') {
        let line = chunk.trim_end_matches(['\n', '\r']);
        let base = offset;
        offset += chunk.len();
        if line.trim().is_empty() {
            continue;
        }
        stats.lines += 1;

        let Some((marker, is_exit)) = find_marker(line) else {
            stats.unparsed += 1;
            note_unparsed(
                &mut unparsed_lines,
                Span::new(base, line.len()),
                "not a syscall line",
            );
            continue;
        };
        let Some(t_ns) = line[..marker]
            .split_whitespace()
            .rev()
            .find_map(|token| timestamp_token(token.trim_end_matches(':')))
        else {
            stats.unparsed += 1;
            note_unparsed(
                &mut unparsed_lines,
                Span::new(base, line.len()),
                "no timestamp",
            );
            continue;
        };
        let pid = line[..marker]
            .find('[')
            .and_then(|open| line[..open].split_whitespace().last())
            .and_then(|token| token.rsplit('-').next())
            .and_then(|token| token.parse::<u32>().ok())
            .unwrap_or(0);

        let name_start = marker
            + if is_exit {
                "sys_exit_".len()
            } else {
                "sys_enter_".len()
            };
        let name_len = line[name_start..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(line.len() - name_start);
        if name_len == 0 {
            stats.unparsed += 1;
            note_unparsed(
                &mut unparsed_lines,
                Span::new(base, line.len()),
                "no syscall name",
            );
            continue;
        }
        let name = Span::new(name_start, name_len);
        let rest_start = name_start + name_len;
        let raw = Span::new(base, line.len());
        let line_no = stats.lines as u32;

        if is_exit {
            let ret = parse_ret(&line[rest_start..]);
            let failed = matches!(ret, Ret::Int(value) if value < 0);
            if let Some(index) = pending.remove(&pid) {
                let event = &mut events[index];
                event.ret = ret;
                event.dur_ns = Some(t_ns.saturating_sub(event.t_ns));
                if failed {
                    event.flags |= EventFlags::ERROR;
                    stats.errors += 1;
                }
                stats.paired += 1;
            } else {
                let mut flags = EventFlags::default();
                if failed {
                    flags |= EventFlags::ERROR;
                    stats.errors += 1;
                }
                events.push(Event {
                    line_no,
                    pid,
                    t_ns,
                    kind: EventKind::Syscall,
                    name,
                    args: Span::empty(rest_start),
                    args_tail: None,
                    ret,
                    dur_ns: None,
                    flags,
                    raw,
                });
                stats.unmatched_resumed += 1;
            }
        } else {
            let (args_text, args_offset) = strip_args(&line[rest_start..]);
            let args = Span::new(rest_start + args_offset, args_text.trim_end().len());
            events.push(Event {
                line_no,
                pid,
                t_ns,
                kind: EventKind::Syscall,
                name,
                args,
                args_tail: None,
                ret: Ret::Unknown,
                dur_ns: None,
                flags: EventFlags::default(),
                raw,
            });
            pending.insert(pid, events.len() - 1);
            stats.unfinished += 1;
        }
        stats.parsed += 1;
    }

    stats.open_at_end = pending.len();
    (events, stats, unparsed_lines)
}

fn find_marker(line: &str) -> Option<(usize, bool)> {
    match (line.find("sys_enter_"), line.find("sys_exit_")) {
        (Some(enter), Some(exit)) => Some(if enter < exit {
            (enter, false)
        } else {
            (exit, true)
        }),
        (Some(enter), None) => Some((enter, false)),
        (None, Some(exit)) => Some((exit, true)),
        (None, None) => None,
    }
}

fn timestamp_token(token: &str) -> Option<u64> {
    let (sec, frac) = token.split_once('.')?;
    if sec.is_empty()
        || frac.is_empty()
        || frac.len() > 9
        || !sec.chars().all(|c| c.is_ascii_digit())
        || !frac.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let frac_len = frac.len() as u32;
    let sec: u64 = sec.parse().ok()?;
    let frac: u64 = frac.parse().ok()?;
    let scale = 10u64.pow(9 - frac_len);
    Some(
        sec.saturating_mul(1_000_000_000)
            .saturating_add(frac * scale),
    )
}

fn strip_args(rest: &str) -> (&str, usize) {
    if let Some(stripped) = rest.strip_prefix(": ") {
        (stripped, 2)
    } else if let Some(stripped) = rest.strip_prefix(':') {
        (stripped, 1)
    } else if let Some(stripped) = rest.strip_prefix('(') {
        (stripped.strip_suffix(')').unwrap_or(stripped), 1)
    } else {
        (rest, 0)
    }
}

fn parse_ret(rest: &str) -> Ret {
    let value = rest.trim_matches(|c: char| c == ':' || c == '(' || c == ')' || c.is_whitespace());
    if let Some(hex) = value.strip_prefix("0x")
        && let Ok(raw) = u64::from_str_radix(hex, 16)
    {
        return Ret::Int(raw as i64);
    }
    if let Ok(number) = value.parse::<i64>() {
        return Ret::Int(number);
    }
    Ret::Unknown
}

/// One parsed `perf trace` call line, with offsets into the line.
struct TraceCall<'a> {
    t_ns: u64,
    dur_ns: Option<u64>,
    pid: u32,
    name: &'a str,
    name_offset: usize,
    args: &'a str,
    args_offset: usize,
    ret: Ret,
}

/// Parses one `perf trace` line:
///
/// ```text
///     0.123 ( 0.012 ms): openat/1234  openat(dfd: CWD, filename: "/a") = 3
///     0.456 ( 0.003 ms): cat/1234  read(fd: 3, count: 1) = -1 ENOENT (No such file)
/// ```
///
/// `base` is the offset of the line inside the trace text, so spans (including
/// the errno text) address the whole text.
fn trace_call(line: &str, base: usize) -> Option<TraceCall<'_>> {
    let ms_end = line.find("ms):")?;
    let dur_open = line[..ms_end].rfind('(')?;
    let dur: f64 = line[dur_open + 1..ms_end].trim().parse().ok()?;
    let secs: f64 = line[..dur_open].split_whitespace().last()?.parse().ok()?;
    if !secs.is_finite() || secs < 0.0 || !dur.is_finite() || dur < 0.0 {
        return None;
    }
    let t_ns = (secs * 1e9).round() as u64;
    let dur_ns = (dur * 1e6).round() as u64;

    let after_start = ms_end + "ms):".len();
    let after = &line[after_start..];
    let paren = after.find('(')?;
    let name_end = after[..paren].trim_end().len();
    let name_start = after[..name_end]
        .rfind(char::is_whitespace)
        .map(|index| index + 1)
        .unwrap_or(0);
    let name = &after[name_start..name_end];
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let pid = after[..name_start]
        .split_whitespace()
        .last()
        .and_then(|token| token.rsplit(['/', ':']).next())
        .and_then(|digits| digits.parse::<u32>().ok())
        .unwrap_or(0);

    let close = after.rfind(") = ")?;
    if close < paren {
        return None;
    }
    let args = &after[paren + 1..close];
    let ret_start = close + ") = ".len();
    let ret_part = &after[ret_start..];
    let ret_trim = ret_part.trim_start();
    let ret_offset = ret_start + (ret_part.len() - ret_trim.len());
    let mut tokens = ret_trim.split_whitespace();
    let first = tokens.next()?;
    let ret = match first.parse::<i64>() {
        Ok(value) if value < 0 => match tokens
            .next()
            .filter(|token| token.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
        {
            Some(errno) => Ret::Errno(Span::new(
                base + after_start + ret_offset + ret_trim.find(errno)?,
                errno.len(),
            )),
            None => Ret::Int(value),
        },
        Ok(value) => Ret::Int(value),
        Err(_) => Ret::Unknown,
    };

    Some(TraceCall {
        t_ns,
        dur_ns: Some(dur_ns),
        pid,
        name,
        name_offset: after_start + name_start,
        args,
        args_offset: after_start + paren + 1,
        ret,
    })
}

/// Parses one-line-per-call `perf trace` output.
fn parse_perf_trace(text: &str) -> Trace {
    let mut events = Vec::new();
    let mut stats = ParseStats::default();
    let mut unparsed_lines = Vec::new();
    let mut offset = 0usize;

    for chunk in text.split_inclusive('\n') {
        let line = chunk.trim_end_matches(['\n', '\r']);
        let base = offset;
        offset += chunk.len();
        if line.trim().is_empty() {
            continue;
        }
        stats.lines += 1;
        let Some(call) = trace_call(line, base) else {
            stats.unparsed += 1;
            note_unparsed(
                &mut unparsed_lines,
                Span::new(base, line.len()),
                "not a perf trace call line",
            );
            continue;
        };
        let failed = match call.ret {
            Ret::Int(value) => value < 0,
            Ret::Errno(_) => true,
            Ret::Unknown => false,
        };
        let mut flags = EventFlags::default();
        if failed {
            flags |= EventFlags::ERROR;
            stats.errors += 1;
        }
        events.push(Event {
            line_no: stats.lines as u32,
            pid: call.pid,
            t_ns: call.t_ns,
            kind: EventKind::Syscall,
            name: Span::new(base + call.name_offset, call.name.len()),
            args: Span::new(base + call.args_offset, call.args.trim_end().len()),
            args_tail: None,
            ret: call.ret,
            dur_ns: call.dur_ns,
            flags,
            raw: Span::new(base, line.len()),
        });
        stats.parsed += 1;
    }

    Trace {
        text: TraceText::Owned(text.to_owned()),
        events,
        stats,
        unparsed_lines,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACE: &str = "\
     0.123 ( 0.012 ms): openat/1234  openat(dfd: CWD, filename: \"/etc/ld.so.cache\", flags: O_RDONLY|O_CLOEXEC) = 3
     0.456 ( 0.003 ms): read/1234  read(fd: 3, buf: 0x7f, count: 1) = 1
     0.789 ( 0.002 ms): cat/1234  read(fd: 9, buf: 0x7f, count: 1) = -1 ENOENT (No such file or directory)
not a call line
";

    #[test]
    fn detects_and_parses_perf_trace() {
        assert!(looks_like_perf(TRACE));
        let trace = parse_perf(TRACE);
        assert_eq!(trace.events.len(), 3);
        assert_eq!(trace.stats.unparsed, 1);
        let text = trace.text.as_str();
        let first = &trace.events[0];
        assert_eq!(first.name.as_str(text), "openat");
        assert!(first.args.as_str(text).starts_with("dfd: CWD"));
        assert_eq!(first.pid, 1234);
        assert_eq!(first.dur_ns, Some(12_000));
        assert_eq!(first.ret, Ret::Int(3));
        assert_eq!(trace.events[1].dur_ns, Some(3_000));
        let failed = &trace.events[2];
        assert!(failed.flags.contains(EventFlags::ERROR));
        assert!(matches!(&failed.ret, Ret::Errno(span) if span.as_str(text) == "ENOENT"));
        // Every span addresses the whole text.
        for event in &trace.events {
            for span in [event.name, event.args, event.raw] {
                assert!(span.start as usize + span.len as usize <= text.len());
            }
        }
    }

    #[test]
    fn strace_is_not_perf() {
        assert!(!looks_like_perf(
            "1234 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3\n"
        ));
    }
}
