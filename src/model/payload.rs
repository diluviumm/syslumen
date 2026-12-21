//! Decoding the string arguments strace prints, for the hex view.

/// Syscalls whose string argument is data (not a path or a name).
const DATA_CARRYING: &[&str] = &[
    "read",
    "write",
    "pread64",
    "pwrite64",
    "readv",
    "writev",
    "recvfrom",
    "sendto",
    "recvmsg",
    "sendmsg",
    "recv",
    "send",
    "getdents64",
];

/// The first string literal in a data-carrying syscall's arguments, decoded
/// from strace's C escaping (`\n`, `\xNN`, octal `\NNN`, `\\`, `\"`).
/// `None` for other syscalls or when no literal is present (a bare pointer).
pub fn first_buffer(name: &str, args: &str) -> Option<Vec<u8>> {
    if !DATA_CARRYING.contains(&name) {
        return None;
    }
    let start = args.find('"')? + 1;
    let mut bytes = Vec::new();
    let mut chars = args[start..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(bytes),
            '\\' => match chars.next()? {
                'n' => bytes.push(b'\n'),
                't' => bytes.push(b'\t'),
                'r' => bytes.push(b'\r'),
                '\\' => bytes.push(b'\\'),
                '"' => bytes.push(b'"'),
                'a' => bytes.push(7),
                'b' => bytes.push(8),
                'f' => bytes.push(12),
                'v' => bytes.push(11),
                'x' => {
                    let hi = chars.next()?.to_digit(16)?;
                    let lo = chars.next()?.to_digit(16)?;
                    bytes.push((hi * 16 + lo) as u8);
                }
                d if d.is_digit(8) => {
                    let mut value = d.to_digit(8)?;
                    for _ in 0..2 {
                        match chars.clone().next().and_then(|c| c.to_digit(8)) {
                            Some(digit) => {
                                chars.next();
                                value = value * 8 + digit;
                            }
                            None => break,
                        }
                    }
                    bytes.push(value as u8);
                }
                other => {
                    let mut buf = [0u8; 4];
                    bytes.extend_from_slice(other.encode_utf8(&mut buf).as_bytes());
                }
            },
            other => {
                let mut buf = [0u8; 4];
                bytes.extend_from_slice(other.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    // An unterminated literal (strace cut the line) still gives its bytes.
    Some(bytes)
}

/// A classic hex + ASCII dump, 16 bytes per line.
pub fn hexdump(bytes: &[u8]) -> String {
    let mut out = String::new();
    for (line, chunk) in bytes.chunks(16).enumerate() {
        out.push_str(&format!("{:08x}  ", line * 16));
        for i in 0..16 {
            if i == 8 {
                out.push(' ');
            }
            match chunk.get(i) {
                Some(byte) => out.push_str(&format!("{byte:02x} ")),
                None => out.push_str("   "),
            }
        }
        out.push('|');
        for &byte in chunk {
            out.push(if (0x20..0x7f).contains(&byte) {
                byte as char
            } else {
                '.'
            });
        }
        out.push_str("|\n");
    }
    out.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_strace_escapes() {
        assert_eq!(
            first_buffer("read", "(3, \"a\\nb\", 3)"),
            Some(b"a\nb".to_vec())
        );
        assert_eq!(
            first_buffer("read", "(3, \"\\x7fELF\", 4)"),
            Some(vec![0x7f, b'E', b'L', b'F'])
        );
        assert_eq!(
            first_buffer("write", "(3, \"\\177ELF\\0\", 5)"),
            Some(vec![0x7f, b'E', b'L', b'F', 0])
        );
        // A quote inside the buffer does not end it early.
        assert_eq!(
            first_buffer("write", "(3, \"a\\\"b\", 3)"),
            Some(b"a\"b".to_vec())
        );
        // The ... after a cut buffer is not data.
        assert_eq!(
            first_buffer("read", "(3, \"ab\"..., 4096)"),
            Some(b"ab".to_vec())
        );
        // Paths and pointers are not data.
        assert_eq!(first_buffer("openat", "(AT_FDCWD, \"/a\", O_RDONLY)"), None);
        assert_eq!(first_buffer("read", "(3, 0x7ffd, 4)"), None);
    }

    #[test]
    fn the_dump_has_hex_and_ascii_columns() {
        let dump = hexdump(b"hello\nworld");
        assert_eq!(dump.lines().count(), 1);
        assert!(
            dump.starts_with("00000000  68 65 6c 6c 6f 0a 77 6f  72 6c 64"),
            "{dump}"
        );
        assert!(dump.ends_with("|hello.world|"), "{dump}");
        let long = hexdump(&[0u8; 17]);
        assert_eq!(long.lines().count(), 2);
        assert!(long.lines().nth(1).unwrap().starts_with("00000010  00"));
        assert_eq!(hexdump(b""), "");
    }
}
