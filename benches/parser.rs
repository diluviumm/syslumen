use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use syslumen::model::parse;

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
    c.bench_function("parse 100k lines", |b| {
        b.iter(|| parse(black_box(&text)))
    });

    let trace = parse(&text);
    c.bench_function("summary 100k lines", |b| b.iter(|| trace.summary()));

    let filtered = trace.events.len();
    c.bench_function("lane grouping 100k events", |b| {
        b.iter(|| {
            let mut lanes: std::collections::HashMap<u32, Vec<u32>> =
                std::collections::HashMap::new();
            for (index, event) in trace.events.iter().enumerate() {
                lanes.entry(event.pid).or_default().push(index as u32);
            }
            (black_box(filtered), lanes.len())
        })
    });
}

criterion_group!(parser, benches);
criterion_main!(parser);
