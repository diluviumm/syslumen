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

    pub(super) fn diff_rows(&self) -> Option<Vec<DiffRow>> {
        let other = self.compare.as_ref()?;
        let other_summary = other.summary();
        let mut map: HashMap<&str, DiffRow> = HashMap::new();
        for agg in &self.summary.by_name {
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
        Some(rows)
    }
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
