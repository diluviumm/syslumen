//! Aggregations over parsed events.

use std::collections::HashMap;

use super::event::{EventKind, Ret, Trace};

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
}

impl Trace {
    /// Counts, total time and an error tally per syscall.
    pub fn summary(&self) -> Summary {
        let mut map: HashMap<&str, NameAgg> = HashMap::new();
        for event in &self.events {
            if event.kind != EventKind::Syscall {
                continue;
            }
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::NameAgg;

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
