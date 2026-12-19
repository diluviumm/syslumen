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
pub fn looks_like_perf(text: &str) -> bool {
    text.lines().take(50).any(|line| {
        find_marker(line).is_some()
            && line
                .split_whitespace()
                .any(|token| timestamp_token(token.trim_end_matches(':')).is_some())
    })
}

/// Parses perf/ftrace output into a trace that owns its text.
pub fn parse_perf(text: &str) -> Trace {
    let (events, stats, unparsed_lines) = parse_inner(text);
    Trace {
        text: TraceText::Owned(text.to_owned()),
        events,
        stats,
        unparsed_lines,
    }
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
