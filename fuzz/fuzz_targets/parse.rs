#![no_main]

use libfuzzer_sys::fuzz_target;

// The parser must never panic, and every span it records must stay inside the
// text and on character boundaries.
fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let trace = syslumen::model::parse(text);
    assert_eq!(
        trace.stats.lines,
        trace.stats.parsed + trace.stats.unparsed,
        "line accounting broke for {text:?}"
    );
    for line in &trace.unparsed_lines {
        let start = line.raw.start as usize;
        let end = start + line.raw.len as usize;
        assert!(end <= text.len(), "unparsed span outside the text");
        assert!(
            text.is_char_boundary(start) && text.is_char_boundary(end),
            "unparsed span splits a character"
        );
    }
    for event in &trace.events {
        for span in [event.raw, event.name, event.args] {
            let start = span.start as usize;
            let end = start + span.len as usize;
            assert!(end <= text.len(), "span outside the text");
            assert!(
                text.is_char_boundary(start) && text.is_char_boundary(end),
                "span splits a character"
            );
        }
        // The -k stack parser feeds the flame graph; its spans must stay
        // inside the event's raw span and on character boundaries too.
        let raw_end = event.raw.start as usize + event.raw.len as usize;
        for frame in syslumen::model::parse_stack(text, event.raw) {
            for span in [frame.module, frame.symbol] {
                let start = span.start as usize;
                let end = start + span.len as usize;
                assert!(end <= raw_end, "stack span outside the raw span");
                assert!(
                    text.is_char_boundary(start) && text.is_char_boundary(end),
                    "stack span splits a character"
                );
            }
        }
    }
    let _ = trace.summary();
});
