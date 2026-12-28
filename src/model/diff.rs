//! Diffing two traces: per-syscall rows and an aligned sequence diff.
//!
//! Pure data structures, so the GUI can compute them off the main thread and
//! the bench harness can measure them without a window.

use std::collections::HashMap;

use super::event::{Event, Ret, Trace};

impl DiffData {
    /// Computes the rows and the aligned sequence for a trace pair.
    pub fn compute(base: &Trace, other: &Trace) -> Self {
        let rows = diff_rows(base, other);
        let (sequence, sequence_truncated, compared) = align_traces(base, other);
        Self {
            rows,
            sequence,
            sequence_truncated,
            compared,
        }
    }
}

fn diff_rows(base: &Trace, other: &Trace) -> Vec<DiffRow> {
    let base_summary = base.summary();
    let other_summary = other.summary();
    let mut map: HashMap<&str, DiffRow> = HashMap::new();
    for agg in &base_summary.by_name {
        let row = map.entry(agg.name.as_str()).or_insert_with(|| DiffRow {
            name: agg.name.clone(),
            ..DiffRow::default()
        });
        row.base_calls = agg.count;
        row.base_ns = agg.total_ns;
        row.base_errors = agg.errors;
    }
    for agg in &other_summary.by_name {
        let row = map.entry(agg.name.as_str()).or_insert_with(|| DiffRow {
            name: agg.name.clone(),
            ..DiffRow::default()
        });
        row.other_calls = agg.count;
        row.other_ns = agg.total_ns;
        row.other_errors = agg.errors;
    }
    let mut rows: Vec<DiffRow> = map.into_values().collect();
    rows.sort_by(|a, b| {
        let a_delta = (a.base_calls as i64 - a.other_calls as i64).unsigned_abs();
        let b_delta = (b.base_calls as i64 - b.other_calls as i64).unsigned_abs();
        b_delta.cmp(&a_delta).then_with(|| a.name.cmp(&b.name))
    });
    rows
}

/// One syscall's counters in each trace.
#[derive(Clone, Debug, Default)]
pub struct DiffRow {
    /// The syscall name.
    pub name: String,
    /// Calls in the open trace.
    pub base_calls: usize,
    /// Calls in the comparison trace.
    pub other_calls: usize,
    /// Total time in the open trace, in nanoseconds.
    pub base_ns: u64,
    /// Total time in the comparison trace, in nanoseconds.
    pub other_ns: u64,
    /// Errors in the open trace.
    pub base_errors: usize,
    /// Errors in the comparison trace.
    pub other_errors: usize,
}

impl DiffRow {
    /// True when anything measured differs between the two traces.
    pub fn changed(&self) -> bool {
        self.base_calls != self.other_calls
            || self.base_ns != self.other_ns
            || self.base_errors != self.other_errors
    }
}

/// A syscall's name and arguments, for aligning two traces; `<end>` for None.
pub fn event_signature(event: Option<&Event>, text: &str) -> String {
    match event {
        Some(event) => format!("{} {}", event.name.as_str(text), event.args.as_str(text)),
        None => "<end>".to_owned(),
    }
}

/// A total order over return values: numeric first, then errno, then unknown.
pub fn ret_key(ret: &Ret) -> (u8, i64) {
    match ret {
        Ret::Int(value) => (0, *value),
        Ret::Errno(_) => (1, 0),
        Ret::Unknown => (2, 0),
    }
}

/// How many events of each trace the sequence diff looks at.
const MAX_COMPARE_EVENTS: usize = 100_000;
/// Maximum edit distance before the alignment gives up.
const MAX_EDIT_DISTANCE: usize = 256;
/// Maximum rendered diff lines kept.
const MAX_DIFF_LINES: usize = 500;

/// One line of the aligned sequence diff.
pub enum DiffLine {
    /// A run of identical events.
    Equal {
        /// How many events matched.
        len: usize,
    },
    /// An event only in the open trace.
    Removed {
        /// Index of the event in the open trace.
        index: usize,
        /// A short rendering of the event.
        text: String,
    },
    /// An event only in the comparison trace.
    Added {
        /// Index of the event in the comparison trace.
        index: usize,
        /// A short rendering of the event.
        text: String,
    },
    /// A run that could not be aligned.
    Note(String),
}

/// Everything the Diff tab needs, computed once per trace pair.
pub struct DiffData {
    /// Per-syscall counters, most divergent first.
    pub rows: Vec<DiffRow>,
    /// The aligned sequence of differing events.
    pub sequence: Vec<DiffLine>,
    /// True when the sequence stopped at a limit.
    pub sequence_truncated: bool,
    /// How many events of each trace the sequence looked at.
    pub compared: usize,
}

impl DiffData {
    /// Start indexes of the changed blocks in the aligned sequence: each run
    /// of removed/added lines begins one hunk.
    pub fn hunk_starts(&self) -> Vec<usize> {
        let mut starts = Vec::new();
        let mut in_hunk = false;
        for (index, line) in self.sequence.iter().enumerate() {
            let changed = matches!(line, DiffLine::Removed { .. } | DiffLine::Added { .. });
            if changed && !in_hunk {
                starts.push(index);
            }
            in_hunk = changed;
        }
        starts
    }
}

fn align_traces(base: &Trace, other: &Trace) -> (Vec<DiffLine>, bool, usize) {
    let limit = MAX_COMPARE_EVENTS
        .min(base.events.len())
        .min(other.events.len());
    let text = base.text.as_str();
    let other_text = other.text.as_str();
    let a: Vec<String> = base.events[..limit]
        .iter()
        .map(|event| event_signature(Some(event), text))
        .collect();
    let b: Vec<String> = other.events[..limit]
        .iter()
        .map(|event| event_signature(Some(event), other_text))
        .collect();
    let (lines, alignment_truncated) = align(&a, &b, MAX_EDIT_DISTANCE);
    let truncated = alignment_truncated || limit < base.events.len() || limit < other.events.len();
    (lines, truncated, limit)
}

fn describe(signature: &str) -> String {
    signature.chars().take(140).collect()
}

/// Bounded Myers diff: common prefix and suffix are trimmed first, and the
/// middle is aligned only while the edit distance stays under `max_d`.
fn align(a: &[String], b: &[String], max_d: usize) -> (Vec<DiffLine>, bool) {
    let mut prefix = 0;
    while prefix < a.len() && prefix < b.len() && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < a.len() - prefix
        && suffix < b.len() - prefix
        && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let middle_a = &a[prefix..a.len() - suffix];
    let middle_b = &b[prefix..b.len() - suffix];

    let mut lines = Vec::new();
    if prefix > 0 {
        lines.push(DiffLine::Equal { len: prefix });
    }
    let mut truncated = false;
    match myers(middle_a, middle_b, max_d) {
        Some(ops) => {
            for op in ops {
                match op {
                    Op::Equal(len) => match lines.last_mut() {
                        Some(DiffLine::Equal { len: last }) => *last += len,
                        _ => lines.push(DiffLine::Equal { len }),
                    },
                    Op::Remove(index) => lines.push(DiffLine::Removed {
                        index: prefix + index,
                        text: describe(&middle_a[index]),
                    }),
                    Op::Insert(index) => lines.push(DiffLine::Added {
                        index: prefix + index,
                        text: describe(&middle_b[index]),
                    }),
                }
            }
        }
        None => {
            truncated = true;
            lines.push(DiffLine::Note(format!(
                "too different to align (edit distance above {max_d}): {} events here, {} there",
                middle_a.len(),
                middle_b.len()
            )));
        }
    }
    if suffix > 0 {
        lines.push(DiffLine::Equal { len: suffix });
    }
    if lines.len() > MAX_DIFF_LINES {
        lines.truncate(MAX_DIFF_LINES);
        truncated = true;
    }
    (lines, truncated)
}

/// A shortest edit script, in order.
enum Op {
    Equal(usize),
    Remove(usize),
    Insert(usize),
}

fn myers(a: &[String], b: &[String], max_d: usize) -> Option<Vec<Op>> {
    let n = a.len() as isize;
    let m = b.len() as isize;
    let cap = max_d.min((n + m) as usize);
    let offset = cap as isize + 1;
    let mut v = vec![0isize; 2 * cap + 3];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    for d in 0..=cap as isize {
        trace.push(v.clone());
        let mut k = -d;
        while k <= d {
            let index = (k + offset) as usize;
            let mut x = if k == -d || (k != d && v[index - 1] < v[index + 1]) {
                v[index + 1]
            } else {
                v[index - 1] + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[index] = x;
            if x >= n && y >= m {
                return Some(backtrack(&trace, n, m, d, offset));
            }
            k += 2;
        }
    }
    None
}

fn backtrack(trace: &[Vec<isize>], n: isize, m: isize, last_d: isize, offset: isize) -> Vec<Op> {
    let mut x = n;
    let mut y = m;
    let mut ops = Vec::new();
    let mut d = last_d;
    while d >= 0 {
        let v = &trace[d as usize];
        let k = x - y;
        let index = (k + offset) as usize;
        let previous_k = if k == -d || (k != d && v[index - 1] < v[index + 1]) {
            k + 1
        } else {
            k - 1
        };
        let previous_x = v[(previous_k + offset) as usize];
        let previous_y = previous_x - previous_k;
        while x > previous_x && y > previous_y {
            x -= 1;
            y -= 1;
            match ops.last_mut() {
                Some(Op::Equal(count)) => *count += 1,
                _ => ops.push(Op::Equal(1)),
            }
        }
        if d > 0 {
            if x == previous_x {
                ops.push(Op::Insert((y - 1) as usize));
                y -= 1;
            } else {
                ops.push(Op::Remove((x - 1) as usize));
                x -= 1;
            }
        }
        d -= 1;
    }
    ops.reverse();
    ops
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn hunks_start_at_each_changed_run() {
        let data = DiffData {
            rows: Vec::new(),
            sequence: vec![
                DiffLine::Equal { len: 3 },
                DiffLine::Removed {
                    index: 0,
                    text: "a".to_owned(),
                },
                DiffLine::Added {
                    index: 0,
                    text: "b".to_owned(),
                },
                DiffLine::Equal { len: 1 },
                DiffLine::Note("...".to_owned()),
                DiffLine::Added {
                    index: 1,
                    text: "c".to_owned(),
                },
            ],
            sequence_truncated: false,
            compared: 6,
        };
        assert_eq!(data.hunk_starts(), vec![1, 5]);
    }

    #[test]
    fn only_rows_that_differ_count_as_changed() {
        let same = DiffRow {
            name: "openat".to_owned(),
            base_calls: 2,
            other_calls: 2,
            base_ns: 5,
            other_ns: 5,
            base_errors: 0,
            other_errors: 0,
        };
        assert!(!same.changed());
        let mut slower = same.clone();
        slower.other_ns = 6;
        assert!(slower.changed());
        let mut errors = same.clone();
        errors.base_errors = 1;
        assert!(errors.changed());
    }

    #[test]
    fn myers_edit_script_is_a_valid_alignment() {
        let a = strings(&["a", "b", "c", "d"]);
        let b = strings(&["a", "c", "d", "e"]);
        let ops = myers(&a, &b, 16).unwrap();
        let (mut ai, mut bi) = (0usize, 0usize);
        let (mut base, mut other) = (Vec::new(), Vec::new());
        for op in ops {
            match op {
                Op::Equal(run) => {
                    for _ in 0..run {
                        assert_eq!(a[ai], b[bi]);
                        base.push(ai);
                        other.push(bi);
                        ai += 1;
                        bi += 1;
                    }
                }
                Op::Remove(index) => {
                    assert_eq!(index, ai);
                    base.push(index);
                    ai += 1;
                }
                Op::Insert(index) => {
                    assert_eq!(index, bi);
                    other.push(index);
                    bi += 1;
                }
            }
        }
        assert_eq!(base, (0..a.len()).collect::<Vec<_>>());
        assert_eq!(other, (0..b.len()).collect::<Vec<_>>());
    }

    #[test]
    fn align_trims_equal_ends() {
        let a = strings(&["same", "x", "y", "tail"]);
        let b = strings(&["same", "z", "tail"]);
        let (lines, truncated) = align(&a, &b, 16);
        assert!(!truncated);
        assert!(matches!(lines.first(), Some(DiffLine::Equal { len: 1 })));
        assert!(matches!(lines.last(), Some(DiffLine::Equal { len: 1 })));
    }

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
    }

    fn random_sequence(rng: &mut Rng, alphabet: &[&str], max_len: usize) -> Vec<String> {
        let len = (rng.next() as usize) % max_len + 1;
        (0..len)
            .map(|_| alphabet[(rng.next() as usize) % alphabet.len()].to_owned())
            .collect()
    }

    fn lcs_length(a: &[String], b: &[String]) -> usize {
        let mut table = vec![vec![0usize; b.len() + 1]; a.len() + 1];
        for i in 1..=a.len() {
            for j in 1..=b.len() {
                table[i][j] = if a[i - 1] == b[j - 1] {
                    table[i - 1][j - 1] + 1
                } else {
                    table[i - 1][j].max(table[i][j - 1])
                };
            }
        }
        table[a.len()][b.len()]
    }

    #[test]
    #[cfg_attr(miri, ignore = "200 Myers runs; throughput, not UB")]
    fn random_alignments_are_valid_and_shortest() {
        let alphabet = ["a", "b", "c", "d"];
        let mut rng = Rng(0xdead_beef);
        for _ in 0..200 {
            let a = random_sequence(&mut rng, &alphabet, 18);
            let b = random_sequence(&mut rng, &alphabet, 18);
            let ops = myers(&a, &b, 64).unwrap();
            let (mut ai, mut bi) = (0usize, 0usize);
            let (mut base, mut other) = (Vec::new(), Vec::new());
            let mut edits = 0usize;
            for op in ops {
                match op {
                    Op::Equal(run) => {
                        for _ in 0..run {
                            assert_eq!(a[ai], b[bi]);
                            base.push(ai);
                            other.push(bi);
                            ai += 1;
                            bi += 1;
                        }
                    }
                    Op::Remove(index) => {
                        assert_eq!(index, ai);
                        base.push(index);
                        ai += 1;
                        edits += 1;
                    }
                    Op::Insert(index) => {
                        assert_eq!(index, bi);
                        other.push(index);
                        bi += 1;
                        edits += 1;
                    }
                }
            }
            assert_eq!(base, (0..a.len()).collect::<Vec<_>>());
            assert_eq!(other, (0..b.len()).collect::<Vec<_>>());
            assert_eq!(edits, a.len() + b.len() - 2 * lcs_length(&a, &b));
        }
    }

    #[test]
    fn align_gives_up_when_too_different() {
        let a: Vec<String> = (0..50).map(|i| i.to_string()).collect();
        let b: Vec<String> = (100..150).map(|i| i.to_string()).collect();
        let (lines, truncated) = align(&a, &b, 4);
        assert!(truncated);
        assert!(lines.iter().any(|line| matches!(line, DiffLine::Note(_))));
    }
}
