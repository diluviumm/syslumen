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
fn a_date_prefix_never_changes_the_timestamp() {
    let mut rng = Rng(7);
    for _ in 0..200 {
        let h = rng.next() % 24;
        let m = rng.next() % 60;
        let s = rng.next() % 60;
        let us = rng.next() % 1_000_000;
        let time = format!("{h:02}:{m:02}:{s:02}.{us:06}");
        let line = |prefix: &str, pid: &str| {
            parse(&format!("{pid}{prefix}{time} read(3, \"x\", 1) = 1\n"))
        };
        let plain = line("", "1 ");
        let dated = line("2026-12-21 ", "1 ");
        let bare = line("2026-12-21 ", "");
        assert_eq!(plain.events.len(), 1);
        assert_eq!(dated.events.len(), 1);
        assert_eq!(bare.events.len(), 1, "a bare date-prefixed line parses");
        assert_eq!(plain.events[0].t_ns, dated.events[0].t_ns);
        assert_eq!(plain.events[0].t_ns, bare.events[0].t_ns);
        assert_eq!(dated.events[0].pid, 1, "the pid before the date still wins");
    }
}

fn assert_spans_are_valid(trace: &syslumen::model::Trace) {
    let text = trace.text.as_str();
    for line in &trace.unparsed_lines {
        let start = line.raw.start as usize;
        let end = start + line.raw.len as usize;
        assert!(
            end <= text.len(),
            "unparsed span {start}..{end} beyond {}",
            text.len()
        );
        assert!(
            text.is_char_boundary(start) && text.is_char_boundary(end),
            "unparsed span {start}..{end} splits a character"
        );
    }
    for event in &trace.events {
        for span in [event.raw, event.name, event.args] {
            let start = span.start as usize;
            let end = start + span.len as usize;
            assert!(
                end <= text.len(),
                "span {start}..{end} beyond {}",
                text.len()
            );
            assert!(
                text.is_char_boundary(start) && text.is_char_boundary(end),
                "span {start}..{end} splits a character"
            );
        }
    }
}

#[test]
fn never_panics_on_arbitrary_unicode() {
    let interesting = [
        'a', 'Z', '0', ' ', '(', ')', '=', '<', '>', '[', ']', '"', '\'', '\\', '\n', '\r', '\t',
        '\u{0}', '\u{7f}', 'é', 'ß', '中', 'ह', 'ّ', '\u{200b}', '\u{202e}', '😀', '🧪',
    ];
    let mut rng = Rng(0x0bad_c0de_dead_beef);
    for _ in 0..500 {
        let len = (rng.next() % 240) as usize;
        let mut text = String::new();
        for _ in 0..len {
            if rng.next().is_multiple_of(3) {
                text.push(*rng.pick(&interesting));
            } else {
                let code = (rng.next() % 0x110000) as u32;
                text.push(char::from_u32(code).unwrap_or('\u{fffd}'));
            }
        }
        let trace = parse(&text);
        assert_eq!(
            trace.stats.lines,
            trace.stats.parsed + trace.stats.unparsed,
            "text: {text:?}"
        );
        assert_spans_are_valid(&trace);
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
