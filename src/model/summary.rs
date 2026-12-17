//! Aggregations over parsed events.

use std::collections::HashMap;

use super::event::{EventKind, Ret, Trace};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameAgg {
    pub name: String,
    pub count: usize,
    pub total_ns: u64,
    pub errors: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub syscalls: usize,
    pub errors: usize,
    pub by_name: Vec<NameAgg>,
}

impl Trace {
    pub fn summary(&self) -> Summary {
        let mut map: HashMap<&str, NameAgg> = HashMap::new();
        for event in &self.events {
            if event.kind != EventKind::Syscall {
                continue;
            }
            let name = event.name.as_str(self.text.as_str());
            let agg = map.entry(name).or_insert_with(|| NameAgg {
                name: name.to_owned(),
                ..NameAgg::default()
            });
            agg.count += 1;
            agg.total_ns += event.dur_ns.unwrap_or(0);
            if matches!(&event.ret, Ret::Errno(_)) {
                agg.errors += 1;
            }
        }

        let mut by_name: Vec<NameAgg> = map.into_values().collect();
        by_name.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
        Summary {
            syscalls: by_name.iter().map(|a| a.count).sum(),
            errors: by_name.iter().map(|a| a.errors).sum(),
            by_name,
        }
    }
}
