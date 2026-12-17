use syslumen::model::parse;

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

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[(self.next() as usize) % items.len()]
    }
}

#[test]
fn never_panics_on_line_soup() {
    let alphabet = [
        "openat",
        "(",
        ")",
        " = ",
        "3",
        "-1 ENOENT",
        "<0.000004>",
        " ",
        "[pid 12] ",
        "10:00:00.000000 ",
        "<unfinished ...>",
        "<... read resumed>",
        "\n",
        "\"",
        "AT_FDCWD",
        "+++ exited with 0 +++",
        "--- SIGCHLD ---",
        "futex",
        "0x7f00",
    ];
    let mut rng = Rng(0x1234_5678_9abc_def0);
    for _ in 0..300 {
        let mut text = String::new();
        for _ in 0..(rng.next() % 40 + 1) {
            text.push_str(rng.pick(&alphabet));
        }
        let trace = parse(&text);
        assert_eq!(
            trace.stats.lines,
            trace.stats.parsed + trace.stats.unparsed,
            "text: {text:?}"
        );
    }
}

#[test]
fn pairs_many_unfinished_calls() {
    let mut rng = Rng(42);
    let mut text = String::new();
    let mut expected = 0;
    for i in 0..500 {
        let pid = 100 + (rng.next() % 7);
        let name = ["read", "futex", "poll"][(rng.next() as usize) % 3];
        text.push_str(&format!(
            "{pid} 10:00:{:02}.{:06} {name}(0x{:x}, <unfinished ...>\n",
            i % 60,
            i * 13 % 1_000_000,
            rng.next() % 4096
        ));
        text.push_str(&format!(
            "{pid} 10:00:{:02}.{:06} <... {name} resumed>) = 0 <0.000010>\n",
            i % 60,
            (i * 13 + 5) % 1_000_000
        ));
        expected += 1;
    }

    let trace = parse(&text);
    assert_eq!(trace.stats.unfinished, expected);
    assert_eq!(trace.stats.paired, expected);
    assert_eq!(trace.stats.unmatched_resumed, 0);
    assert_eq!(trace.stats.open_at_end, 0);
    assert_eq!(trace.events.len(), expected);
}
