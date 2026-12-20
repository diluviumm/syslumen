use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use syslumen::model::{diff::DiffData, parse};

fn lines(count: usize) -> Vec<String> {
    (0..count)
        .map(|i| {
            let pid = 1000 + (i % 8);
            format!(
                "{pid} 10:00:00.{:06} read(3, \"x\", 1) = 1 <0.000002>\n",
                i % 1_000_000
            )
        })
        .collect()
}

fn benches(c: &mut Criterion) {
    // Two nearly equal traces: the alignment does real work instead of
    // giving up on the first divergence.
    let base_lines = lines(20_000);
    let mut other_lines = base_lines.clone();
    other_lines.remove(15_000);
    other_lines.remove(5_000);
    other_lines.insert(
        10_000,
        "1 10:00:00.999999 write(1, \"y\", 1) = 1 <0.000001>\n".to_owned(),
    );
    let base = parse(&base_lines.concat());
    let other = parse(&other_lines.concat());

    c.bench_function("diff 20k events", |b| {
        b.iter(|| DiffData::compute(black_box(&base), black_box(&other)))
    });
}

criterion_group!(diff, benches);
criterion_main!(diff);
