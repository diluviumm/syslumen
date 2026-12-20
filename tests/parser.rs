use std::fs;

use syslumen::model::{AppendState, EventKind, Ret, parse, parse_file, parse_many};

fn fixture(name: &str) -> String {
    fs::read_to_string(format!(
        "{}/tests/fixtures/{}",
        env!("CARGO_MANIFEST_DIR"),
        name
    ))
    .expect("fixture should exist")
}

#[test]
fn parses_ls_fixture() {
    let trace = parse(&fixture("ts-ls.txt"));
    assert_eq!(trace.stats.lines, 13);
    assert_eq!(trace.stats.unparsed, 0, "stats: {:?}", trace.stats);
    assert_eq!(trace.events.len(), 13);
    assert!(trace.events.iter().any(|e| e.kind == EventKind::Exit));

    let openat = trace
        .events
        .iter()
        .find(|e| e.name.as_str(trace.text.as_str()) == "openat")
        .expect("ls should open a file");
    assert!(openat.dur_ns.unwrap_or(0) > 0);
    assert!(matches!(openat.ret, Ret::Int(3)));
    assert!(!openat.flags.contains(syslumen::model::EventFlags::ERROR));
}

#[test]
fn pairs_unfinished_and_resumed_lines() {
    let trace = parse(&fixture("ts-sh.txt"));
    assert_eq!(trace.stats.lines, 325);
    assert!(trace.stats.unfinished > 0, "stats: {:?}", trace.stats);
    assert_eq!(trace.stats.open_at_end, 0, "stats: {:?}", trace.stats);
    assert_eq!(trace.stats.unmatched_resumed, 0, "stats: {:?}", trace.stats);
    assert_eq!(trace.stats.paired, trace.stats.unfinished);
    assert_eq!(trace.stats.unparsed, 0, "stats: {:?}", trace.stats);

    let syscalls = trace
        .events
        .iter()
        .filter(|e| e.kind == EventKind::Syscall)
        .count();
    assert!(syscalls > 100);
}

#[test]
fn merges_unfinished_with_resumed() {
    let text = "\
[pid 10] 10:00:00.000000 futex(0x1, FUTEX_WAIT, 0 <unfinished ...>
[pid 10] 10:00:00.000100 <... futex resumed>) = 0 <0.000100>
";
    let trace = parse(text);
    assert_eq!(trace.stats.unfinished, 1);
    assert_eq!(trace.stats.paired, 1);
    assert_eq!(trace.events.len(), 1);
    let event = &trace.events[0];
    assert_eq!(event.dur_ns, Some(100_000));
    assert!(event.args_tail.is_some());
    assert!(event.flags.contains(syslumen::model::EventFlags::PAIRED));
}

#[test]
fn summarizes_counts_durations_and_errors() {
    let text = "\
1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000010>
1 10:00:00.000010 read(3, \"x\", 1) = 1 <0.000005>
1 10:00:00.000020 openat(AT_FDCWD, \"/missing\", O_RDONLY) = -1 ENOENT (No such file or directory) <0.000002>
";
    let trace = parse(text);
    let summary = trace.summary();
    assert_eq!(summary.syscalls, 3);
    assert_eq!(summary.errors, 1);

    let openat = summary
        .by_name
        .iter()
        .find(|a| a.name == "openat")
        .expect("openat should be summarized");
    assert_eq!(openat.count, 2);
    assert_eq!(openat.total_ns, 12_000);
    assert_eq!(openat.errors, 1);
}

#[test]
fn tolerates_garbage_lines() {
    let text = "ini bukan strace\n\n1 10:00:00.000000 close(3) = 0 <0.000001>\n";
    let trace = parse(text);
    assert_eq!(trace.stats.lines, 2);
    assert_eq!(trace.stats.unparsed, 1);
    assert_eq!(trace.events.len(), 1);
}

#[test]
fn merges_multiple_traces_by_time_and_rebases_spans() {
    let later = "2 10:00:00.000010 read(3, \"x\", 1) = 1 <0.000002>\n";
    let earlier = "1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000001>\n";
    let merged = parse_many(&[later, earlier]);

    assert_eq!(merged.stats.lines, 2);
    assert_eq!(merged.events.len(), 2);
    assert_eq!(merged.events[0].name.as_str(merged.text.as_str()), "openat");
    assert_eq!(merged.events[1].name.as_str(merged.text.as_str()), "read");
    assert_eq!(
        merged.events[1].args.as_str(merged.text.as_str()),
        "3, \"x\", 1"
    );
    assert_eq!(merged.events[0].pid, 1);
}

#[test]
fn parses_a_file_through_mmap() {
    let path = std::env::temp_dir().join(format!(
        "syslumen-mmap-{}-{}.log",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(
        &path,
        "1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000001>\n",
    )
    .unwrap();
    let trace = parse_file(&path).unwrap();
    assert_eq!(trace.events.len(), 1);
    assert_eq!(trace.events[0].name.as_str(trace.text.as_str()), "openat");
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn parses_perf_script_syscalls() {
    let text = "  bash  1234 [001] 12345.678901: syscalls:sys_enter_openat: dfd: 0xffffff9c, filename: /etc/ld.so.cache, flags: 0x80000\n  bash  1234 [001] 12345.678950: syscalls:sys_exit_openat: 0x3\n";
    let trace = parse(text);
    assert_eq!(trace.events.len(), 1);
    let event = &trace.events[0];
    assert_eq!(event.name.as_str(trace.text.as_str()), "openat");
    assert_eq!(event.pid, 1234);
    assert_eq!(event.ret, Ret::Int(3));
    assert_eq!(event.dur_ns, Some(49_000));
    assert_eq!(
        event.args.as_str(trace.text.as_str()),
        "dfd: 0xffffff9c, filename: /etc/ld.so.cache, flags: 0x80000"
    );
    assert_eq!(trace.stats.paired, 1);
}

#[test]
fn parses_ftrace_syscalls() {
    let text = "  bash-4321  [001] .... 12345.678901: sys_enter_read(fd: 3, buf: 0x7f00, count: 0x10)\n  bash-4321  [001] .... 12345.679001: sys_exit_read(16)\n";
    let trace = parse(text);
    assert_eq!(trace.events.len(), 1);
    let event = &trace.events[0];
    assert_eq!(event.name.as_str(trace.text.as_str()), "read");
    assert_eq!(event.pid, 4321);
    assert_eq!(event.ret, Ret::Int(16));
    assert_eq!(event.dur_ns, Some(100_000));
    assert_eq!(
        event.args.as_str(trace.text.as_str()),
        "fd: 3, buf: 0x7f00, count: 0x10"
    );
}

#[test]
fn accumulates_relative_timestamps() {
    // Captured with: strace -r -f -e trace=openat,read ls /tmp
    let text = "1622255      0.000000 openat(AT_FDCWD, \"/etc/ld.so.cache\", O_RDONLY|O_CLOEXEC) = 3\n1622255      0.000106 openat(AT_FDCWD, \"/usr/lib/libcap.so.2\", O_RDONLY|O_CLOEXEC) = 3\n";
    let trace = parse(text);
    assert_eq!(trace.events.len(), 2);
    assert_eq!(trace.events[0].t_ns, 0);
    assert_eq!(trace.events[1].t_ns, 106_000);
    assert_eq!(trace.stats.unparsed, 0);
}

#[test]
fn rejects_files_above_the_span_limit() {
    let path = std::env::temp_dir().join(format!("syslumen-toobig-{}.log", std::process::id()));
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(u32::MAX as u64 + 1).unwrap();
    drop(file);
    let result = parse_file(&path);
    assert!(result.is_err());
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn appending_chunks_matches_a_full_parse() {
    let mut text = String::new();
    for i in 0..200 {
        text.push_str(&format!(
            "{} 10:00:{:02}.{:06} openat(AT_FDCWD, \"/tmp/file{}\", O_RDONLY) = {} <0.00000{}>\n",
            1000 + i % 5,
            i % 60,
            i * 1000,
            i,
            i % 10,
            i % 10
        ));
    }
    let full = parse(&text);
    let split = text[..1000].rfind('\n').unwrap() + 1;
    let mut trace = parse(&text[..split]);
    let mut state = AppendState::from_trace(&trace, split);
    for chunk in text.as_bytes()[split..].chunks(700) {
        trace.append(std::str::from_utf8(chunk).unwrap(), &mut state);
    }
    assert_eq!(trace.text.as_str(), full.text.as_str());
    assert_eq!(trace.events.len(), full.events.len());
    assert_eq!(trace.stats.lines, full.stats.lines);
    assert_eq!(trace.stats.parsed, full.stats.parsed);
    assert_eq!(trace.stats.unparsed, full.stats.unparsed);
    for (a, b) in trace.events.iter().zip(full.events.iter()) {
        assert_eq!(a.name, b.name);
        assert_eq!(a.args, b.args);
        assert_eq!(a.ret, b.ret);
        assert_eq!(a.t_ns, b.t_ns);
        assert_eq!(a.pid, b.pid);
    }
}

#[test]
fn appending_pairs_calls_split_across_chunks() {
    let first = "1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY <unfinished ...>\n";
    let second = "1 10:00:00.000100 <... openat resumed>) = 3 <0.000100>\n";
    let mut trace = parse(first);
    assert_eq!(trace.stats.open_at_end, 1);
    let mut state = AppendState::from_trace(&trace, first.len());
    trace.append(second, &mut state);
    assert_eq!(trace.events.len(), 1);
    assert_eq!(trace.stats.paired, 1);
    assert_eq!(trace.stats.open_at_end, 0);
    assert_eq!(trace.events[0].ret, Ret::Int(3));
    assert_eq!(trace.events[0].dur_ns, Some(100_000));
}

#[test]
fn huge_timestamps_do_not_overflow() {
    let text = "1 184467440737.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000001>\n";
    let trace = parse(text);
    assert_eq!(trace.events.len(), 1);
    assert_eq!(trace.stats.unparsed, 0);
}

#[test]
fn multibyte_fraction_does_not_panic() {
    // Found by cargo fuzz: a multibyte character in the fractional seconds.
    let text = ": .1\u{0}\u{0}\u{0}*.\u{43d}\u{43d}\u{43d}6\u{0}\u{0}\u{0}\u{0}\u{10}";
    let trace = parse(text);
    assert_eq!(trace.stats.lines, trace.stats.parsed + trace.stats.unparsed);
}

#[test]
fn parse_file_accepts_invalid_utf8() {
    let path = std::env::temp_dir().join(format!("syslumen-utf8-{}.log", std::process::id()));
    let mut bytes = b"1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3\n".to_vec();
    bytes.push(0xff);
    std::fs::write(&path, bytes).unwrap();
    let trace = syslumen::model::parse_file(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(trace.events.len(), 1);
    assert!(trace.text.as_str().contains('\u{fffd}'));
}

#[test]
fn folds_strace_stack_lines_into_the_previous_event() {
    let text = "1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000004>\n > /usr/lib/libc.so.6(+0x1) [0x7f00]\n > /usr/lib/libc.so.6(+0x2) [0x7f01]\n1 10:00:00.000010 read(3, \"x\", 1) = 1 <0.000002>\n";
    let trace = parse(text);
    assert_eq!(trace.events.len(), 2);
    assert_eq!(trace.stats.unparsed, 0);
    let raw = trace.events[0].raw.as_str(trace.text.as_str());
    assert!(
        raw.contains("[0x7f00]") && raw.contains("[0x7f01]"),
        "{raw:?}"
    );
    let second = trace.events[1].raw.as_str(trace.text.as_str());
    assert!(!second.contains("[0x7f00]"), "{second:?}");
}

#[test]
fn parses_epoch_timestamps_and_yy_fd_details() {
    let text = "1234 1700000000.123456 openat(AT_FDCWD, \"/etc/hostname\", O_RDONLY) = 3</etc/hostname> <0.000010>\n1234 1700000000.123500 socket(AF_INET, SOCK_STREAM, IPPROTO_TCP) = 4<TCP:[127.0.0.1:5000]> <0.000004>\n";
    let trace = parse(text);
    assert_eq!(trace.events.len(), 2);
    assert_eq!(trace.events[0].t_ns, 1_700_000_000_123_456_000);
    // -yy annotations on the result stay in the raw line; the parsed result keeps the number.
    let raw = |index: usize| trace.events[index].raw.as_str(trace.text.as_str());
    assert!(raw(0).contains("= 3</etc/hostname>"));
    assert!(raw(1).contains("TCP:[127.0.0.1:5000]"));
    assert_eq!(trace.events[1].ret, syslumen::model::Ret::Int(4));
}

#[test]
fn records_unparsed_lines_with_a_reason() {
    let text = "garbage\n1 10:00:00.000000 hello world\n1 10:00:00.000010 read(3\n1 10:00:00.000020 <... nope>\n";
    let trace = parse(text);
    assert_eq!(trace.stats.unparsed, 4);
    let reasons: Vec<&str> = trace
        .unparsed_lines
        .iter()
        .map(|line| line.reason)
        .collect();
    assert_eq!(
        reasons,
        [
            "no timestamp",
            "unknown line",
            "no return value",
            "malformed resumed"
        ]
    );
    for line in &trace.unparsed_lines {
        assert!(!line.raw.as_str(trace.text.as_str()).is_empty());
    }
}

#[test]
fn an_unfinished_call_stays_open_at_the_end() {
    let trace = parse("1 10:00:00.000000 read(3, \"x\", 1 <unfinished ...>\n");
    assert_eq!(trace.stats.unfinished, 1);
    assert_eq!(trace.stats.open_at_end, 1, "nothing resumed it");
}

#[test]
fn a_resumed_call_closes() {
    let trace = parse(
        "1 10:00:00.000000 read(3, \"x\", 1 <unfinished ...>\n\
1 10:00:00.000010 <... read resumed>) = 1 <0.000002>\n",
    );
    assert_eq!(trace.stats.open_at_end, 0);
}
