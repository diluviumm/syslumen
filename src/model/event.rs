//! Core data types for a parsed trace.

/// A byte range into the trace source text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: u32,
    pub len: u32,
}

impl Span {
    pub const fn new(start: usize, len: usize) -> Self {
        debug_assert!(start <= u32::MAX as usize && len <= u32::MAX as usize);
        Self {
            start: start as u32,
            len: len as u32,
        }
    }

    pub const fn empty(at: usize) -> Self {
        Self::new(at, 0)
    }

    pub fn as_str<'a>(&self, text: &'a str) -> &'a str {
        &text[self.start as usize..self.start as usize + self.len as usize]
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// Return value of a syscall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ret {
    Int(i64),
    /// The errno name, as a span into the source text (for example `ENOENT`).
    Errno(Span),
    Unknown,
}

/// What a parsed line represents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    Syscall,
    Exit,
    Signal,
}

/// Bit flags attached to an event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventFlags(u8);

impl EventFlags {
    pub const ERROR: Self = Self(1 << 0);
    pub const UNFINISHED: Self = Self(1 << 1);
    pub const PAIRED: Self = Self(1 << 2);
    pub const RESUMED: Self = Self(1 << 3);
    pub const NOTICE: Self = Self(1 << 4);

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl std::ops::BitOr for EventFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for EventFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// One line of the trace.
///
/// `<unfinished ...>` / `<... resumed>` pairs collapse into the first event:
/// the resumed tail and the final result are attached to it.
#[derive(Clone, Debug)]
pub struct Event {
    pub line_no: u32,
    /// Thread id as printed by strace (named pid in its output).
    pub pid: u32,
    /// Absolute timestamp in nanoseconds (epoch or time-of-day, as printed).
    pub t_ns: u64,
    pub kind: EventKind,
    pub name: Span,
    pub args: Span,
    pub args_tail: Option<Span>,
    pub ret: Ret,
    pub dur_ns: Option<u64>,
    pub flags: EventFlags,
    pub raw: Span,
}

/// Counters produced while parsing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParseStats {
    pub lines: usize,
    pub parsed: usize,
    pub unparsed: usize,
    pub unfinished: usize,
    pub resumed: usize,
    pub paired: usize,
    pub unmatched_resumed: usize,
    pub errors: usize,
    /// Unfinished calls still waiting for their resumed line at end of input.
    pub open_at_end: usize,
}

/// Source text of a trace: owned in memory or mapped from a file.
#[derive(Debug)]
pub enum TraceText {
    Owned(String),
    Mapped(memmap2::Mmap),
}

impl TraceText {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Owned(text) => text,
            // Only `parse_file` builds this variant, after UTF-8 validation.
            Self::Mapped(map) => unsafe { std::str::from_utf8_unchecked(map) },
        }
    }
}

impl From<String> for TraceText {
    fn from(text: String) -> Self {
        Self::Owned(text)
    }
}

/// A parsed trace: the source text plus spans into it.
#[derive(Debug)]
pub struct Trace {
    pub text: TraceText,
    pub events: Vec<Event>,
    pub stats: ParseStats,
}
