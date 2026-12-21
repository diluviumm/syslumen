//! The plain-word findings pass, which runs over every event when a trace is
//! opened (and after each filter change), so a quadratic slip would be felt.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use syslumen::model::{insights, parse};

fn synthetic_trace(lines: usize) -> String {
    let mut text = String::with_capacity(lines * 96);
    for i in 0..lines {
        let pid = 1000 + (i % 8);
        let sec = (i / 1000) % 60;
        let micros = i % 1_000_000;
        match i % 3 {
            0 => text.push_str(&format!(
                "{pid} 10:00:{sec:02}.{micros:06} openat(AT_FDCWD, \"/usr/lib/libc.so.6\", O_RDONLY|O_CLOEXEC) = 3 <0.000004>\n"
            )),
            1 => text.push_str(&format!(
                "{pid} 10:00:{sec:02}.{micros:06} read(3, \"\\x7fELF\\x02\\x01\\x01\\x00\", 832) = 832 <0.000002>\n"
            )),
            _ => text.push_str(&format!(
                "{pid} 10:00:{sec:02}.{micros:06} futex(0x7f00, FUTEX_WAIT_PRIVATE, 2, NULL) = -1 EAGAIN (Resource temporarily unavailable) <0.000001>\n"
            )),
        }
    }
    text
}

fn benches(c: &mut Criterion) {
    let text = synthetic_trace(100_000);
    let trace = parse(&text);

    c.bench_function("insights 100k events", |b| {
        b.iter(|| insights::build(black_box(&trace)).len())
    });
}

criterion_group!(insights_bench, benches);
criterion_main!(insights_bench);
