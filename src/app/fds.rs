//! Open file descriptors inferred from the `strace -y` annotations.
//!
//! strace appends `<path>` (or `<TCP:...>`) after file descriptors it knows:
//! `openat(...) = 3</etc/ld.so.cache>`, `read(3</etc/ld.so.cache>, ...)`,
//! `close(3</etc/ld.so.cache>)`. Replaying those annotations gives the last
//! known fd table per thread without touching the kernel. Descriptors are kept
//! after the process exits: this is an explorer, not an accounting tool.

use super::*;

/// Open descriptors per thread: (pid, sorted (fd, path) pairs).
pub(super) type FdTable = Vec<(u32, Vec<(i32, String)>)>;

/// Builds the fd table by replaying every event of the trace.
pub(super) fn build(trace: &Trace) -> FdTable {
    let text = trace.text.as_str();
    let mut table: HashMap<u32, std::collections::BTreeMap<i32, String>> = HashMap::new();
    for event in &trace.events {
        let fds = table.entry(event.pid).or_default();
        for (fd, path) in annotations(event.raw.as_str(text)) {
            fds.insert(fd, path.to_owned());
        }
        if event.name.as_str(text) == "close"
            && matches!(event.ret, Ret::Int(0))
            && let Some(fd) = first_number(event.args.as_str(text))
        {
            fds.remove(&fd);
        }
    }
    let mut table: Vec<(u32, Vec<(i32, String)>)> = table
        .into_iter()
        .filter(|(_, fds)| !fds.is_empty())
        .map(|(pid, fds)| (pid, fds.into_iter().collect()))
        .collect();
    table.sort_by_key(|(pid, _)| *pid);
    table
}

/// The `N<path>` annotations in one line, in order.
fn annotations(text: &str) -> Vec<(i32, &str)> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'<' {
            let mut start = index;
            while start > 0 && bytes[start - 1].is_ascii_digit() {
                start -= 1;
            }
            if start < index
                && let Ok(fd) = text[start..index].parse::<i32>()
                && let Some(end) = text[index + 1..].find('>')
            {
                found.push((fd, &text[index + 1..index + 1 + end]));
                index += end + 1;
            }
        }
        index += 1;
    }
    found
}

/// The first integer in the text, for `close(3</path>)`.
fn first_number(text: &str) -> Option<i32> {
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let len = text[start..]
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len() - start);
    text[start..start + len].parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_annotations_and_skips_durations() {
        let text = "openat(AT_FDCWD</tmp>, \"/a\", O_RDONLY) = 3</a> <0.000004>";
        assert_eq!(annotations(text), vec![(3, "/a")]);
        assert!(annotations("<unfinished ...>").is_empty());
        assert!(annotations("<... read resumed>) = 1").is_empty());
    }

    #[test]
    fn tables_follow_open_read_close() {
        let text = "\
1 10:00:00.000000 openat(AT_FDCWD</tmp>, \"/a\", O_RDONLY) = 3</a> <0.000001>
1 10:00:00.000010 read(3</a>, \"x\", 1) = 1 <0.000001>
1 10:00:00.000020 close(3</a>) = 0 <0.000001>
2 10:00:00.000030 socket(AF_INET, SOCK_STREAM, IPPROTO_TCP) = 4<TCP:[127.0.0.1:5000]> <0.000001>
2 10:00:00.000040 +++ exited with 0 +++
";
        let trace = syslumen::model::parse(text);
        assert_eq!(
            build(&trace),
            vec![(2, vec![(4, "TCP:[127.0.0.1:5000]".to_owned())])]
        );
    }

    #[test]
    fn keeps_open_descriptors() {
        let text = "\
1 10:00:00.000000 openat(AT_FDCWD</tmp>, \"/a\", O_RDONLY) = 3</a> <0.000001>
1 10:00:00.000010 openat(AT_FDCWD</tmp>, \"/b\", O_RDONLY) = 5</b> <0.000001>
1 10:00:00.000020 close(3</a>) = 0 <0.000001>
";
        let trace = syslumen::model::parse(text);
        assert_eq!(build(&trace), vec![(1, vec![(5, "/b".to_owned())])]);
    }
}
