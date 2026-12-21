#![no_main]

use libfuzzer_sys::fuzz_target;

// The whole model pipeline must never panic on arbitrary text: parse,
// summary, stack parsing, multi-file merge and incremental append.
fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let trace = syslumen::model::parse(text);
    let summary = trace.summary();
    let syscalls = trace
        .events
        .iter()
        .filter(|event| event.kind == syslumen::model::EventKind::Syscall)
        .count();
    assert!(
        summary.syscalls <= syscalls,
        "summary counted more than parsed"
    );
    let counted: usize = summary.by_name.iter().map(|agg| agg.count).sum();
    assert_eq!(counted, summary.syscalls, "summary counts must add up");

    // Merging the same text twice must keep every span inside the text.
    let merged = syslumen::model::parse_many(&[text, text]);
    let total = merged.text.as_str().len();
    for event in &merged.events {
        for span in [event.raw, event.name, event.args] {
            assert!(
                (span.start as usize + span.len as usize) <= total,
                "span escapes the merged text"
            );
        }
    }

    // The process tree must never panic and must not invent events.
    let tree = syslumen::model::proctree::build(&trace);
    let mut pending: Vec<&syslumen::model::ProcessNode> = tree.iter().collect();
    let mut counted = 0usize;
    while let Some(node) = pending.pop() {
        counted += node.events;
        pending.extend(node.children.iter());
    }
    assert!(
        counted <= trace.events.len(),
        "the process tree invented events"
    );

    // The fd report replays -y annotations: every path it lists must exist in
    // the source text.
    let report = syslumen::model::fds::build(&trace);
    for (_, descriptors) in &report.table {
        for (_, path) in descriptors {
            assert!(
                text.contains(path.as_str()),
                "fd path not in the text: {path:?}"
            );
        }
    }

    // The aggregations added on top of the fd report must never panic
    // either, and their caps must hold.
    let _ = syslumen::model::insights::build(&trace);
    let net = syslumen::model::net::build(&trace);
    assert!(net.connections.len() <= 200);
    assert!(net.dns.len() <= 100);
    for event in trace.events.iter().take(200) {
        let name = event.name.as_str(text);
        let args = event.args.as_str(text);
        if let Some(bytes) = syslumen::model::payload::first_buffer(name, args) {
            let dump = syslumen::model::payload::hexdump(&bytes);
            for line in dump.lines() {
                let ascii = line.rsplit('|').nth(1).unwrap_or("");
                assert!(
                    ascii.chars().all(|c| c.is_ascii_graphic()),
                    "hexdump ascii is not printable: {line:?}"
                );
            }
        }
        let _ = syslumen::model::fds::event_fd(event, text);
    }

    // The flame graph: the root values must add up to the reported total.
    let (frames, total_ns, stacks) = syslumen::model::flame::build(&trace);
    assert!(stacks <= trace.events.len());
    let root_sum: u64 = frames.iter().map(|node| node.value_ns).sum();
    assert!(
        root_sum <= total_ns,
        "the flame roots exceed the total time"
    );
    let mut pending: Vec<&syslumen::model::FlameNode> = frames.iter().collect();
    while let Some(node) = pending.pop() {
        pending.extend(node.children.iter());
        for child in &node.children {
            assert!(
                child.value_ns <= node.value_ns,
                "a child is wider than its parent"
            );
        }
    }

    // The exporters must never panic and must always emit valid UTF-8.
    let indices: Vec<u32> = (0..trace.events.len().min(u32::MAX as usize) as u32).collect();
    for format in syslumen::model::export::ALL_FORMATS {
        let mut out = Vec::new();
        syslumen::model::export::write_export(&mut out, format, "fuzz.log", &trace, &indices)
            .unwrap();
        assert!(std::str::from_utf8(&out).is_ok(), "export is not UTF-8");
    }

    // The query language must never panic, whatever is typed: the whole
    // text is fed in as one query and matched against the parsed events.
    let query = syslumen::model::query::QueryMatcher::new(text);
    for event in trace.events.iter().take(200) {
        let _ = query.matches(event, text);
    }

    // Parsing the first half and appending the rest must account every line.
    // The contract is that append starts on a line boundary and a trailing
    // partial line is intentionally kept pending, so both halves must end
    // with a newline for the comparison.
    let split = (text.len() / 2).min(text.len());
    let split = (0..=split)
        .rev()
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(0);
    let (head, tail) = text.split_at(split);
    let mut appended = syslumen::model::parse(head);
    let mut state = syslumen::model::AppendState::from_trace(&appended, head.len());
    appended.append(tail, &mut state);
    if text.ends_with('\n') && (head.is_empty() || head.ends_with('\n')) {
        let full = syslumen::model::parse(text);
        assert_eq!(
            appended.stats.lines, full.stats.lines,
            "append lost lines for {text:?}"
        );
    }
});
