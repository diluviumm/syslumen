//! Plain-word findings over a parsed trace ("what stands out").

use std::collections::HashMap;

use super::event::{EventKind, Ret, Trace};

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
    let mut by_name: HashMap<&str, u64> = HashMap::new();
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
                }
                "EAGAIN" => eagain += 1,
                _ => {}
            }
        }
        match name {
            "mmap" => mmap += 1,
            "munmap" => munmap += 1,
            "clock_gettime" | "gettimeofday" => clock_kernel += 1,
            _ => {}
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
    if enoent_total >= 10 {
        let (top, count) = enoent
            .into_iter()
            .max_by_key(|&(name, count)| (count, std::cmp::Reverse(name)))
            .unwrap_or(("?", 0));
        out.push(Insight {
            kind: "enoent",
            text: format!(
                "Path probing: {enoent_total} lookups failed with ENOENT ({top} {count}x) - library or config search paths."
            ),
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
