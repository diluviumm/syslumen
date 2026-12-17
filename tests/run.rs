#[test]
fn traces_a_command_end_to_end() {
    if std::process::Command::new("strace")
        .arg("-V")
        .output()
        .is_err()
    {
        return; // strace is not installed here
    }
    let (trace, status) = syslumen::run::trace_command("true").unwrap();
    assert!(status.success());
    assert!(!trace.events.is_empty());
    assert_eq!(trace.stats.unparsed, 0);
}
