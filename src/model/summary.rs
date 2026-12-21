//! Aggregations over parsed events.

use std::collections::{BTreeMap, HashMap};

use super::event::{Event, EventKind, Ret, Trace};

/// Buckets of a log2 duration histogram; 48 covers every practical trace.
const HISTOGRAM_BUCKETS: usize = 48;

/// Aggregated calls of one syscall.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameAgg {
    /// The syscall name.
    pub name: String,
    /// How many calls were seen.
    pub count: usize,
    /// Sum of their durations.
    pub total_ns: u64,
    /// How many of them failed.
    pub errors: usize,
    /// Log2 histogram of durations, for approximate percentiles.
    histogram: [u32; HISTOGRAM_BUCKETS],
}

impl Default for NameAgg {
    fn default() -> Self {
        Self {
            name: String::new(),
            count: 0,
            total_ns: 0,
            errors: 0,
            histogram: [0; HISTOGRAM_BUCKETS],
        }
    }
}

impl NameAgg {
    /// An empty aggregate for `name`.
    pub fn new(name: String) -> Self {
        Self {
            name,
            ..Self::default()
        }
    }

    /// Adds one call to the aggregate.
    pub fn record(&mut self, duration_ns: u64, failed: bool) {
        self.count += 1;
        self.total_ns = self.total_ns.saturating_add(duration_ns);
        if failed {
            self.errors += 1;
        }
        let bucket = if duration_ns == 0 {
            0
        } else {
            ((64 - duration_ns.leading_zeros()) as usize).min(HISTOGRAM_BUCKETS - 1)
        };
        self.histogram[bucket] += 1;
    }

    /// The log2 duration histogram (one counter per bucket), for drawing.
    pub fn histogram(&self) -> &[u32] {
        &self.histogram
    }

    /// Approximate latency percentile in nanoseconds (lower bound of the
    /// bucket where the cumulative count reaches `fraction`).
    pub fn percentile(&self, fraction: f64) -> u64 {
        if self.count == 0 {
            return 0;
        }
        let target = ((self.count as f64) * fraction).ceil().max(1.0) as usize;
        let mut seen = 0usize;
        for (bucket, &count) in self.histogram.iter().enumerate() {
            seen += count as usize;
            if seen >= target {
                return if bucket == 0 { 0 } else { 1u64 << (bucket - 1) };
            }
        }
        0
    }
}

/// The whole-trace summary.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Distinct syscalls seen.
    pub syscalls: usize,
    /// Calls that returned an error.
    pub errors: usize,
    /// One aggregate per syscall, busiest first.
    pub by_name: Vec<NameAgg>,
    /// Latest self-chosen name per thread (`prctl(PR_SET_NAME, ...)`).
    pub thread_names: BTreeMap<u32, String>,
}

impl Summary {
    /// Records a thread's self-chosen name from one event; the last name
    /// wins, like in the kernel. Used while building or extending the
    /// summary.
    pub fn record_thread_name(&mut self, event: &Event, text: &str) {
        if event.name.as_str(text) != "prctl" {
            return;
        }
        let Some(rest) = event.args.as_str(text).strip_prefix("PR_SET_NAME") else {
            return;
        };
        let Some(start) = rest.find('"') else {
            return;
        };
        let Some(end) = rest[start + 1..].find('"') else {
            return;
        };
        let name = &rest[start + 1..start + 1 + end];
        if !name.is_empty() {
            self.thread_names.insert(event.pid, name.to_owned());
        }
    }
}

/// One row of a `strace -c` table found in the trace text.
#[derive(Clone, Debug, PartialEq)]
pub struct StraceCRow {
    /// Syscall name.
    pub name: String,
    /// Calls strace counted.
    pub calls: u64,
    /// Calls strace counted as errors.
    pub errors: u64,
    /// Seconds strace measured.
    pub seconds: f64,
}

/// Parses the `-c` table when the text contains one (strace `-c`/`-C` output
/// saved together with the trace). None when there is no table.
pub fn parse_strace_c(text: &str) -> Option<Vec<StraceCRow>> {
    let mut rows = Vec::new();
    let mut in_table = false;
    for line in text.lines() {
        let line = line.trim();
        if !in_table {
            if line.starts_with("% time") && line.contains("syscall") {
                in_table = true;
            }
            continue;
        }
        if line.is_empty() || line.starts_with("---") {
            if !rows.is_empty() {
                break;
            }
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.first() == Some(&"total") || parts.last() == Some(&"total") {
            break;
        }
        // percent seconds usecs/call calls [errors] syscall
        if parts.len() < 5 {
            continue;
        }
        let Ok(calls) = parts[3].parse::<u64>() else {
            continue;
        };
        // strace leaves the errors column blank when nothing failed.
        let (errors, name) = if parts.len() >= 6 {
            (parts[4].parse::<u64>().unwrap_or(0), parts[5])
        } else {
            (0, parts[4])
        };
        rows.push(StraceCRow {
            name: name.to_owned(),
            calls,
            errors,
            seconds: parts[1].parse::<f64>().unwrap_or(0.0),
        });
    }
    if rows.is_empty() { None } else { Some(rows) }
}

impl Trace {
    /// Counts, total time and an error tally per syscall.
    pub fn summary(&self) -> Summary {
        let mut map: HashMap<&str, NameAgg> = HashMap::new();
        let mut summary = Summary {
            syscalls: 0,
            errors: 0,
            by_name: Vec::new(),
            thread_names: BTreeMap::new(),
        };
        for event in &self.events {
            if event.kind != EventKind::Syscall {
                continue;
            }
            summary.record_thread_name(event, self.text.as_str());
            let name = event.name.as_str(self.text.as_str());
            let agg = map
                .entry(name)
                .or_insert_with(|| NameAgg::new(name.to_owned()));
            agg.record(
                event.dur_ns.unwrap_or(0),
                matches!(&event.ret, Ret::Errno(_)),
            );
        }

        let mut by_name: Vec<NameAgg> = map.into_values().collect();
        by_name.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
        Summary {
            syscalls: by_name.iter().map(|a| a.count).sum(),
            errors: by_name.iter().map(|a| a.errors).sum(),
            by_name,
            ..summary
        }
    }
}

impl Summary {
    /// The syscalls whose call count differs from a `strace -c` table found
    /// in the same text: (name, strace calls, calls here). Empty when the two
    /// agree.
    pub fn strace_c_mismatches(&self, rows: &[StraceCRow]) -> Vec<(String, u64, u64)> {
        let mut ours: HashMap<&str, u64> = self
            .by_name
            .iter()
            .map(|agg| (agg.name.as_str(), agg.count as u64))
            .collect();
        let mut out = Vec::new();
        for row in rows {
            let mine = ours.remove(row.name.as_str()).unwrap_or(0);
            if mine != row.calls {
                out.push((row.name.clone(), row.calls, mine));
            }
        }
        for (name, calls) in ours {
            if calls > 0 {
                out.push((name.to_owned(), 0, calls));
            }
        }
        out.sort();
        out
    }

    /// One line comparing this summary with a `strace -c` table found in the
    /// same trace: a plain agreement line, or the first disagreements.
    pub fn strace_c_note(&self, rows: &[StraceCRow]) -> String {
        let mismatches = self.strace_c_mismatches(rows);
        if mismatches.is_empty() {
            return format!(
                "The strace -c table in this trace matches the computed counts for {} syscalls.",
                rows.len()
            );
        }
        let mut shown: Vec<String> = mismatches
            .iter()
            .take(4)
            .map(|(name, theirs, ours)| format!("{name}: strace {theirs}, here {ours}"))
            .collect();
        if mismatches.len() > 4 {
            shown.push(format!("+{} more", mismatches.len() - 4));
        }
        format!(
            "The strace -c table in this trace disagrees with the computed counts: {}.",
            shown.join("; ")
        )
    }

    /// The table `strace -c` prints, so the two summaries can be compared
    /// side by side (or diffed).
    pub fn as_strace_c(&self) -> String {
        let total_ns: u64 = self.by_name.iter().map(|a| a.total_ns).sum();
        let total_calls: usize = self.by_name.iter().map(|a| a.count).sum();
        let total_errors: usize = self.by_name.iter().map(|a| a.errors).sum();
        let mut rows: Vec<&NameAgg> = self.by_name.iter().collect();
        rows.sort_by(|a, b| {
            b.total_ns
                .cmp(&a.total_ns)
                .then_with(|| b.count.cmp(&a.count))
                .then_with(|| a.name.cmp(&b.name))
        });
        // strace leaves the errors column blank when a call never failed.
        let errors = |errors: usize| {
            if errors > 0 {
                errors.to_string()
            } else {
                String::new()
            }
        };
        let mut out = String::from(
            "% time     seconds  usecs/call     calls    errors syscall\n\
             ------ ----------- ----------- --------- --------- ----------------\n",
        );
        for agg in &rows {
            let percent = if total_ns > 0 {
                agg.total_ns as f64 * 100.0 / total_ns as f64
            } else {
                0.0
            };
            let seconds = agg.total_ns as f64 / 1e9;
            let usecs = if agg.count > 0 {
                (agg.total_ns as f64 / agg.count as f64 / 1000.0).round() as u64
            } else {
                0
            };
            out.push_str(&format!(
                "{percent:6.2} {seconds:11.6} {usecs:11} {:9} {:>9} {}\n",
                agg.count,
                errors(agg.errors),
                agg.name
            ));
        }
        out.push_str("------ ----------- ----------- --------- --------- ----------------\n");
        let percent = if total_ns > 0 { 100.0 } else { 0.0 };
        let seconds = total_ns as f64 / 1e9;
        out.push_str(&format!(
            "{percent:6.2} {seconds:11.6} {:11} {total_calls:9} {:>9} total\n",
            "",
            errors(total_errors)
        ));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{NameAgg, StraceCRow, parse_strace_c};

    #[test]
    fn thread_names_come_from_prctl() {
        let trace = crate::model::parse(
            "1 10:00:00.000000 prctl(PR_SET_NAME, \"main\") = 0\n\
             2 10:00:00.000010 prctl(PR_SET_NAME, \"worker\") = 0\n\
             1 10:00:00.000020 prctl(PR_SET_NAME, \"renamed\") = 0\n\
             1 10:00:00.000030 prctl(PR_GET_NAME, 0x7ffd) = 0\n",
        );
        let names = trace.summary().thread_names;
        assert_eq!(names.get(&1).map(String::as_str), Some("renamed"));
        assert_eq!(names.get(&2).map(String::as_str), Some("worker"));
    }

    #[test]
    fn the_strace_c_table_matches_strace_columns() {
        let trace = crate::model::parse(
            "1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000010>\n\
             2 10:00:00.000100 openat(AT_FDCWD, \"/b\", O_RDONLY) = -1 ENOENT (No such file or directory) <0.000020>\n\
             3 10:00:00.000200 read(3, \"x\", 1) = 1 <0.000030>\n",
        );
        let table = trace.summary().as_strace_c();
        let lines: Vec<&str> = table.lines().collect();
        assert_eq!(lines.len(), 6, "header, rule, 2 rows, rule, total");
        assert_eq!(
            lines[0],
            "% time     seconds  usecs/call     calls    errors syscall"
        );
        // The busiest-by-time first: openat (2 calls, 30 us, 1 error), read (30 us).
        assert_eq!(
            lines[2].split_whitespace().collect::<Vec<_>>(),
            ["50.00", "0.000030", "15", "2", "1", "openat"]
        );
        // strace's fixed columns: % time 6, seconds 11, usecs/call 11.
        assert_eq!(&lines[2][..6], " 50.00");
        assert_eq!(&lines[2][7..18], "   0.000030");
        assert_eq!(
            lines[3].split_whitespace().collect::<Vec<_>>(),
            ["50.00", "0.000030", "30", "1", "read"]
        );
        assert_eq!(
            lines[5].split_whitespace().collect::<Vec<_>>(),
            ["100.00", "0.000060", "3", "1", "total"]
        );
    }

    #[test]
    fn embedded_strace_c_table_is_parsed_and_compared() {
        let text = "1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000010>\n\
                    1 10:00:00.000100 read(3, \"x\", 1) = 1 <0.000030>\n\
                    % time     seconds  usecs/call     calls    errors syscall\n\
                    ------ ----------- ----------- --------- --------- ----------------\n\
                     62.50    0.000030          15         2           read\n\
                     37.50    0.000010          10         1         2 openat\n\
                    ------ ----------- ----------- --------- --------- ----------------\n\
                    100.00    0.000040                     3         2 total\n";
        let trace = crate::model::parse(text);
        let rows = parse_strace_c(text).expect("table found");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "read");
        assert_eq!(rows[1].errors, 2);
        assert_eq!(rows[1].seconds, 0.000010);
        // strace counted read twice; this parser saw it once.
        assert_eq!(
            trace.summary().strace_c_mismatches(&rows),
            vec![("read".to_owned(), 2, 1)]
        );
        let note = trace.summary().strace_c_note(&rows);
        assert!(note.contains("read: strace 2, here 1"), "{note}");
        let agreeing = vec![
            StraceCRow {
                name: "read".to_owned(),
                calls: 1,
                errors: 0,
                seconds: 0.000030,
            },
            StraceCRow {
                name: "openat".to_owned(),
                calls: 1,
                errors: 0,
                seconds: 0.000010,
            },
        ];
        let note = trace.summary().strace_c_note(&agreeing);
        assert!(note.contains("matches the computed counts"), "{note}");
        assert!(parse_strace_c("1 10:00:00.000000 read(3, \"x\", 1) = 1\n").is_none());
    }

    #[test]
    fn percentiles_come_from_the_histogram() {
        let mut agg = NameAgg::new("read".to_owned());
        for duration in 1..=1000u64 {
            agg.record(duration, duration.is_multiple_of(10));
        }
        assert_eq!(agg.count, 1000);
        assert_eq!(agg.errors, 100);
        // Buckets: [1], [2,3], [4,7], ... so the lower bound is exact.
        assert_eq!(agg.percentile(0.5), 256);
        assert_eq!(agg.percentile(0.95), 512);
        assert_eq!(agg.percentile(0.99), 512);
        assert_eq!(NameAgg::default().percentile(0.5), 0);

        // An absurd duration must be clamped, not index past the histogram.
        let mut huge = NameAgg::new("huge".to_owned());
        huge.record(u64::MAX, false);
        assert_eq!(huge.count, 1);
        assert!(huge.percentile(0.5) > 0);
    }

    #[test]
    fn the_histogram_counts_every_call() {
        let mut agg = NameAgg::new("read".to_owned());
        agg.record(10, false);
        agg.record(10, true);
        agg.record(1_000_000, false);
        let total: u32 = agg.histogram().iter().sum();
        assert_eq!(total as usize, agg.count, "every call lands in one bucket");
    }
}
