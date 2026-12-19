//! Line parser for `strace -f -tt -T -y` output.

use std::collections::HashMap;
use std::path::Path;

use super::event::{
    Event, EventFlags, EventKind, ParseStats, Ret, Span, Trace, TraceText, UnparsedLine,
};
use super::perf;

/// Parses an `strace` trace. Unknown lines are counted, never fatal.
pub fn parse(text: &str) -> Trace {
    if perf::looks_like_perf(text) {
        return perf::parse_perf(text);
    }
    let (events, stats, unparsed_lines) = parse_strace(text);
    Trace {
        text: TraceText::Owned(text.to_owned()),
        events,
        stats,
        unparsed_lines,
    }
}

/// Parses a trace file through a read-only memory map, without copying it.
pub fn parse_file(path: &Path) -> std::io::Result<Trace> {
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() > u32::MAX as u64 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "trace is larger than 4 GB; its spans are 32-bit",
        ));
    }
    // SAFETY: the mapping is read-only and kept alive inside the returned trace.
    let map = unsafe { memmap2::Mmap::map(&file)? };
    // A trace with a stray invalid byte is still worth exploring, so fall back
    // to a lossy copy instead of refusing the file.
    let text_owned = match std::str::from_utf8(&map) {
        Ok(_) => TraceText::Mapped(map),
        Err(_) => TraceText::Owned(String::from_utf8_lossy(&map).into_owned()),
    };
    let text = text_owned.as_str();
    let (events, stats, unparsed_lines) = if perf::looks_like_perf(text) {
        perf::parse_inner(text)
    } else {
        parse_strace(text)
    };
    Ok(Trace {
        text: text_owned,
        events,
        stats,
        unparsed_lines,
    })
}

/// Parses strace text and turns `-r` deltas into cumulative timestamps.
fn parse_strace(text: &str) -> (Vec<Event>, ParseStats, Vec<UnparsedLine>) {
    let relative = uses_relative_time(text);
    let (mut events, stats, unparsed_lines) = parse_inner(text);
    if relative {
        let mut running = 0u64;
        for event in &mut events {
            running = running.saturating_add(event.t_ns);
            event.t_ns = running;
        }
    }
    (events, stats, unparsed_lines)
}

/// True when the first timestamp is a small value without a `HH:MM:SS` part,
/// which is how `strace -r` prints the delta since the previous line.
fn uses_relative_time(text: &str) -> bool {
    text.lines()
        .find_map(timestamp_token)
        .and_then(|token| token.split_once('.'))
        .and_then(|(whole, _)| whole.parse::<u64>().ok())
        .is_some_and(|seconds| seconds < 86_400)
}

/// The timestamp token of a line, using the same prefix rules as the parser.
fn timestamp_token(line: &str) -> Option<&str> {
    let bytes = line.as_bytes();
    let mut pos = 0usize;
    if line.starts_with("[pid ") {
        pos = line.find(']')? + 1;
    } else {
        let mut digits = 0usize;
        while digits < bytes.len() && bytes[digits].is_ascii_digit() {
            digits += 1;
        }
        if digits > 0 && bytes.get(digits) == Some(&b' ') {
            let mut after = digits;
            while bytes.get(after) == Some(&b' ') {
                after += 1;
            }
            let token = line[after..].split(' ').next().unwrap_or("");
            if !looks_like_timestamp(token) {
                return None;
            }
            pos = after;
        }
    }
    while bytes.get(pos) == Some(&b' ') {
        pos += 1;
    }
    let token = line[pos..].split(' ').next().unwrap_or("");
    looks_like_timestamp(token).then_some(token)
}

/// State carried between incremental parses of appended text.
#[derive(Default)]
pub struct AppendState {
    parsed_len: usize,
    pending: HashMap<u32, usize>,
}

impl AppendState {
    pub fn new(parsed_len: usize) -> Self {
        Self {
            parsed_len,
            pending: HashMap::new(),
        }
    }

    /// Rebuilds the state of a trace parsed so far, keeping open calls paired.
    pub fn from_trace(trace: &Trace, parsed_len: usize) -> Self {
        let pending = trace
            .events
            .iter()
            .enumerate()
            .filter(|(_, event)| {
                event.flags.contains(EventFlags::UNFINISHED)
                    && !event.flags.contains(EventFlags::PAIRED)
            })
            .map(|(index, event)| (event.pid, index))
            .collect();
        Self {
            parsed_len,
            pending,
        }
    }

    pub fn parsed_len(&self) -> usize {
        self.parsed_len
    }
}

impl Trace {
    /// Appends file growth and parses only the new complete lines.
    ///
    /// A partial trailing line stays unparsed until more text arrives. Only
    /// owned traces can grow; mapped traces return `false` unchanged.
    pub fn append(&mut self, more: &str, state: &mut AppendState) -> bool {
        let TraceText::Owned(text) = &mut self.text else {
            return false;
        };
        text.push_str(more);
        let available = &text[state.parsed_len..];
        let cut = available.rfind('\n').map(|index| index + 1).unwrap_or(0);
        if cut > 0 {
            parse_lines(
                &available[..cut],
                state.parsed_len,
                &mut self.events,
                &mut state.pending,
                &mut self.stats,
                &mut self.unparsed_lines,
            );
            state.parsed_len += cut;
        }
        self.stats.open_at_end = state.pending.len();
        true
    }
}

fn parse_inner(text: &str) -> (Vec<Event>, ParseStats, Vec<UnparsedLine>) {
    let mut events = Vec::new();
    let mut stats = ParseStats::default();
    let mut pending: HashMap<u32, usize> = HashMap::new();
    let mut unparsed_lines = Vec::new();
    parse_lines(
        text,
        0,
        &mut events,
        &mut pending,
        &mut stats,
        &mut unparsed_lines,
    );
    stats.open_at_end = pending.len();
    (events, stats, unparsed_lines)
}

/// Records an unparsed line, bounded so a garbage file cannot grow without
/// limit (every line is still counted in the stats).
pub(super) fn note_unparsed(lines: &mut Vec<UnparsedLine>, raw: Span, reason: &'static str) {
    const MAX_RECORDED: usize = 10_000;
    if lines.len() < MAX_RECORDED {
        lines.push(UnparsedLine { raw, reason });
    }
}

fn parse_lines(
    text: &str,
    base_offset: usize,
    events: &mut Vec<Event>,
    pending: &mut HashMap<u32, usize>,
    stats: &mut ParseStats,
    unparsed_lines: &mut Vec<UnparsedLine>,
) {
    let mut offset = 0usize;
    for chunk in text.split_inclusive('\n') {
        let line = chunk.trim_end_matches(['\n', '\r']);
        let base = base_offset + offset;
        offset += chunk.len();
        if line.trim().is_empty() {
            continue;
        }
        // `strace -k` prints an indented call stack after each syscall; fold it
        // into the event it belongs to instead of counting it as garbage.
        if line.starts_with([' ', '\t'])
            && let Some(event) = events.last_mut()
        {
            let end = base + line.len();
            let raw_end = event.raw.start as usize + event.raw.len as usize;
            if end > raw_end {
                event.raw.len = (end - event.raw.start as usize) as u32;
            }
            stats.lines += 1;
            stats.parsed += 1;
            continue;
        }
        stats.lines += 1;
        parse_line(line, base, events, pending, stats, unparsed_lines);
    }
}

/// Parses several traces and merges their events in chronological order.
///
/// Spans are rebased into one combined text buffer, so events from every
/// source stay readable through the merged [`Trace::text`]. The combined text
/// must stay below 4 GB (spans are 32-bit); the CLI and the GUI check the file
/// sizes before calling this.
pub fn parse_many(texts: &[&str]) -> Trace {
    if texts.len() <= 1 {
        return parse(texts.first().copied().unwrap_or(""));
    }

    let mut combined = String::new();
    let mut events = Vec::new();
    let mut stats = ParseStats::default();
    let mut unparsed_lines = Vec::new();
    for text in texts {
        let Trace {
            text: source,
            events: source_events,
            stats: source_stats,
            unparsed_lines: source_unparsed,
        } = parse(text);
        let offset = combined.len() as u32;
        combined.push_str(source.as_str());
        if !combined.ends_with('\n') {
            combined.push('\n');
        }
        for mut event in source_events {
            rebase_event(&mut event, offset);
            events.push(event);
        }
        for mut line in source_unparsed {
            line.raw.start += offset;
            unparsed_lines.push(line);
        }
        stats.lines += source_stats.lines;
        stats.parsed += source_stats.parsed;
        stats.unparsed += source_stats.unparsed;
        stats.unfinished += source_stats.unfinished;
        stats.resumed += source_stats.resumed;
        stats.paired += source_stats.paired;
        stats.unmatched_resumed += source_stats.unmatched_resumed;
        stats.errors += source_stats.errors;
        stats.open_at_end += source_stats.open_at_end;
    }
    events.sort_by_key(|event| event.t_ns);

    Trace {
        text: TraceText::Owned(combined),
        events,
        stats,
        unparsed_lines,
    }
}

fn rebase_event(event: &mut Event, offset: u32) {
    fn shift(span: &mut Span, offset: u32) {
        span.start += offset;
    }
    shift(&mut event.name, offset);
    shift(&mut event.args, offset);
    shift(&mut event.raw, offset);
    if let Some(tail) = &mut event.args_tail {
        shift(tail, offset);
    }
    if let Ret::Errno(span) = &mut event.ret {
        shift(span, offset);
    }
}

fn parse_line(
    line: &str,
    base: usize,
    events: &mut Vec<Event>,
    pending: &mut HashMap<u32, usize>,
    stats: &mut ParseStats,
    unparsed_lines: &mut Vec<UnparsedLine>,
) {
    let bytes = line.as_bytes();
    let mut pos = 0usize;
    let mut pid: Option<u32> = None;

    if line.starts_with("[pid ") {
        if let Some(end) = line.find(']') {
            pid = line[5..end].trim().parse().ok();
            pos = end + 1;
        }
    } else {
        let mut digits = 0usize;
        while digits < bytes.len() && bytes[digits].is_ascii_digit() {
            digits += 1;
        }
        if digits > 0 && bytes.get(digits) == Some(&b' ') {
            let mut after = digits;
            while bytes.get(after) == Some(&b' ') {
                after += 1;
            }
            let token = line[after..].split(' ').next().unwrap_or("");
            if looks_like_timestamp(token) {
                pid = line[..digits].parse().ok();
                pos = after;
            }
        }
    }

    while bytes.get(pos) == Some(&b' ') {
        pos += 1;
    }

    let token = line[pos..].split(' ').next().unwrap_or("");
    let Some(t_ns) = parse_timestamp(token) else {
        stats.unparsed += 1;
        note_unparsed(unparsed_lines, Span::new(base, line.len()), "no timestamp");
        return;
    };
    pos += token.len();
    while bytes.get(pos) == Some(&b' ') {
        pos += 1;
    }

    let pid = pid.unwrap_or(0);
    let body = &line[pos..];
    let body_abs = base + pos;
    let line_no = stats.lines as u32;

    if body.starts_with("+++") || body.starts_with("---") {
        let kind = if body.starts_with("+++") {
            EventKind::Exit
        } else {
            EventKind::Signal
        };
        events.push(Event {
            line_no,
            pid,
            t_ns,
            kind,
            name: Span::new(body_abs, body.len()),
            args: Span::empty(body_abs),
            args_tail: None,
            ret: Ret::Unknown,
            dur_ns: None,
            flags: EventFlags::NOTICE,
            raw: Span::new(base, line.len()),
        });
        stats.parsed += 1;
        return;
    }

    if body.starts_with("<... ") {
        parse_resumed(
            line,
            body,
            body_abs,
            base,
            pid,
            t_ns,
            line_no,
            events,
            pending,
            stats,
            unparsed_lines,
        );
        return;
    }

    if body.contains('(') {
        parse_syscall(
            line,
            body,
            body_abs,
            base,
            pid,
            t_ns,
            line_no,
            events,
            pending,
            stats,
            unparsed_lines,
        );
        return;
    }

    stats.unparsed += 1;
    note_unparsed(unparsed_lines, Span::new(base, line.len()), "unknown line");
}

#[allow(clippy::too_many_arguments)]
fn parse_syscall(
    line: &str,
    body: &str,
    body_abs: usize,
    base: usize,
    pid: u32,
    t_ns: u64,
    line_no: u32,
    events: &mut Vec<Event>,
    pending: &mut HashMap<u32, usize>,
    stats: &mut ParseStats,
    unparsed_lines: &mut Vec<UnparsedLine>,
) {
    let trimmed = body.trim_end();
    let unfinished = trimmed.ends_with("<unfinished ...>");
    let Some(open) = body.find('(') else {
        stats.unparsed += 1;
        note_unparsed(unparsed_lines, Span::new(base, line.len()), "no arguments");
        return;
    };
    let name_end = body[..open].trim_end().len();
    if name_end == 0 {
        stats.unparsed += 1;
        note_unparsed(
            unparsed_lines,
            Span::new(base, line.len()),
            "no syscall name",
        );
        return;
    }
    let name = Span::new(body_abs, name_end);

    let (args_end, ret_start) = if unfinished {
        (
            trimmed.rfind("<unfinished ...>").unwrap_or(trimmed.len()),
            None,
        )
    } else {
        match split_return(body) {
            Some((close, ret)) => (close, Some(ret)),
            None => {
                stats.unparsed += 1;
                note_unparsed(
                    unparsed_lines,
                    Span::new(base, line.len()),
                    "no return value",
                );
                return;
            }
        }
    };

    let args = trimmed_span(body, body_abs, open + 1, args_end);
    let mut event = Event {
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
        raw: Span::new(base, line.len()),
    };

    if unfinished {
        event.flags |= EventFlags::UNFINISHED;
        events.push(event);
        pending.insert(pid, events.len() - 1);
        stats.unfinished += 1;
    } else {
        let Some(ret_start) = ret_start else {
            stats.unparsed += 1;
            return;
        };
        let (ret, dur) = parse_ret_and_duration(&body[ret_start..], body_abs + ret_start);
        event.ret = ret;
        event.dur_ns = dur;
        if matches!(&event.ret, Ret::Errno(_)) {
            event.flags |= EventFlags::ERROR;
            stats.errors += 1;
        }
        events.push(event);
    }
    stats.parsed += 1;
}

#[allow(clippy::too_many_arguments)]
fn parse_resumed(
    line: &str,
    body: &str,
    body_abs: usize,
    base: usize,
    pid: u32,
    t_ns: u64,
    line_no: u32,
    events: &mut Vec<Event>,
    pending: &mut HashMap<u32, usize>,
    stats: &mut ParseStats,
    unparsed_lines: &mut Vec<UnparsedLine>,
) {
    const HEAD: usize = "<... ".len();
    let after = &body[HEAD..];
    let Some(resumed_at) = after.find(" resumed>") else {
        stats.unparsed += 1;
        note_unparsed(
            unparsed_lines,
            Span::new(base, line.len()),
            "malformed resumed",
        );
        return;
    };
    let name = Span::new(body_abs + HEAD, resumed_at);
    let tail_start = HEAD + resumed_at + " resumed>".len();
    let tail_raw = &body[tail_start..];
    let Some((close, ret_at)) = split_return(tail_raw) else {
        stats.unparsed += 1;
        note_unparsed(
            unparsed_lines,
            Span::new(base, line.len()),
            "resumed without a return value",
        );
        return;
    };
    let tail = trimmed_span(body, body_abs, tail_start, tail_start + close);
    let ret_start = tail_start + ret_at;
    let (ret, dur) = parse_ret_and_duration(&body[ret_start..], body_abs + ret_start);
    stats.resumed += 1;
    stats.parsed += 1;

    if let Some(idx) = pending.remove(&pid) {
        let event = &mut events[idx];
        event.args_tail = Some(tail);
        event.ret = ret;
        event.dur_ns = dur;
        event.flags |= EventFlags::PAIRED;
        if matches!(&event.ret, Ret::Errno(_)) {
            event.flags |= EventFlags::ERROR;
            stats.errors += 1;
        }
        stats.paired += 1;
    } else {
        events.push(Event {
            line_no,
            pid,
            t_ns,
            kind: EventKind::Syscall,
            name,
            args: tail,
            args_tail: None,
            ret,
            dur_ns: dur,
            flags: EventFlags::RESUMED,
            raw: Span::new(base, line.len()),
        });
        stats.unmatched_resumed += 1;
    }
}

fn trimmed_span(body: &str, body_abs: usize, start: usize, end: usize) -> Span {
    if end < start {
        return Span::empty(body_abs + start);
    }
    let slice = &body[start..end];
    let trimmed = slice.trim();
    let lead = slice.len() - slice.trim_start().len();
    Span::new(body_abs + start + lead, trimmed.len())
}

/// Splits `...args) = result` into (index of `)`, index just after `=`).
///
/// strace pads the separator with an arbitrary number of spaces.
fn split_return(s: &str) -> Option<(usize, usize)> {
    let bytes = s.as_bytes();
    let mut limit = s.len();
    while let Some(eq) = s[..limit].rfind('=') {
        let mut j = eq;
        while j > 0 && bytes[j - 1] == b' ' {
            j -= 1;
        }
        if j > 0 && bytes[j - 1] == b')' {
            return Some((j - 1, eq + 1));
        }
        limit = eq;
    }
    None
}

fn parse_ret_and_duration(s: &str, abs: usize) -> (Ret, Option<u64>) {
    let s = s.trim_end();
    let (ret_text, duration) = match s.rfind('<') {
        Some(i) if s.ends_with('>') => {
            let inner = &s[i + 1..s.len() - 1];
            match inner.parse::<f64>() {
                Ok(secs) => (&s[..i], Some((secs * 1e9).round() as u64)),
                Err(_) => (s, None),
            }
        }
        _ => (s, None),
    };
    (parse_ret(ret_text, abs), duration)
}

fn parse_ret(s: &str, abs: usize) -> Ret {
    let lead = s.len() - s.trim_start().len();
    let t = s.trim_start();
    if t == "?" {
        return Ret::Unknown;
    }
    if let Some(rest) = t.strip_prefix("-1 ") {
        let name = rest.trim_start();
        let len = name.find([' ', '(']).unwrap_or(name.len());
        return Ret::Errno(Span::new(abs + lead + 3, len));
    }
    let num: String = t
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    if !num.is_empty()
        && num != "-"
        && let Ok(value) = num.parse::<i64>()
    {
        return Ret::Int(value);
    }
    Ret::Unknown
}

fn looks_like_timestamp(s: &str) -> bool {
    match s.split_once('.') {
        Some((whole, frac)) => {
            !frac.is_empty()
                && frac.chars().all(|c| c.is_ascii_digit())
                && (whole.contains(':')
                    || (!whole.is_empty() && whole.chars().all(|c| c.is_ascii_digit())))
        }
        None => false,
    }
}

fn parse_timestamp(s: &str) -> Option<u64> {
    let (whole, frac) = s.split_once('.').unwrap_or((s, ""));
    // Take characters, not bytes: the input may contain multibyte text.
    let mut frac: String = frac.chars().take(9).collect();
    while frac.len() < 9 {
        frac.push('0');
    }
    let ns: u64 = frac.parse().ok()?;

    // Saturating math: a malformed timestamp must not overflow.
    if whole.contains(':') {
        let mut parts = whole.split(':');
        let hours: u64 = parts.next()?.parse().ok()?;
        let minutes: u64 = parts.next()?.parse().ok()?;
        let seconds: u64 = parts.next()?.parse().ok()?;
        let seconds = hours
            .saturating_mul(3600)
            .saturating_add(minutes.saturating_mul(60))
            .saturating_add(seconds);
        Some(seconds.saturating_mul(1_000_000_000).saturating_add(ns))
    } else {
        let seconds: u64 = whole.parse().ok()?;
        Some(seconds.saturating_mul(1_000_000_000).saturating_add(ns))
    }
}
