//! Core data types for a parsed trace.

/// A byte range into the trace source text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    /// Byte offset of the span in the source text.
    pub start: u32,
    /// Length of the span in bytes.
    pub len: u32,
}

impl Span {
    /// Builds a span from byte offsets (`start`, `len`).
    pub const fn new(start: usize, len: usize) -> Self {
        debug_assert!(start <= u32::MAX as usize && len <= u32::MAX as usize);
        Self {
            start: start as u32,
            len: len as u32,
        }
    }

    /// An empty span at `at`.
    pub const fn empty(at: usize) -> Self {
        Self::new(at, 0)
    }

    /// The span's text inside `text`.
    pub fn as_str<'a>(&self, text: &'a str) -> &'a str {
        &text[self.start as usize..self.start as usize + self.len as usize]
    }

    /// True when the span covers no bytes.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// Return value of a syscall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ret {
    /// A successful return value.
    Int(i64),
    /// The errno name, as a span into the source text (for example `ENOENT`).
    Errno(Span),
    /// A return value that could not be parsed.
    Unknown,
}

/// A short human description for a Linux errno name.
pub fn errno_description(name: &str) -> Option<&'static str> {
    Some(match name {
        "EPERM" => "Operation not permitted",
        "ENOENT" => "No such file or directory",
        "ESRCH" => "No such process",
        "EINTR" => "Interrupted system call",
        "EIO" => "Input/output error",
        "ENXIO" => "No such device or address",
        "E2BIG" => "Argument list too long",
        "ENOEXEC" => "Exec format error",
        "EBADF" => "Bad file descriptor",
        "ECHILD" => "No child processes",
        "EAGAIN" => "Resource temporarily unavailable",
        "ENOMEM" => "Cannot allocate memory",
        "EACCES" => "Permission denied",
        "EFAULT" => "Bad address",
        "EBUSY" => "Device or resource busy",
        "EEXIST" => "File exists",
        "EXDEV" => "Invalid cross-device link",
        "ENODEV" => "No such device",
        "ENOTDIR" => "Not a directory",
        "EISDIR" => "Is a directory",
        "EINVAL" => "Invalid argument",
        "ENFILE" => "Too many open files in system",
        "EMFILE" => "Too many open files",
        "ENOTTY" => "Inappropriate ioctl for device",
        "EFBIG" => "File too large",
        "ENOSPC" => "No space left on device",
        "ESPIPE" => "Illegal seek",
        "EROFS" => "Read-only file system",
        "EPIPE" => "Broken pipe",
        "ERANGE" => "Numerical result out of range",
        "EDEADLK" => "Resource deadlock avoided",
        "ENAMETOOLONG" => "File name too long",
        "ENOSYS" => "Function not implemented",
        "ENOTEMPTY" => "Directory not empty",
        "ELOOP" => "Too many levels of symbolic links",
        "ETIMEDOUT" => "Connection timed out",
        "ECONNREFUSED" => "Connection refused",
        "ECONNRESET" => "Connection reset by peer",
        "EADDRINUSE" => "Address already in use",
        "EHOSTUNREACH" => "No route to host",
        _ => return None,
    })
}

/// What a parsed line represents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    /// A normal syscall line.
    Syscall,
    /// The process exited (`+++ exited with N +++`).
    Exit,
    /// A signal delivered to the process.
    Signal,
}

/// Bit flags attached to an event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventFlags(u8);

impl EventFlags {
    /// The call returned an error.
    pub const ERROR: Self = Self(1 << 0);
    /// The line ended with `<unfinished ...>`.
    pub const UNFINISHED: Self = Self(1 << 1);
    /// A resumed line was merged into this event.
    pub const PAIRED: Self = Self(1 << 2);
    /// This is a `<... resumed>` line.
    pub const RESUMED: Self = Self(1 << 3);
    /// An strace notice (exited, killed, detached).
    pub const NOTICE: Self = Self(1 << 4);

    /// True when every flag in `other` is set.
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
    /// 1-based line number in the source text.
    pub line_no: u32,
    /// Thread id as printed by strace (named pid in its output).
    pub pid: u32,
    /// Absolute timestamp in nanoseconds (epoch or time-of-day, as printed).
    pub t_ns: u64,
    /// What the line represents.
    pub kind: EventKind,
    /// The syscall name.
    pub name: Span,
    /// The arguments, without the name and parentheses.
    pub args: Span,
    /// The arguments after a resumed tail, when the call was paired.
    pub args_tail: Option<Span>,
    /// The return value.
    pub ret: Ret,
    /// Duration in nanoseconds (strace -T).
    pub dur_ns: Option<u64>,
    /// Parsing flags.
    pub flags: EventFlags,
    /// The whole line.
    pub raw: Span,
}

/// Counters produced while parsing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParseStats {
    /// Total lines fed to the parser.
    pub lines: usize,
    /// Lines that became an event.
    pub parsed: usize,
    /// Lines that did not.
    pub unparsed: usize,
    /// Events that ended with `<unfinished ...>`.
    pub unfinished: usize,
    /// `<... resumed>` lines seen.
    pub resumed: usize,
    /// Unfinished calls that were resumed.
    pub paired: usize,
    /// Resumed lines with no open call.
    pub unmatched_resumed: usize,
    /// Calls that returned an error.
    pub errors: usize,
    /// Unfinished calls still waiting for their resumed line at end of input.
    pub open_at_end: usize,
}

/// Source text of a trace: owned in memory or mapped from a file.
#[derive(Debug)]
pub enum TraceText {
    /// Text held in memory.
    Owned(String),
    /// Text mapped from a file (must be valid UTF-8).
    Mapped(memmap2::Mmap),
}

impl TraceText {
    /// The text as a string slice.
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

/// One line the parser could not turn into an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnparsedLine {
    /// The whole line.
    pub raw: Span,
    /// Short explanation shown in the UI.
    pub reason: &'static str,
}

/// A parsed trace: the source text plus spans into it.
#[derive(Debug)]
pub struct Trace {
    /// The source text every span points into.
    pub text: TraceText,
    /// The parsed events, in line order.
    pub events: Vec<Event>,
    /// Parse counters.
    pub stats: ParseStats,
    /// The first few unparsed lines with a reason (all are counted in stats).
    pub unparsed_lines: Vec<UnparsedLine>,
}

#[cfg(test)]
mod tests {
    use super::errno_description;

    #[test]
    fn describes_common_errnos() {
        assert_eq!(
            errno_description("ENOENT"),
            Some("No such file or directory")
        );
        assert_eq!(errno_description("EACCES"), Some("Permission denied"));
        assert_eq!(errno_description("NOT_AN_ERRNO"), None);
    }
}
