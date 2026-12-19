//! Robustness: odd input must never panic the parser or the summaries.

use syslumen::model::parse;

#[test]
fn garbage_never_panics() {
    let samples = [
        "",
        "\n\n\n",
        "garbage",
        "1 10:00:00.000000 read(3",
        "999999999999999999999 10:00:00.000000 read(3, \"x\", 1) = 1 <999999999999999999>",
        "1 10:00:00.000000 execve(\"/bin/x\\xff\") = 0",
        "1 10:00:00.000000 futex(0x1, FUTEX_WAIT, 0) = ? <unavailable>",
        "1 10:00:00.000000 read(3, \"\\xc3\\x28\", 2) = 2 <0.000001>",
        "--- SIGCHLD {si_signo=SIGCHLD} ---",
        "1 10:00:00.000000 +++ exited with 0 +++",
        "1 10:00:00.000000 clone(child_stack=NULL, flags=CLONE_CHILD_CLEARTID) = 12345",
        "1 10:00:00.000000 statx(AT_FDCWD, \"/\", AT_STATX_SYNC_AS_STAT, STATX_ALL, {stx_mask=",
    ];
    for sample in samples {
        let trace = parse(sample);
        let _ = trace.summary();
        for event in trace.events.iter() {
            let text = trace.text.as_str();
            let _ = event.name.as_str(text);
            let _ = event.args.as_str(text);
            let _ = event.raw.as_str(text);
            let _ = event.dur_ns;
            let _ = event.t_ns;
        }
    }
}
