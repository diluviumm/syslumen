//! Parsing of the `strace -k` call stacks that follow an event.
//!
//! ```text
//! openat(AT_FDCWD, "/etc/hosts", O_RDONLY) = 3 <0.000004>
//!  > /usr/lib/libc.so.6(open64+0x3b) [0x7f2c...]
//!  > /usr/bin/cat(main+0x1a) [0x5555...]
//! ```
//!
//! The stack lines are part of the event's raw span, so the frames are parsed
//! on demand and every field is a span into the original text.

use super::event::Span;

/// One frame of a `-k` stack: the module and the symbol inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StackFrame {
    /// Shared object or executable path.
    pub module: Span,
    /// Function name, as printed by strace.
    pub symbol: Span,
    /// Offset inside the symbol (`+0x3b`), when printed.
    pub offset: u64,
    /// Absolute runtime address (`[0x7f...]`), when printed.
    pub address: u64,
}

/// Reads the ` > module(symbol+0xoffset) [0xaddress]` lines out of a raw span.
///
/// Frames come in printed order: the innermost frame first.
pub fn parse_stack(text: &str, raw: Span) -> Vec<StackFrame> {
    let mut frames = Vec::new();
    let mut line_start = 0usize;
    for line in raw.as_str(text).split('\n') {
        let line_base = raw.start as usize + line_start;
        line_start += line.len() + 1;
        let trimmed = line.trim_start();
        let Some(rest) = trimmed.strip_prefix('>') else {
            continue;
        };
        let content = rest.trim_start();
        // Content is a suffix of the line, so this is its byte offset.
        let content_base = line_base + (line.len() - content.len());
        let Some(open) = content.find('(') else {
            continue;
        };
        let module_text = content[..open].trim_end();
        if module_text.is_empty() {
            continue;
        }
        let Some(close) = content[open..].find(')') else {
            continue;
        };
        let inner = &content[open + 1..open + close];
        let (symbol_text, offset) = match inner.split_once('+') {
            Some((symbol, offset)) => (symbol, parse_hex(offset).unwrap_or(0)),
            None => (inner, 0),
        };
        if symbol_text.is_empty() {
            continue;
        }
        let after = &content[open + close + 1..];
        let address = after
            .find("0x")
            .and_then(|at| {
                let hex: String = after[at + 2..]
                    .chars()
                    .take_while(|c| c.is_ascii_hexdigit())
                    .collect();
                u64::from_str_radix(&hex, 16).ok()
            })
            .unwrap_or(0);
        frames.push(StackFrame {
            module: Span::new(content_base, module_text.len()),
            symbol: Span::new(content_base + open + 1, symbol_text.len()),
            offset,
            address,
        });
    }
    frames
}

fn parse_hex(text: &str) -> Option<u64> {
    let digits = text
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X");
    u64::from_str_radix(digits, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_frames_in_printed_order() {
        let text = "\
1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000004>
 > /usr/lib/libc.so.6(open64+0x3b) [0x7f2c1234]
 > /usr/bin/cat(main+0x1a) [0x55551234]
1 10:00:00.000010 read(3, \"x\", 1) = 1 <0.000002>
";
        let trace = crate::model::parse(text);
        let event = &trace.events[0];
        let frames = parse_stack(trace.text.as_str(), event.raw);
        assert_eq!(frames.len(), 2);
        let frame_text = |index: usize| {
            (
                frames[index].module.as_str(trace.text.as_str()),
                frames[index].symbol.as_str(trace.text.as_str()),
                frames[index].offset,
                frames[index].address,
            )
        };
        assert_eq!(
            frame_text(0),
            ("/usr/lib/libc.so.6", "open64", 0x3b, 0x7f2c1234)
        );
        assert_eq!(frame_text(1), ("/usr/bin/cat", "main", 0x1a, 0x55551234));
        // The next event has no stack.
        assert!(parse_stack(trace.text.as_str(), trace.events[1].raw).is_empty());
    }

    #[test]
    fn tolerates_odd_frames() {
        let text =
            "1 10:00:00.000000 read(3, \"x\", 1) = 1 <0.000002>\n > broken\n > no-parens [0x1]\n";
        let trace = crate::model::parse(text);
        assert!(parse_stack(trace.text.as_str(), trace.events[0].raw).is_empty());
    }
}
