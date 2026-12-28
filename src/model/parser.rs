//! Line parser for `strace -f -tt -T -y` output.

use std::collections::HashMap;
use std::path::Path;

use super::event::{
    Event, EventFlags, EventKind, ParseStats, Ret, Span, Trace, TraceText, UnparsedLine,
};
use super::perf;

/// Cooperative progress and cancellation for long parses.
///
/// The parser advances the counter as it consumes the text and checks the
/// cancel flag every few lines; a cancelled parse returns `None` instead of a
/// partial trace.
#[derive(Default)]
pub struct ParseControl {
    done: std::sync::atomic::AtomicUsize,
    total: std::sync::atomic::AtomicUsize,
    cancelled: std::sync::atomic::AtomicBool,
}

impl ParseControl {
    /// A fresh control, nothing cancelled.
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks the running parse to stop. It stops at the next check.
    pub fn cancel(&self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// True once `cancel` was called.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Bytes consumed so far, and the total for this parse (0 before it starts).
    pub fn progress(&self) -> (usize, usize) {
        (
            self.done.load(std::sync::atomic::Ordering::Relaxed),
            self.total.load(std::sync::atomic::Ordering::Relaxed),
        )
    }

    fn begin(&self, total: usize) {
        self.total
            .store(total, std::sync::atomic::Ordering::Relaxed);
    }

    fn advance(&self, bytes: usize) {
        self.done
            .fetch_add(bytes, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Parses an `strace` trace. Unknown lines are counted, never fatal.
pub fn parse(text: &str) -> Trace {
    parse_inner_public(text, None).expect("a parse without a control never cancels")
}

/// Like [`parse`], but cancellable: `None` means the control was cancelled.
pub fn parse_with_control(text: &str, control: &ParseControl) -> Option<Trace> {
    control.begin(text.len());
    parse_inner_public(text, Some(control))
}

fn parse_inner_public(text: &str, control: Option<&ParseControl>) -> Option<Trace> {
    if perf::looks_like_perf(text) {
        return Some(perf::parse_perf(text));
    }
    let (events, stats, unparsed_lines) = parse_strace(text, control)?;
    Some(Trace {
        text: TraceText::Owned(text.to_owned()),
        events,
        stats,
        unparsed_lines,
    })
}

/// Parses a trace file through a read-only memory map, without copying it.
pub fn parse_file(path: &Path) -> std::io::Result<Trace> {
    parse_file_inner(path, None)
        .map(|trace| trace.expect("a parse without a control never cancels"))
}

/// Like [`parse_file`], but cancellable: `Ok(None)` means it was cancelled.
pub fn parse_file_with_control(
    path: &Path,
    control: &ParseControl,
) -> std::io::Result<Option<Trace>> {
    if let Ok(metadata) = std::fs::metadata(path) {
        control.begin(metadata.len().min(u32::MAX as u64) as usize);
    }
    parse_file_inner(path, Some(control))
}

fn parse_file_inner(path: &Path, control: Option<&ParseControl>) -> std::io::Result<Option<Trace>> {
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
        match parse_strace(text, control) {
            Some(parsed) => parsed,
            None => return Ok(None),
        }
    };
    Ok(Some(Trace {
        text: text_owned,
        events,
        stats,
        unparsed_lines,
    }))
}

/// Parses strace text and turns `-r` deltas into cumulative timestamps.
fn parse_strace(
    text: &str,
    control: Option<&ParseControl>,
) -> Option<(Vec<Event>, ParseStats, Vec<UnparsedLine>)> {
    let relative = uses_relative_time(text);
    let (mut events, stats, unparsed_lines) = parse_inner(text, control)?;
    if relative {
        let mut running = 0u64;
        for event in &mut events {
            running = running.saturating_add(event.t_ns);
            event.t_ns = running;
        }
    }
    Some((events, stats, unparsed_lines))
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
            timestamp_at(&line[after..])?;
            pos = after;
        }
    }
    while bytes.get(pos) == Some(&b' ') {
        pos += 1;
    }
    timestamp_at(&line[pos..]).map(|(token, _)| token)
}

/// The timestamp at the start of `s` and how many bytes it spans.
/// `strace -tt` prints a date before the time (`2026-12-21 10:00:00.123456`),
/// so one timestamp can be two tokens.
fn timestamp_at(s: &str) -> Option<(&str, usize)> {
    let token = s.split(' ').next().unwrap_or("");
    if looks_like_timestamp(token) {
        return Some((token, token.len()));
    }
    if !looks_like_date(token) {
        return None;
    }
    let after_date = token.len();
    let rest = s[after_date..].trim_start_matches(' ');
    let skipped = after_date + (s[after_date..].len() - rest.len());
    let time = rest.split(' ').next().unwrap_or("");
    looks_like_timestamp(time).then_some((time, skipped + time.len()))
}

/// `YYYY-MM-DD`: the date `strace -tt` puts before the time.
fn looks_like_date(s: &str) -> bool {
    let mut parts = s.split('-');
    let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    [year, month, day]
        .iter()
        .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        && year.len() == 4
        && month.len() == 2
        && day.len() == 2
}

/// State carried between incremental parses of appended text.
#[derive(Default)]
/// The state carried between `Trace::append` calls.
pub struct AppendState {
    parsed_len: usize,
    pending: HashMap<u32, usize>,
}

impl AppendState {
    /// Starts from `parsed_len` bytes already parsed, with no open calls.
    pub fn new(parsed_len: usize) -> Self {
        Self {
            parsed_len,
            pending: HashMap::new(),
        }
    }

    /// Rebuilds the state of a trace parsed so far, keeping open calls paired.
    ///
    /// `parsed_len` is snapped to the last complete line: anything after the
    /// final newline counts as not parsed yet (see `Trace::append`).
    pub fn from_trace(trace: &Trace, parsed_len: usize) -> Self {
        let text = trace.text.as_str();
        let parsed_len = text[..parsed_len.min(text.len())]
            .rfind('\n')
            .map(|index| index + 1)
            .unwrap_or(0);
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

    /// Bytes already parsed (always on a line boundary).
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
                0,
                &mut self.events,
                &mut state.pending,
                &mut self.stats,
                &mut self.unparsed_lines,
                None,
            );
            state.parsed_len += cut;
        }
        self.stats.open_at_end = state.pending.len();
        true
    }
}

fn parse_inner(
    text: &str,
    control: Option<&ParseControl>,
) -> Option<(Vec<Event>, ParseStats, Vec<UnparsedLine>)> {
    let workers = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1);
    if workers > 1 && text.len() >= PARALLEL_THRESHOLD {
        parse_inner_parallel(text, workers, control)
    } else {
        parse_inner_sequential(text, control)
    }
}

fn parse_inner_sequential(
    text: &str,
    control: Option<&ParseControl>,
) -> Option<(Vec<Event>, ParseStats, Vec<UnparsedLine>)> {
    let mut events = Vec::new();
    let mut stats = ParseStats::default();
    let mut pending: HashMap<u32, usize> = HashMap::new();
    let mut unparsed_lines = Vec::new();
    parse_lines(
        text,
        0,
        0,
        &mut events,
        &mut pending,
        &mut stats,
        &mut unparsed_lines,
        control,
    );
    if control.is_some_and(ParseControl::is_cancelled) {
        return None;
    }
    stats.open_at_end = pending.len();
    Some((events, stats, unparsed_lines))
}

/// Traces below this size are parsed on one thread: thread setup costs more
/// than it saves.
const PARALLEL_THRESHOLD: usize = 1 << 20;
/// Kept unparsed lines; the rest is only counted.
const MAX_RECORDED_UNPARSED: usize = 10_000;

/// Records an unparsed line, bounded so a garbage file cannot grow without
/// limit (every line is still counted in the stats).
pub(super) fn note_unparsed(lines: &mut Vec<UnparsedLine>, raw: Span, reason: &'static str) {
    if lines.len() < MAX_RECORDED_UNPARSED {
        lines.push(UnparsedLine { raw, reason });
    }
}

/// One parsed slice of the trace.
struct Chunk {
    events: Vec<Event>,
    stats: ParseStats,
    unparsed_lines: Vec<UnparsedLine>,
}

fn parse_chunk(
    text: &str,
    base_offset: usize,
    line_base: usize,
    control: Option<&ParseControl>,
) -> Chunk {
    // One event per line at most; an exact reserve avoids both repeated growth
    // and over-allocating in every thread.
    let lines = text
        .as_bytes()
        .iter()
        .filter(|byte| **byte == b'\n')
        .count();
    let mut events = Vec::with_capacity(lines);
    let mut stats = ParseStats::default();
    let mut pending = HashMap::new();
    let mut unparsed_lines = Vec::new();
    parse_lines(
        text,
        base_offset,
        line_base,
        &mut events,
        &mut pending,
        &mut stats,
        &mut unparsed_lines,
        control,
    );
    Chunk {
        events,
        stats,
        unparsed_lines,
    }
}

/// Splits at line boundaries on byte shares. A chunk never starts with a
/// `-k` stack line, so stacks stay with the event they describe.
fn split_chunks(text: &str, workers: usize) -> Vec<(usize, usize, &str)> {
    let len = text.len();
    let mut chunks = Vec::with_capacity(workers);
    let mut start = 0usize;
    let mut line_base = 0usize;
    for worker in 1..workers {
        if start >= len {
            break;
        }
        let mut end = len * worker / workers;
        if end <= start {
            continue;
        }
        while end < len && !text.as_bytes()[end].eq(&b'\n') {
            end += 1;
        }
        if end < len {
            end += 1;
        }
        // Start each chunk on a line that produces an event: a blank line,
        // a -k stack line or garbage would otherwise fold into the previous
        // chunk's last event in the sequential parser.
        while end < len {
            let first = text[end..].split('\n').next().unwrap_or("");
            if line_makes_event(first) {
                break;
            }
            end += first.len();
            if end < len {
                end += 1;
            }
        }
        if end > start && end < len {
            chunks.push((start, line_base, &text[start..end]));
            // The line counter only counts non-empty lines, like parse_lines.
            line_base += text[start..end]
                .split_inclusive('\n')
                .filter(|line| !line.trim().is_empty())
                .count();
            start = end;
        }
    }
    chunks.push((start, line_base, &text[start..]));
    chunks
}

/// True when the line alone produces an event (used to pick chunk starts).
fn line_makes_event(line: &str) -> bool {
    if line.trim().is_empty() || line.starts_with([' ', '\t']) {
        return false;
    }
    let mut events = Vec::new();
    let mut pending = HashMap::new();
    let mut stats = ParseStats::default();
    let mut unparsed = Vec::new();
    parse_line(
        line,
        0,
        0,
        &mut events,
        &mut pending,
        &mut stats,
        &mut unparsed,
    );
    !events.is_empty()
}

fn parse_inner_parallel(
    text: &str,
    workers: usize,
    control: Option<&ParseControl>,
) -> Option<(Vec<Event>, ParseStats, Vec<UnparsedLine>)> {
    let parts: Vec<Chunk> = std::thread::scope(|scope| {
        let handles: Vec<_> = split_chunks(text, workers)
            .into_iter()
            .map(|(start, line_base, chunk)| {
                scope.spawn(move || parse_chunk(chunk, start, line_base, control))
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| match handle.join() {
                Ok(chunk) => chunk,
                Err(panic) => std::panic::resume_unwind(panic),
            })
            .collect()
    });

    if control.is_some_and(ParseControl::is_cancelled) {
        return None;
    }
    let mut events = Vec::with_capacity(parts.iter().map(|part| part.events.len()).sum());
    let mut stats = ParseStats::default();
    let mut unparsed_lines = Vec::new();
    for part in parts {
        stats.lines += part.stats.lines;
        stats.parsed += part.stats.parsed;
        stats.unparsed += part.stats.unparsed;
        stats.resumed += part.stats.resumed;
        stats.errors += part.stats.errors;
        events.extend(part.events);
        unparsed_lines.extend(part.unparsed_lines);
    }
    unparsed_lines.truncate(MAX_RECORDED_UNPARSED);

    // Rejoin pairs split across chunks, replaying the sequential pending map:
    // a resumed line consumes the most recent unfinished call of its thread.
    let mut pending: HashMap<u32, usize> = HashMap::new();
    let mut absorbed = vec![false; events.len()];
    for index in 0..events.len() {
        let flags = events[index].flags;
        let pid = events[index].pid;
        if flags.contains(EventFlags::RESUMED) {
            if let Some(previous) = pending.remove(&pid) {
                let ret = events[index].ret;
                let duration = events[index].dur_ns;
                let tail = events[index].args;
                let failed = matches!(ret, Ret::Errno(_));
                let target = &mut events[previous];
                target.args_tail = Some(tail);
                target.ret = ret;
                target.dur_ns = duration;
                target.flags |= EventFlags::PAIRED;
                if failed {
                    target.flags |= EventFlags::ERROR;
                    stats.errors += 1;
                }
                absorbed[index] = true;
            }
        } else if flags.contains(EventFlags::PAIRED) {
            // Paired inside its chunk: it consumed the pending slot too.
            pending.remove(&pid);
        } else if flags.contains(EventFlags::UNFINISHED) {
            pending.insert(pid, index);
        }
    }
    if absorbed.iter().any(|&value| value) {
        let mut index = 0;
        events.retain(|_| {
            let keep = !absorbed[index];
            index += 1;
            keep
        });
    }

    stats.unfinished = events
        .iter()
        .filter(|event| event.flags.contains(EventFlags::UNFINISHED))
        .count();
    stats.paired = events
        .iter()
        .filter(|event| event.flags.contains(EventFlags::PAIRED))
        .count();
    stats.unmatched_resumed = events
        .iter()
        .filter(|event| {
            event.flags.contains(EventFlags::RESUMED) && !event.flags.contains(EventFlags::PAIRED)
        })
        .count();
    stats.open_at_end = pending.len();
    Some((events, stats, unparsed_lines))
}

#[allow(clippy::too_many_arguments)]
fn parse_lines(
    text: &str,
    base_offset: usize,
    line_base: usize,
    events: &mut Vec<Event>,
    pending: &mut HashMap<u32, usize>,
    stats: &mut ParseStats,
    unparsed_lines: &mut Vec<UnparsedLine>,
    control: Option<&ParseControl>,
) {
    let mut offset = 0usize;
    let mut lines_since_check = 0usize;
    for chunk in text.split_inclusive('\n') {
        let line = chunk.trim_end_matches(['\n', '\r']);
        let base = base_offset + offset;
        offset += chunk.len();
        if let Some(control) = control {
            control.advance(chunk.len());
            lines_since_check += 1;
            if lines_since_check >= 256 {
                lines_since_check = 0;
                if control.is_cancelled() {
                    return;
                }
            }
        }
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
        parse_line(
            line,
            base,
            line_base,
            events,
            pending,
            stats,
            unparsed_lines,
        );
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
    line_base: usize,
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
            if timestamp_at(&line[after..]).is_some() {
                pid = line[..digits].parse().ok();
                pos = after;
            }
        }
    }

    while bytes.get(pos) == Some(&b' ') {
        pos += 1;
    }

    let Some((token, consumed)) = timestamp_at(&line[pos..]) else {
        stats.unparsed += 1;
        note_unparsed(unparsed_lines, Span::new(base, line.len()), "no timestamp");
        return;
    };
    let Some(t_ns) = parse_timestamp(token) else {
        stats.unparsed += 1;
        note_unparsed(unparsed_lines, Span::new(base, line.len()), "no timestamp");
        return;
    };
    pos += consumed;
    while bytes.get(pos) == Some(&b' ') {
        pos += 1;
    }

    let pid = pid.unwrap_or(0);
    let body = &line[pos..];
    let body_abs = base + pos;
    let line_no = (line_base + stats.lines) as u32;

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

#[cfg(test)]
mod tests {
    use super::*;

    /// The parallel parser must be indistinguishable from the sequential one.
    fn assert_same(text: &str, workers: usize) {
        let sequential = parse_inner_sequential(text, None).expect("no control never cancels");
        let parallel = parse_inner_parallel(text, workers, None).expect("no control never cancels");
        assert_eq!(
            sequential.0.len(),
            parallel.0.len(),
            "event count for {text:?}"
        );
        for (a, b) in sequential.0.iter().zip(&parallel.0) {
            for (field, x, y) in [
                (
                    "line_no",
                    format!("{:?}", a.line_no),
                    format!("{:?}", b.line_no),
                ),
                ("pid", format!("{:?}", a.pid), format!("{:?}", b.pid)),
                ("t_ns", format!("{:?}", a.t_ns), format!("{:?}", b.t_ns)),
                ("kind", format!("{:?}", a.kind), format!("{:?}", b.kind)),
                ("name", format!("{:?}", a.name), format!("{:?}", b.name)),
                ("args", format!("{:?}", a.args), format!("{:?}", b.args)),
                (
                    "args_tail",
                    format!("{:?}", a.args_tail),
                    format!("{:?}", b.args_tail),
                ),
                ("ret", format!("{:?}", a.ret), format!("{:?}", b.ret)),
                (
                    "dur_ns",
                    format!("{:?}", a.dur_ns),
                    format!("{:?}", b.dur_ns),
                ),
                ("flags", format!("{:?}", a.flags), format!("{:?}", b.flags)),
                ("raw", format!("{:?}", a.raw), format!("{:?}", b.raw)),
            ] {
                if field == "raw" && x != y {
                    let tail = |span: Span| {
                        let raw = span.as_str(text);
                        raw[raw.len().saturating_sub(120)..].to_owned()
                    };
                    panic!(
                        "raw differs: seq {:?} vs par {:?}\nseq tail {:?}\npar tail {:?}",
                        a.raw,
                        b.raw,
                        tail(a.raw),
                        tail(b.raw)
                    );
                }
                assert_eq!(
                    x, y,
                    "field {field} differs\nsequential {a:?}\nparallel   {b:?}\ntext {text:?}"
                );
            }
        }
        assert_eq!(sequential.2, parallel.2, "unparsed for {text:?}");
        assert_eq!(sequential.1, parallel.1, "stats for {text:?}");
    }

    #[test]
    #[cfg_attr(miri, ignore = "builds and parses 50k events; throughput, not UB")]
    fn cancellation_stops_the_parse() {
        let mut text = String::new();
        for i in 0..50_000u32 {
            text.push_str(&format!(
                "1 10:00:00.{:06} read(3, \"x\", 1) = 1 <0.000001>\n",
                i % 1_000_000
            ));
        }
        let control = ParseControl::new();
        control.cancel();
        assert!(parse_with_control(&text, &control).is_none());
        let (done, total) = control.progress();
        assert_eq!(total, text.len());
        assert!(done <= total);

        let control = ParseControl::new();
        let trace = parse_with_control(&text, &control).expect("not cancelled");
        assert_eq!(trace.events.len(), 50_000);
        let (done, total) = control.progress();
        assert_eq!(done, total, "a finished parse consumes the whole text");
    }

    #[test]
    #[cfg_attr(miri, ignore = "20k events and the demo trace; throughput, not UB")]
    fn parallel_parsing_matches_sequential() {
        assert_same(include_str!("../../samples/demo.log"), 3);
        assert_same(include_str!("../../samples/demo.log"), 7);

        // An unfinished call in the first chunk, resumed in the last one.
        let mut text =
            String::from("1 10:00:00.000000 futex(0x1, FUTEX_WAIT, 0 <unfinished ...>\n");
        for i in 0..40 {
            text.push_str(&format!(
                "2 10:00:00.{i:06} read(3, \"x\", 1) = 1 <0.000001>\n"
            ));
        }
        text.push_str("1 10:00:01.000000 <... futex resumed>) = 0 <0.000100>\n");
        assert_same(&text, 4);

        // -k stacks that straddle split points.
        let mut stacked = String::new();
        for i in 0..30 {
            stacked.push_str(&format!(
                "1 10:00:00.{i:06} openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000001>\n"
            ));
            stacked.push_str(
                " > /lib/libc.so.6(open64+0x3b) [0x7f1]\n > /bin/cat(main+0x1a) [0x5501]\n",
            );
        }
        assert_same(&stacked, 5);

        // A real-sized input (well above the parallel threshold, many chunks).
        let mut large = String::new();
        for i in 0..20_000u32 {
            large.push_str(&format!(
                "{} 10:00:00.{:06} openat(AT_FDCWD, \"/tmp/f{}\", O_RDONLY) = {} <0.000001>\n",
                i % 7,
                i % 1_000_000,
                i,
                i % 100
            ));
        }
        assert!(large.len() >= PARALLEL_THRESHOLD);
        assert_same(&large, 8);
    }

    #[test]
    #[cfg_attr(miri, ignore = "200 random parses; throughput, not UB")]
    fn parallel_parsing_matches_sequential_on_random_lines() {
        const PIECES: &[&str] = &[
            "1 10:00:00.000000 ",
            "2 10:00:00.500000 ",
            "openat(AT_FDCWD, \"/a\", O_RDONLY) = 3",
            "read(3, \"x\", 1) = 1",
            "futex(0x1, FUTEX_WAIT, 0",
            " <unfinished ...>",
            " <... futex resumed>) = 0",
            " <0.000010>",
            "\n",
            "garbage ",
            " > /lib/libc.so.6(main+0x1) [0x7f1]",
            "\n",
        ];
        let mut rng = 0x1234_5678_9abc_def0u64;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        for _ in 0..200 {
            let mut text = String::new();
            for _ in 0..(next() % 60 + 1) {
                text.push_str(PIECES[(next() as usize) % PIECES.len()]);
            }
            assert_same(&text, 4);
        }
    }

    #[test]
    fn parses_the_date_prefixed_timestamps_of_strace_tt() {
        let trace = crate::model::parse(
            "2026-12-21 10:00:00.123456 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000010>\n\
             123  2026-12-21 10:00:01.500000 read(3, \"x\", 1) = 1 <0.000020>\n",
        );
        assert_eq!(trace.events.len(), 2);
        assert_eq!(
            trace.events[0].t_ns,
            10 * 3600 * 1_000_000_000 + 123_456_000
        );
        assert_eq!(trace.events[0].pid, 0);
        // The pid prefix in front of a date still parses as the pid.
        assert_eq!(trace.events[1].pid, 123);
        assert_eq!(
            trace.events[1].t_ns,
            10 * 3600 * 1_000_000_000 + 1_500_000_000
        );
    }
}
