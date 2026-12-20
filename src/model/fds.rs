//! Open file descriptors inferred from the `strace -y` annotations.
//!
//! strace appends `<path>` (or `<TCP:...>`) after file descriptors it knows:
//! `openat(...) = 3</etc/ld.so.cache>`, `read(3</etc/ld.so.cache>, ...)`,
//! `close(3</etc/ld.so.cache>)`. Replaying those annotations gives the last
//! known fd table per thread without touching the kernel. Descriptors are kept
//! after the process exits: this is an explorer, not an accounting tool.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::event::{EventKind, Ret, Trace};

/// Open descriptors per thread: (pid, sorted (fd, path) pairs).
pub type FdTable = Vec<(u32, Vec<(i32, String)>)>;

/// Syscalls whose return annotation names a resource that was opened.
const OPENING: &[&str] = &[
    "open",
    "openat",
    "openat2",
    "creat",
    "socket",
    "socketpair",
    "accept",
    "accept4",
    "pipe",
    "pipe2",
    "eventfd",
    "eventfd2",
    "epoll_create",
    "epoll_create1",
    "inotify_init",
    "inotify_init1",
    "memfd_create",
    "shm_open",
];

/// The replayed descriptor tables and the interesting findings.
#[derive(Default)]
pub struct FdReport {
    /// Last known path per descriptor, per thread.
    pub table: FdTable,
    /// Threads that exited while descriptors were still listed.
    pub exited: Vec<u32>,
    /// Paths opened more than once, most opened first.
    pub repeated: Vec<(String, usize)>,
}

/// Builds the fd report by replaying every event of the trace.
pub fn build(trace: &Trace) -> FdReport {
    let text = trace.text.as_str();
    let mut table: HashMap<u32, BTreeMap<i32, String>> = HashMap::new();
    let mut exited = BTreeSet::new();
    let mut opens: HashMap<String, usize> = HashMap::new();
    for event in &trace.events {
        let fds = table.entry(event.pid).or_default();
        let mut last = None;
        for (fd, path) in annotations(event.raw.as_str(text)) {
            fds.insert(fd, path.to_owned());
            last = Some(path);
        }
        let name = event.name.as_str(text);
        if OPENING.contains(&name)
            && let Some(path) = last
        {
            *opens.entry(path.to_owned()).or_default() += 1;
        }
        if event.kind == EventKind::Exit {
            exited.insert(event.pid);
        }
        if name == "close"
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
    let exited: Vec<u32> = exited
        .into_iter()
        .filter(|pid| table.iter().any(|(open, _)| open == pid))
        .collect();
    let mut repeated: Vec<(String, usize)> =
        opens.into_iter().filter(|(_, count)| *count > 1).collect();
    repeated.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    repeated.truncate(10);
    FdReport {
        table,
        exited,
        repeated,
    }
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
        let trace = crate::model::parse(text);
        let report = build(&trace);
        assert_eq!(
            report.table,
            vec![(2, vec![(4, "TCP:[127.0.0.1:5000]".to_owned())])]
        );
        // The thread exited with its socket still listed.
        assert_eq!(report.exited, vec![2]);
    }

    #[test]
    fn keeps_open_descriptors_and_counts_repeated_opens() {
        let text = "\
1 10:00:00.000000 openat(AT_FDCWD</tmp>, \"/a\", O_RDONLY) = 3</a> <0.000001>
1 10:00:00.000010 openat(AT_FDCWD</tmp>, \"/b\", O_RDONLY) = 5</b> <0.000001>
1 10:00:00.000020 openat(AT_FDCWD</tmp>, \"/b\", O_RDONLY) = 6</b> <0.000001>
1 10:00:00.000030 close(3</a>) = 0 <0.000001>
";
        let trace = crate::model::parse(text);
        let report = build(&trace);
        assert_eq!(
            report.table,
            vec![(1, vec![(5, "/b".to_owned()), (6, "/b".to_owned())])]
        );
        assert!(report.exited.is_empty());
        assert_eq!(report.repeated, vec![("/b".to_owned(), 2)]);
    }
}
