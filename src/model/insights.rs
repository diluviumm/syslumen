//! Plain-word findings over a parsed trace ("what stands out").

use std::collections::{HashMap, HashSet};

use super::event::{EventFlags, EventKind, Ret, Trace};

/// One finding: a short kind for grouping and a sentence for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Insight {
    /// Stable kind, for grouping (and tests).
    pub kind: &'static str,
    /// The sentence shown to the user.
    pub text: String,
}

/// A short human duration: ns, us, ms or s.
fn short(ns: u64) -> String {
    let ns = ns as f64;
    if ns < 1e3 {
        format!("{ns:.0} ns")
    } else if ns < 1e6 {
        format!("{:.1} us", ns / 1e3)
    } else if ns < 1e9 {
        format!("{:.1} ms", ns / 1e6)
    } else {
        format!("{:.2} s", ns / 1e9)
    }
}

/// The most frequent entry, ties broken by the smaller name.
fn top_of<'a>(counts: &HashMap<&'a str, usize>) -> (&'a str, usize) {
    counts
        .iter()
        .max_by_key(|&(&name, &count)| (count, std::cmp::Reverse(name)))
        .map(|(&name, &count)| (name, count))
        .unwrap_or(("?", 0))
}

/// Calls that usually mean "waiting", not working.
const WAITING: &[&str] = &[
    "futex",
    "poll",
    "ppoll",
    "epoll_wait",
    "epoll_pwait",
    "select",
    "pselect6",
    "nanosleep",
    "clock_nanosleep",
];

/// A silence longer than this between two events is worth flagging.
const SILENT_GAP_NS: u64 = 100_000_000;

/// Argument markers that usually mean a credential is in the trace. The
/// finding never repeats the value, only the kind, so the warning itself is
/// safe to share.
const SECRET_MARKERS: &[(&str, &str)] = &[
    ("password=", "password"),
    ("passwd=", "password"),
    ("--password", "password"),
    ("token=", "token"),
    ("--token", "token"),
    ("secret=", "secret"),
    ("api_key=", "api key"),
    ("apikey=", "api key"),
    ("authorization: bearer", "bearer token"),
    ("private key-----", "private key"),
];

/// The waits on one futex address: how many, how long, from which threads.
#[derive(Default)]
struct FutexWait {
    count: usize,
    total_ns: u64,
    threads: HashSet<u32>,
}

/// Everyone who waited on one futex address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FutexContention {
    /// The address as strace printed it.
    pub addr: String,
    /// How many waits targeted it.
    pub waits: usize,
    /// How many distinct threads waited on it.
    pub threads: usize,
    /// Total time spent waiting on it.
    pub total_ns: u64,
}

/// Groups the futex waits by address, most contended first, at most `limit`
/// entries (addresses with a single wait are not contention).
pub fn futex_contention(trace: &Trace, limit: usize) -> Vec<FutexContention> {
    let text = trace.text.as_str();
    let mut waits: HashMap<&str, FutexWait> = HashMap::new();
    for event in &trace.events {
        if event.kind != EventKind::Syscall || event.name.as_str(text) != "futex" {
            continue;
        }
        if let Some(dur) = event.dur_ns
            && let Some(addr) = futex_addr(event.args.as_str(text))
        {
            let wait = waits.entry(addr).or_default();
            wait.count += 1;
            wait.total_ns += dur;
            wait.threads.insert(event.pid);
        }
    }
    let mut out: Vec<FutexContention> = waits
        .into_iter()
        .filter(|(_, wait)| wait.count >= 2)
        .map(|(addr, wait)| FutexContention {
            addr: addr.to_owned(),
            waits: wait.count,
            threads: wait.threads.len(),
            total_ns: wait.total_ns,
        })
        .collect();
    out.sort_by(|a, b| {
        b.total_ns
            .cmp(&a.total_ns)
            .then_with(|| a.addr.cmp(&b.addr))
    });
    out.truncate(limit);
    out
}

/// The futex address (first argument) when the args start with one; a call
/// without an address (or a bare wake) yields None.
fn futex_addr(args: &str) -> Option<&str> {
    let rest = args.strip_prefix("0x")?;
    let end = rest.find([',', ' ']).unwrap_or(rest.len());
    Some(&args[..2 + end])
}

/// True when a call usually means waiting (a lock, a poll or a sleep) rather
/// than working.
pub fn is_waiting(name: &str) -> bool {
    WAITING.contains(&name)
}

/// The first quoted string of the arguments: the path for path syscalls.
fn first_path(args: &str) -> Option<&str> {
    let start = args.find('"')? + 1;
    let rest = &args[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

/// The last component of a path (the file name).
fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Calls whose first quoted argument is a path to a file.
fn is_path_call(name: &str) -> bool {
    matches!(
        name,
        "open"
            | "openat"
            | "stat"
            | "newfstatat"
            | "statx"
            | "access"
            | "faccessat"
            | "execve"
            | "readlink"
            | "readlinkat"
    )
}

/// Builds the findings, most useful first.
pub fn build(trace: &Trace) -> Vec<Insight> {
    let text = trace.text.as_str();
    let mut enoent: HashMap<&str, usize> = HashMap::new();
    let mut enoent_total = 0usize;
    let mut eagain = 0usize;
    let mut mmap = 0usize;
    let mut munmap = 0usize;
    let mut wait_ns = 0u64;
    let mut total_ns = 0u64;
    let mut clock_kernel = 0usize;
    let mut unfinished: HashMap<&str, usize> = HashMap::new();
    let mut unfinished_total = 0usize;
    let mut denied: HashMap<&str, usize> = HashMap::new();
    let mut denied_total = 0usize;
    let mut by_name: HashMap<&str, u64> = HashMap::new();
    // Where a probed name was finally found: basename -> successful path.
    let mut found: HashMap<&str, &str> = HashMap::new();
    let mut enoent_base: HashMap<&str, usize> = HashMap::new();
    for event in &trace.events {
        if event.kind != EventKind::Syscall {
            continue;
        }
        let name = event.name.as_str(text);
        let dur = event.dur_ns.unwrap_or(0);
        total_ns += dur;
        *by_name.entry(name).or_default() += dur;
        if let Ret::Errno(span) = &event.ret {
            match span.as_str(text) {
                "ENOENT" => {
                    enoent_total += 1;
                    *enoent.entry(name).or_default() += 1;
                    if is_path_call(name)
                        && let Some(path) = first_path(event.args.as_str(text))
                    {
                        *enoent_base.entry(basename(path)).or_default() += 1;
                    }
                }
                "EAGAIN" => eagain += 1,
                "EACCES" | "EPERM" => {
                    denied_total += 1;
                    *denied.entry(name).or_default() += 1;
                }
                _ => {}
            }
        }
        // An unfinished call that was never resumed did not return.
        if event.flags.contains(EventFlags::UNFINISHED) && !event.flags.contains(EventFlags::PAIRED)
        {
            unfinished_total += 1;
            *unfinished.entry(name).or_default() += 1;
        }
        match name {
            "mmap" => mmap += 1,
            "munmap" => munmap += 1,
            "clock_gettime" | "gettimeofday" => clock_kernel += 1,
            _ => {}
        }
        // A successful path call records where a probed name lives.
        if is_path_call(name)
            && matches!(event.ret, Ret::Int(_))
            && let Some(path) = first_path(event.args.as_str(text))
            && !path.is_empty()
        {
            found.entry(basename(path)).or_insert(path);
        }
        if WAITING.contains(&name) {
            wait_ns += dur;
        }
    }

    let mut out = Vec::new();
    if total_ns > 0 && wait_ns * 2 >= total_ns {
        out.push(Insight {
            kind: "waiting",
            text: format!(
                "Most of the time is waiting, not working: {} of {} in futex/poll/sleep.",
                short(wait_ns),
                short(total_ns)
            ),
        });
    }
    if unfinished_total > 0 {
        let (top, count) = top_of(&unfinished);
        out.push(Insight {
            kind: "hang",
            text: format!(
                "{unfinished_total} calls never returned ({top} {count}x) - the trace may have caught a hang."
            ),
        });
    }
    // Long silences: a hang often shows as no syscall finishing at all.
    // Measured against the frontier (the latest end time of any call so far),
    // so a long blocking call with -T and interleaved threads are not gaps.
    // Skipped when the event times go backwards: a merged trace can jump
    // between sources.
    let mut prev_start: Option<u64> = None;
    let mut frontier: Option<u64> = None;
    let mut silent_gaps = 0usize;
    let mut longest_gap = (0u64, 0u64);
    let mut ordered = true;
    for event in &trace.events {
        if let Some(prev) = prev_start
            && event.t_ns < prev
        {
            ordered = false;
            break;
        }
        if let Some(end) = frontier {
            let gap = event.t_ns.saturating_sub(end);
            if gap >= SILENT_GAP_NS {
                silent_gaps += 1;
                if gap > longest_gap.0 {
                    longest_gap = (gap, end);
                }
            }
        }
        let end = event.t_ns + event.dur_ns.unwrap_or(0);
        frontier = Some(frontier.map_or(end, |frontier| frontier.max(end)));
        prev_start = Some(event.t_ns);
    }
    if ordered && silent_gaps > 0 {
        out.push(Insight {
            kind: "gap",
            text: format!(
                "{} silent gap(s) over 100 ms (the longest {} from {}) - no syscall finished in that window: userspace work, a blocking call without -T, or a stopped process.",
                silent_gaps,
                short(longest_gap.0),
                super::export::format_time(longest_gap.1)
            ),
        });
    }
    // Credentials in the arguments: warn before the trace is shared. The
    // values themselves are never repeated.
    let mut secrets: HashMap<&str, usize> = HashMap::new();
    for event in &trace.events {
        let args = event.args.as_str(text);
        for (marker, label) in SECRET_MARKERS {
            if super::query::contains_ci(args, marker) {
                *secrets.entry(label).or_default() += 1;
                break;
            }
        }
    }
    if !secrets.is_empty() {
        let total: usize = secrets.values().sum();
        let mut kinds: Vec<String> = secrets
            .iter()
            .map(|(label, count)| format!("{label} {count}x"))
            .collect();
        kinds.sort();
        out.push(Insight {
            kind: "secret",
            text: format!(
                "{total} argument(s) look like credentials ({}) - redact them before sharing this trace or its exports.",
                kinds.join(", ")
            ),
        });
    }
    if denied_total > 0 {
        let (top, count) = top_of(&denied);
        out.push(Insight {
            kind: "permission",
            text: format!(
                "Permission denied {denied_total} times ({top} {count}x) - check the file modes or the user the process runs as."
            ),
        });
    }
    if enoent_total >= 10 {
        let (top, count) = top_of(&enoent);
        let mut text = format!(
            "Path probing: {enoent_total} lookups failed with ENOENT ({top} {count}x) - library or config search paths."
        );
        // When one of the probed names was opened later, say where it lives.
        if let Some((base, hits)) = enoent_base
            .iter()
            .max_by_key(|&(base, &hits)| (hits, std::cmp::Reverse(base)))
            && *hits > 1
            && let Some(path) = found.get(base)
        {
            text.push_str(&format!(" {base} was found at {path}."));
        }
        out.push(Insight {
            kind: "enoent",
            text,
        });
    }
    if eagain >= 5 {
        out.push(Insight {
            kind: "eagain",
            text: format!(
                "{eagain} calls returned EAGAIN - non-blocking loops; a poll in front usually saves the retries."
            ),
        });
    }
    if mmap >= 500 {
        out.push(Insight {
            kind: "mmap",
            text: format!(
                "{mmap} mmap and {munmap} munmap calls - heavy mapping churn (many short-lived allocations)."
            ),
        });
    }
    if clock_kernel >= 100 {
        out.push(Insight {
            kind: "clock",
            text: format!(
                "{clock_kernel} clock calls reached the kernel - the vDSO is not used here, so they cost more than they look."
            ),
        });
    }
    if total_ns > 0
        && let Some((name, &dur)) = by_name
            .iter()
            .max_by_key(|&(name, dur)| (dur, std::cmp::Reverse(name)))
        && dur > 0
    {
        out.push(Insight {
            kind: "slowest",
            text: format!(
                "`{name}` takes {:.0}% of the syscall time ({}).",
                dur as f64 * 100.0 / total_ns as f64,
                short(dur)
            ),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn futex_waits_group_by_address() {
        let trace = crate::model::parse(
            "1 10:00:00.000000 futex(0x7f00, FUTEX_WAIT_PRIVATE, 1, NULL <unfinished ...>\n\
             2 10:00:00.000500 futex(0x7f00, FUTEX_WAIT_PRIVATE, 1, NULL <unfinished ...>\n\
             1 10:00:00.100000 <... futex resumed>) = 0 <0.100000>\n\
             2 10:00:00.200500 <... futex resumed>) = 0 <0.200000>\n\
             3 10:00:00.250000 futex(0x8a00, FUTEX_WAKE_PRIVATE, 1) = 0 <0.000010>\n",
        );
        let rows = futex_contention(&trace, 10);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].addr, "0x7f00");
        assert_eq!(rows[0].waits, 2);
        assert_eq!(rows[0].threads, 2);
        assert_eq!(rows[0].total_ns, 300_000_000);
        // One waiter on an address is not contention, and the limit holds.
        assert!(futex_contention(&trace, 0).is_empty());
    }

    #[test]
    fn the_enoent_chain_says_where_the_name_was_found() {
        let mut text = String::new();
        for i in 0..10 {
            text.push_str(&format!(
                "1 10:00:00.00000{i} openat(AT_FDCWD, \"/opt/lib/libfoo.so\", O_RDONLY) = -1 ENOENT (No such file or directory) <0.000010>\n"
            ));
        }
        text.push_str(
            "1 10:00:00.000100 openat(AT_FDCWD, \"/usr/lib/libfoo.so\", O_RDONLY) = 3 <0.000020>\n",
        );
        let trace = crate::model::parse(&text);
        let insight = build(&trace)
            .into_iter()
            .find(|i| i.kind == "enoent")
            .expect("enoent insight");
        assert!(
            insight
                .text
                .contains("libfoo.so was found at /usr/lib/libfoo.so"),
            "{}",
            insight.text
        );
    }

    #[test]
    fn flags_unfinished_calls_and_permission_errors() {
        let trace = crate::model::parse(
            "1 10:00:00.000000 futex(0x7f00, FUTEX_WAIT, 1, NULL <unfinished ...>\n\
             1 10:00:00.001000 openat(AT_FDCWD, \"/root/secret\", O_RDONLY) = -1 EACCES (Permission denied) <0.000010>\n",
        );
        let insights = build(&trace);
        let kinds: Vec<&str> = insights.iter().map(|i| i.kind).collect();
        assert!(kinds.contains(&"hang"), "{kinds:?}");
        assert!(kinds.contains(&"permission"), "{kinds:?}");
        let hang = insights.iter().find(|i| i.kind == "hang").unwrap();
        assert!(hang.text.contains("futex 1x"), "{}", hang.text);
    }

    #[test]
    fn flags_path_probing_and_the_slowest_call() {
        let mut text = String::new();
        for i in 0..12 {
            text.push_str(&format!(
                "1 10:00:00.00000{i} openat(AT_FDCWD, \"/opt/lib{i}\", O_RDONLY) = -1 ENOENT (No such file or directory) <0.000010>\n"
            ));
        }
        text.push_str("1 10:00:00.000100 read(3, \"x\", 1) = 1 <0.000500>\n");
        let trace = crate::model::parse(&text);
        let kinds: Vec<&str> = build(&trace).iter().map(|i| i.kind).collect();
        assert!(kinds.contains(&"enoent"), "{kinds:?}");
        assert!(kinds.contains(&"slowest"), "{kinds:?}");
    }

    #[test]
    fn flags_a_long_silence_between_events() {
        let trace = crate::model::parse(
            "1 10:00:00.000000 read(3, \"x\", 1) = 1 <0.000010>\n\
             1 10:00:02.500000 read(3, \"y\", 1) = 1 <0.000010>\n",
        );
        let insight = build(&trace)
            .into_iter()
            .find(|i| i.kind == "gap")
            .expect("gap insight");
        assert!(insight.text.contains("2.50 s"), "{}", insight.text);
        assert!(insight.text.contains("10:00:00.000"), "{}", insight.text);
    }

    #[test]
    fn a_long_call_with_a_duration_is_not_a_silent_gap() {
        let trace = crate::model::parse(
            "1 10:00:00.000000 poll([{fd=3}], 1, 2000) = 0 (Timeout) <2.000010>\n\
             1 10:00:02.000010 read(3, \"y\", 1) = 1 <0.000010>\n",
        );
        let kinds: Vec<&str> = build(&trace).iter().map(|i| i.kind).collect();
        assert!(!kinds.contains(&"gap"), "{kinds:?}");
    }

    #[test]
    fn a_gap_after_an_interleaved_thread_is_still_found() {
        // Thread 2 acts inside thread 1's 2 s call, then everyone is silent.
        let trace = crate::model::parse(
            "1 10:00:00.000000 poll([{fd=3}], 1, 2000) = 0 (Timeout) <2.000000>\n\
             2 10:00:00.500000 read(4, \"x\", 1) = 1 <0.000010>\n\
             1 10:00:03.000000 read(3, \"y\", 1) = 1 <0.000010>\n",
        );
        let insight = build(&trace)
            .into_iter()
            .find(|i| i.kind == "gap")
            .expect("gap insight");
        assert!(insight.text.contains("1.00 s"), "{}", insight.text);
    }

    #[test]
    fn flags_credentials_without_repeating_them() {
        let trace = crate::model::parse(
            "1 10:00:00.000000 execve(\"/usr/bin/mysql\", [\"mysql\", \"-u\", \"root\", \"--password=hunter2\"], 0x1) = 0 <0.000010>\n\
             1 10:00:00.000020 write(4, \"Authorization: Bearer abc123\", 30) = 30 <0.000010>\n\
             1 10:00:00.000030 read(3, \"plain\", 5) = 5 <0.000010>\n",
        );
        let insight = build(&trace)
            .into_iter()
            .find(|i| i.kind == "secret")
            .expect("secret insight");
        assert!(insight.text.contains("2 argument(s)"), "{}", insight.text);
        assert!(insight.text.contains("password 1x"), "{}", insight.text);
        assert!(insight.text.contains("bearer token 1x"), "{}", insight.text);
        assert!(!insight.text.contains("hunter2"), "{}", insight.text);
        assert!(!insight.text.contains("abc123"), "{}", insight.text);
    }

    #[test]
    fn flags_waiting_time_and_stays_quiet_on_a_tiny_trace() {
        let trace = crate::model::parse(
            "1 10:00:00.000000 futex(0x7f00, FUTEX_WAIT, 1, NULL) = 0 <0.010000>\n\
             1 10:00:00.020000 read(3, \"x\", 1) = 1 <0.001000>\n",
        );
        let insights = build(&trace);
        assert_eq!(insights[0].kind, "waiting", "{insights:?}");
        assert!(insights[0].text.contains("futex/poll/sleep"));
        let quiet = build(&crate::model::parse(""));
        assert!(quiet.is_empty(), "{quiet:?}");
        let small = build(&crate::model::parse(
            "1 10:00:00.000000 read(3, \"x\", 1) = 1 <0.000001>\n",
        ));
        assert_eq!(
            small.iter().map(|i| i.kind).collect::<Vec<_>>(),
            vec!["slowest"]
        );
    }
}
