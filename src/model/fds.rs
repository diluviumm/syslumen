//! Open file descriptors inferred from the `strace -y` annotations.
//!
//! strace appends `<path>` (or `<TCP:...>`) after file descriptors it knows:
//! `openat(...) = 3</etc/ld.so.cache>`, `read(3</etc/ld.so.cache>, ...)`,
//! `close(3</etc/ld.so.cache>)`. Replaying those annotations gives the last
//! known fd table per thread without touching the kernel. Descriptors are kept
//! after the process exits: this is an explorer, not an accounting tool.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::event::{Event, EventKind, Ret, Trace};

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
    /// When each descriptor was opened and (if it was) closed:
    /// (pid, fd, path, opened_ns, closed_ns), longest-lived first.
    pub lifetimes: Vec<(u32, i32, String, u64, Option<u64>)>,
    /// Bytes read and written per path: (path, read, written), busiest
    /// first.
    pub io: Vec<(String, u64, u64)>,
}

/// Syscalls whose return value is the byte count of a read.
const READERS: &[&str] = &["read", "pread64", "readv", "recvfrom", "recvmsg", "recv"];

/// Syscalls whose return value is the byte count of a write.
const WRITERS: &[&str] = &["write", "pwrite64", "writev", "sendto", "sendmsg", "send"];

/// Builds the fd report by replaying every event of the trace.
pub fn build(trace: &Trace) -> FdReport {
    let text = trace.text.as_str();
    let mut table: HashMap<u32, BTreeMap<i32, String>> = HashMap::new();
    let mut exited = BTreeSet::new();
    let mut opens: HashMap<String, usize> = HashMap::new();
    // Descriptors currently open: (pid, fd) -> (path, opened_at).
    let mut live: HashMap<(u32, i32), (String, u64)> = HashMap::new();
    let mut lifetimes: Vec<(u32, i32, String, u64, Option<u64>)> = Vec::new();
    let mut io: HashMap<String, (u64, u64)> = HashMap::new();
    for event in &trace.events {
        let fds = table.entry(event.pid).or_default();
        let mut last = None;
        for (fd, path) in annotations(event.raw.as_str(text)) {
            // A descriptor reused for another path ends the old lifetime.
            if let Some((old, opened)) = live.remove(&(event.pid, fd)) {
                if old != path {
                    lifetimes.push((event.pid, fd, old, opened, Some(event.t_ns)));
                } else {
                    live.insert((event.pid, fd), (old, opened));
                }
            }
            live.entry((event.pid, fd))
                .or_insert_with(|| (path.to_owned(), event.t_ns));
            fds.insert(fd, path.to_owned());
            last = Some(path);
        }
        let name = event.name.as_str(text);
        if OPENING.contains(&name)
            && let Some(path) = last
        {
            *opens.entry(path.to_owned()).or_default() += 1;
        }
        // The return value of a read or write is its byte count.
        if let Some(path) = last
            && let Ret::Int(n) = &event.ret
            && *n > 0
        {
            let entry = io.entry(path.to_owned()).or_default();
            if READERS.contains(&name) {
                entry.0 += *n as u64;
            } else if WRITERS.contains(&name) {
                entry.1 += *n as u64;
            }
        }
        if event.kind == EventKind::Exit {
            exited.insert(event.pid);
        }
        if name == "close"
            && matches!(event.ret, Ret::Int(0))
            && let Some(fd) = first_number(event.args.as_str(text))
        {
            fds.remove(&fd);
            if let Some((path, opened)) = live.remove(&(event.pid, fd)) {
                lifetimes.push((event.pid, fd, path, opened, Some(event.t_ns)));
            }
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
    // Whatever is still open has no close time.
    for ((pid, fd), (path, opened)) in live {
        lifetimes.push((pid, fd, path, opened, None));
    }
    lifetimes.sort_by(|a, b| {
        let span = |row: &(u32, i32, String, u64, Option<u64>)| row.4.unwrap_or(u64::MAX) - row.3;
        span(b)
            .cmp(&span(a))
            .then(a.0.cmp(&b.0))
            .then(a.1.cmp(&b.1))
    });
    lifetimes.truncate(50);
    let mut io: Vec<(String, u64, u64)> = io
        .into_iter()
        .map(|(path, (read, written))| (path, read, written))
        .collect();
    io.sort_by(|a, b| (b.1 + b.2).cmp(&(a.1 + a.2)).then_with(|| a.0.cmp(&b.0)));
    io.truncate(20);
    FdReport {
        table,
        exited,
        repeated,
        lifetimes,
        io,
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

/// Syscalls whose first argument is a descriptor, used when the trace has no
/// `-y` annotations to follow.
const FD_FIRST: &[&str] = &[
    "read",
    "write",
    "close",
    "pread64",
    "pwrite64",
    "readv",
    "writev",
    "fsync",
    "fdatasync",
    "lseek",
    "dup",
    "dup2",
    "dup3",
    "fcntl",
    "ioctl",
    "getdents64",
    "sendto",
    "recvfrom",
    "sendmsg",
    "recvmsg",
    "flock",
    "ftruncate",
    "fstat",
    "epoll_ctl",
];

/// The descriptor an event names first, for jumping between the uses of one
/// descriptor: the annotated one when the trace has `-y` paths, else the fd
/// argument of calls that take one, else the returned descriptor of calls
/// that open one.
pub fn event_fd(event: &Event, text: &str) -> Option<i32> {
    if let Some((fd, _)) = annotations(event.raw.as_str(text)).first() {
        return Some(*fd);
    }
    let name = event.name.as_str(text);
    if OPENING.contains(&name) {
        return match event.ret {
            Ret::Int(fd) if fd >= 0 => i32::try_from(fd).ok(),
            _ => None,
        };
    }
    if FD_FIRST.contains(&name) {
        return first_number(event.args.as_str(text));
    }
    None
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

    #[test]
    fn io_counts_follow_read_and_write_returns() {
        let text = "\
1 10:00:00.000000 openat(AT_FDCWD</tmp>, \"/a\", O_RDONLY) = 3</a> <0.000001>
1 10:00:00.000010 read(3</a>, \"x\", 10) = 4 <0.000001>
1 10:00:00.000020 write(3</a>, \"y\", 10) = 6 <0.000001>
1 10:00:00.000030 close(3</a>) = 0 <0.000001>
";
        let trace = crate::model::parse(text);
        let report = build(&trace);
        assert_eq!(report.io, vec![("/a".to_owned(), 4, 6)]);
    }

    #[test]
    fn event_fd_follows_annotations_then_the_syscall_shape() {
        let text = "\
1 10:00:00.000000 openat(AT_FDCWD</tmp>, \"/a\", O_RDONLY) = 3</a> <0.000001>
1 10:00:00.000010 read(3</a>, \"x\", 1) = 1 <0.000001>
1 10:00:00.000020 close(3</a>) = 0 <0.000001>
";
        let trace = crate::model::parse(text);
        let source = trace.text.as_str();
        let fds: Vec<Option<i32>> = trace
            .events
            .iter()
            .map(|event| event_fd(event, source))
            .collect();
        assert_eq!(fds, vec![Some(3), Some(3), Some(3)]);

        // Without -y annotations: the fd argument, or the open's return.
        let plain = crate::model::parse(
            "1 10:00:00.000000 read(4, \"x\", 1) = 1\n\
             1 10:00:00.000010 openat(AT_FDCWD, \"/b\", O_RDONLY) = 5\n\
             1 10:00:00.000020 mmap(NULL, 4096, PROT_READ, MAP_PRIVATE, 6, 0) = 0x7f00\n",
        );
        let source = plain.text.as_str();
        let fds: Vec<Option<i32>> = plain
            .events
            .iter()
            .map(|event| event_fd(event, source))
            .collect();
        assert_eq!(fds, vec![Some(4), Some(5), None]);
    }

    #[test]
    fn lifetimes_record_open_and_close() {
        let text = "\
1 10:00:00.000000 openat(AT_FDCWD</tmp>, \"/a\", O_RDONLY) = 3</a> <0.000001>
1 10:00:00.000010 read(3</a>, \"x\", 1) = 1 <0.000001>
1 10:00:00.000020 close(3</a>) = 0 <0.000001>
1 10:00:00.000030 openat(AT_FDCWD</tmp>, \"/b\", O_RDONLY) = 4</b> <0.000001>
";
        let trace = crate::model::parse(text);
        let report = build(&trace);
        let a = report
            .lifetimes
            .iter()
            .find(|row| row.2 == "/a")
            .expect("a has a lifetime");
        assert_eq!((a.0, a.1), (1, 3));
        let closed = a.4.expect("a was closed");
        assert!(closed > a.3, "closed after it was opened");
        let b = report
            .lifetimes
            .iter()
            .find(|row| row.2 == "/b")
            .expect("b is listed");
        assert!(b.4.is_none(), "b is still open");
    }
}
