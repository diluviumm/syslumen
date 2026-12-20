use super::*;

impl SyslumenApp {
    /// First event where the two traces differ, scanning at most 100k events.
    pub(super) fn sequence_divergence(&self) -> Option<(usize, String, String)> {
        const SCAN_LIMIT: usize = 100_000;
        let other = self.compare.as_ref()?;
        let text = self.trace.text.as_str();
        let other_text = other.text.as_str();
        let mut index = 0;
        while index < self.trace.events.len() && index < other.events.len() && index < SCAN_LIMIT {
            let a = &self.trace.events[index];
            let b = &other.events[index];
            if a.name.as_str(text) != b.name.as_str(other_text)
                || a.args.as_str(text) != b.args.as_str(other_text)
            {
                return Some((
                    index,
                    format!("{} {}", a.name.as_str(text), a.args.as_str(text)),
                    format!(
                        "{} {}",
                        b.name.as_str(other_text),
                        b.args.as_str(other_text)
                    ),
                ));
            }
            index += 1;
        }
        if self.trace.events.len() == other.events.len() || index >= SCAN_LIMIT {
            None
        } else {
            Some((
                index,
                event_signature(self.trace.events.get(index), text),
                event_signature(other.events.get(index), other_text),
            ))
        }
    }

    /// Summary comparison plus aligned sequence diff, or `None` when nothing
    /// is compared yet or the background build has not finished.
    pub(super) fn diff_data(&self) -> Option<&DiffData> {
        let key = self.diff_key()?;
        self.diff.ready(&key)
    }

    /// Starts the background build when the cached diff is stale.
    pub(super) fn prepare_diff(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.diff_key() else {
            return;
        };
        if self.diff.ready(&key).is_some() || self.diff.is_pending() {
            return;
        }
        self.diff = cache::Derived::Pending;
        let base = self.trace.clone();
        let other = self.compare.clone().expect("the key needs a comparison");
        cx.spawn(async move |this, cx| {
            let data = cx
                .background_executor()
                .spawn(async move { DiffData::compute(&base, &other) })
                .await;
            this.update(cx, |this, cx| {
                this.diff.set(key, data);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn diff_key(&self) -> Option<(u64, usize)> {
        let other = self.compare.as_ref()?;
        Some((self.trace_generation, Arc::as_ptr(other) as usize))
    }
}

impl DiffData {
    fn compute(base: &Trace, other: &Trace) -> Self {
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

#[derive(Clone, Debug, Default)]
pub(super) struct DiffRow {
    pub(super) name: String,
    pub(super) base_calls: usize,
    pub(super) other_calls: usize,
    pub(super) base_ns: u64,
    pub(super) other_ns: u64,
    pub(super) base_errors: usize,
    pub(super) other_errors: usize,
}

impl DiffRow {
    /// True when anything measured differs between the two traces.
    fn changed(&self) -> bool {
        self.base_calls != self.other_calls
            || self.base_ns != self.other_ns
            || self.base_errors != self.other_errors
    }
}

pub(super) fn event_signature(event: Option<&Event>, text: &str) -> String {
    match event {
        Some(event) => format!("{} {}", event.name.as_str(text), event.args.as_str(text)),
        None => "<end>".to_owned(),
    }
}

pub(super) fn ret_key(ret: &Ret) -> (u8, i64) {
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
pub(super) enum DiffLine {
    /// A run of identical events.
    Equal { len: usize },
    /// An event only in the open trace.
    Removed { index: usize, text: String },
    /// An event only in the comparison trace.
    Added { index: usize, text: String },
    /// A run that could not be aligned.
    Note(String),
}

/// Everything the Diff tab needs, computed once per trace pair.
pub(super) struct DiffData {
    pub rows: Vec<DiffRow>,
    pub sequence: Vec<DiffLine>,
    pub sequence_truncated: bool,
    pub compared: usize,
}

impl SyslumenApp {}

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

impl SyslumenApp {
    pub(super) fn render_diff(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tip_compare = self.tip("Choose a second trace to compare against the open one.", cx);
        let focusable = !self.modal_open();
        let compare_entity = entity.clone();
        let compare_button = move || {
            let entity = compare_entity.clone();
            activate_button(
                div()
                    .id("compare-button")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(border()))
                    .bg(rgb(panel()))
                    .text_xs()
                    .hover(|style| style.bg(rgb(palette().hover)))
                    .tooltip(Self::tooltip_builder(tip_compare.clone()))
                    .tooltip_show_delay(Self::tooltip_delay()),
                entity.clone(),
                focusable,
                move |this, cx| this.pick_compare(cx),
            )
            .child("Compare with a trace...")
        };

        if self.compare.is_none() {
            return div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .size_full()
                .text_color(rgb(muted()))
                .child(
                    div()
                        .text_lg()
                        .text_color(rgb(text()))
                        .child("Compare two traces"),
                )
                .child(
                    div()
                        .text_xs()
                        .child("Open a second trace to see per-syscall differences."),
                )
                .child(compare_button())
                .into_any_element();
        }
        let label = self
            .compare_label
            .clone()
            .unwrap_or_else(|| "comparison".into());
        let divergence = self.sequence_divergence();
        self.prepare_diff(cx);
        let Some(data) = self.diff_data() else {
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(rgb(muted()))
                .child("Computing the diff...")
                .into_any_element();
        };

        let rows = &data.rows;
        let only_changed = self.diff_only_changed;
        let filter_query = self.query.to_ascii_lowercase();
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(border()))
            .child(div().text_sm().child(format!("Diff against {label}")))
            .child(compare_button())
            .child(
                activate_button(
                    div()
                        .id("clear-compare")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(border()))
                        .text_xs()
                        .hover(|style| style.bg(rgb(palette().hover))),
                    entity.clone(),
                    focusable,
                    |this, _cx| {
                        this.compare = None;
                        this.compare_label = None;
                        this.tab = Tab::Events;
                    },
                )
                .child("clear"),
            )
            .child(
                activate_button(
                    div()
                        .id("diff-only-changed")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(if only_changed { accent() } else { border() }))
                        .text_xs()
                        .text_color(rgb(if only_changed { accent() } else { muted() }))
                        .hover(|style| style.bg(rgb(palette().hover))),
                    entity.clone(),
                    focusable,
                    |this, cx| {
                        this.diff_only_changed = !this.diff_only_changed;
                        cx.notify();
                    },
                )
                .aria_label("Show only the syscalls that differ")
                .child(if only_changed {
                    "only changed: on"
                } else {
                    "only changed"
                }),
            )
            .child(
                activate_button(
                    div()
                        .id("diff-export")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(border()))
                        .text_xs()
                        .text_color(rgb(muted()))
                        .hover(|style| style.bg(rgb(palette().hover))),
                    entity.clone(),
                    focusable,
                    |this, cx| this.export_diff(cx),
                )
                .aria_label("Export the diff as JSON")
                .child("export JSON"),
            );

        let sequence_note = match divergence {
            None => div()
                .px_3()
                .py_2()
                .text_xs()
                .text_color(rgb(accent()))
                .child("No sequence difference in the first 100k events."),
            Some((index, a, b)) => div()
                .flex()
                .flex_col()
                .gap_1()
                .px_3()
                .py_2()
                .text_xs()
                .child(format!("First sequence difference at event #{}", index + 1))
                .child(div().text_color(rgb(muted())).child(format!("this:  {a}")))
                .child(div().text_color(rgb(muted())).child(format!("other: {b}"))),
        };

        let table_header = div()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_1()
            .text_xs()
            .text_color(rgb(muted()))
            .border_b_1()
            .border_color(rgb(border()))
            .child(div().w(px(180.)).child("syscall"))
            .child(div().w(px(72.)).text_right().child("this"))
            .child(div().w(px(72.)).text_right().child("other"))
            .child(div().w(px(72.)).text_right().child("delta"))
            .child(div().w(px(96.)).text_right().child("this time"))
            .child(div().w(px(96.)).text_right().child("other time"))
            .child(div().flex_1().text_right().child("errors"));

        let table = div()
            .id("diff-table")
            .flex()
            .flex_col()
            .flex_1()
            .overflow_y_scroll()
            .children(
                rows.iter()
                    .filter(|row| filter_query.is_empty() || contains_ci(&row.name, &filter_query))
                    .filter(|row| !only_changed || row.changed())
                    .map(|row| {
                        let delta = row.base_calls as i64 - row.other_calls as i64;
                        let error_delta = row.base_errors as i64 - row.other_errors as i64;
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .px_3()
                            .py_1()
                            .text_xs()
                            .border_b_1()
                            .border_color(rgb(palette().surface))
                            .child(div().w(px(180.)).truncate().child(row.name.clone()))
                            .child(
                                div()
                                    .w(px(72.))
                                    .text_right()
                                    .child(row.base_calls.to_string()),
                            )
                            .child(
                                div()
                                    .w(px(72.))
                                    .text_right()
                                    .child(row.other_calls.to_string()),
                            )
                            .child(
                                div()
                                    .w(px(72.))
                                    .text_right()
                                    .text_color(rgb(if delta > 0 {
                                        accent()
                                    } else if delta < 0 {
                                        muted()
                                    } else {
                                        text()
                                    }))
                                    .child(format!("{delta:+}")),
                            )
                            .child(
                                div()
                                    .w(px(96.))
                                    .text_right()
                                    .child(Self::format_dur(Some(row.base_ns))),
                            )
                            .child(
                                div()
                                    .w(px(96.))
                                    .text_right()
                                    .child(Self::format_dur(Some(row.other_ns))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .text_right()
                                    .text_color(rgb(if error_delta > 0 {
                                        error_text()
                                    } else {
                                        muted()
                                    }))
                                    .child(format!("{error_delta:+}")),
                            )
                    }),
            );

        let sequence_section = div()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(rgb(border()))
            .child(
                div()
                    .px_3()
                    .py_1()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child(format!(
                        "Sequence diff: {} events aligned{}",
                        data.compared,
                        if data.sequence_truncated {
                            " (truncated)"
                        } else {
                            ""
                        }
                    )),
            )
            .child(
                div()
                    .id("sequence-diff")
                    .flex()
                    .flex_col()
                    .max_h(px(200.))
                    .overflow_y_scroll()
                    .px_3()
                    .pb_2()
                    .children(data.sequence.iter().map(|line| {
                        match line {
                            DiffLine::Equal { len } => div()
                                .text_xs()
                                .text_color(rgb(muted()))
                                .child(format!("= {len} unchanged")),
                            DiffLine::Removed { index, text } => div()
                                .text_xs()
                                .text_color(rgb(error_text()))
                                .child(format!("- #{} {text}", index + 1)),
                            DiffLine::Added { index, text } => div()
                                .text_xs()
                                .text_color(rgb(accent()))
                                .child(format!("+ #{} {text}", index + 1)),
                            DiffLine::Note(note) => div()
                                .text_xs()
                                .text_color(rgb(palette().warning))
                                .child(note.clone()),
                        }
                    })),
            );

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(sequence_note)
            .child(table_header)
            .child(table)
            .child(sequence_section)
            .into_any_element()
    }
}

impl SyslumenApp {
    /// Saves the diff (rows and aligned sequence) as JSON.
    pub(super) fn export_diff(&mut self, cx: &mut Context<Self>) {
        let Some(data) = self.diff_data() else {
            self.set_status("Nothing to export yet: open a second trace first.", cx);
            return;
        };
        let label = self
            .compare_label
            .clone()
            .unwrap_or_else(|| "comparison".into());
        let rows: Vec<serde_json::Value> = data
            .rows
            .iter()
            .map(|row| {
                serde_json::json!({
                    "name": row.name.clone(),
                    "base_calls": row.base_calls,
                    "other_calls": row.other_calls,
                    "base_ns": row.base_ns,
                    "other_ns": row.other_ns,
                    "base_errors": row.base_errors,
                    "other_errors": row.other_errors,
                })
            })
            .collect();
        let sequence: Vec<String> = data
            .sequence
            .iter()
            .map(|line| match line {
                DiffLine::Equal { len } => format!("= {len} unchanged"),
                DiffLine::Removed { index, text } => format!("- #{} {text}", index + 1),
                DiffLine::Added { index, text } => format!("+ #{} {text}", index + 1),
                DiffLine::Note(note) => note.clone(),
            })
            .collect();
        let payload = serde_json::json!({
            "against": label,
            "compared": data.compared,
            "sequence_truncated": data.sequence_truncated,
            "rows": rows,
            "sequence": sequence,
        });
        let text = serde_json::to_string_pretty(&payload).unwrap_or_default();
        self.save_json_file(
            "Export diff",
            "syslumen-diff.json",
            text,
            "Exported diff to",
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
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
