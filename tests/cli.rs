use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_syslumen"))
        .args(args)
        .output()
        .expect("syslumen binary runs")
}

#[test]
fn help_and_version_succeed() {
    let help = run(&["--help"]);
    assert!(help.status.success());
    let text = String::from_utf8_lossy(&help.stdout);
    assert!(text.contains("Usage:"));
    assert!(text.contains("--follow"));

    let version = run(&["--version"]);
    assert!(version.status.success());
    assert!(String::from_utf8_lossy(&version.stdout).starts_with("syslumen "));
}

#[test]
fn unknown_option_exits_with_usage_error() {
    let output = run(&["--nope"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown option"));
}

#[test]
fn summary_reads_stdin() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_syslumen"))
        .args(["--summary", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn");
    use std::io::Write;
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(b"1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000001>\n")
        .expect("write");
    let output = child.wait_with_output().expect("wait");
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("events=1"));
}

#[test]
fn summary_json_is_valid() {
    let output = Command::new(env!("CARGO_BIN_EXE_syslumen"))
        .args(["--summary", "samples/demo.log", "--json"])
        .output()
        .expect("syslumen binary runs");
    assert!(output.status.success());
    let value: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout is valid JSON");
    assert!(value["events"].as_u64().unwrap() > 0);
    assert!(!value["by_name"].as_array().unwrap().is_empty());
    assert!(value["findings"].is_array());
}

/// Runs `--summary -` on the given trace text and returns stdout.
fn summary_of(text: &str, json: bool) -> String {
    use std::io::Write as _;
    let mut child = Command::new(env!("CARGO_BIN_EXE_syslumen"))
        .args(["--summary", "-"])
        .args(if json { vec!["--json"] } else { vec![] })
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(text.as_bytes())
        .expect("write");
    let output = child.wait_with_output().expect("wait");
    assert!(output.status.success());
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn summary_prints_the_findings() {
    let text = "1 10:00:00.000000 openat(AT_FDCWD, \"/root/x\", O_RDONLY) = -1 EACCES (Permission denied) <0.000010>\n";
    let out = summary_of(text, false);
    assert!(out.contains("Permission denied 1 times"), "{out}");
    let json = summary_of(text, true);
    let value: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
    let findings = value["findings"].as_array().expect("findings");
    assert!(findings.iter().any(|f| f["kind"] == "permission"), "{json}");
}

#[test]
fn non_utf8_traces_still_open() {
    let path = std::env::temp_dir().join(format!("syslumen-lossy-{}.log", std::process::id()));
    let mut bytes = b"1 10:00:00.000000 openat(AT_FDCWD, \"/a".to_vec();
    bytes.push(0xff);
    bytes.extend_from_slice(
        b"\", O_RDONLY) = 3\n1 10:00:00.000010 read(3, \"x\", 1) = 1 <0.000002>\n",
    );
    std::fs::write(&path, bytes).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_syslumen"))
        .args(["--summary", path.to_str().unwrap()])
        .output()
        .expect("syslumen binary runs");
    std::fs::remove_file(&path).unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("events=2"), "{stdout}");
}

#[test]
fn summary_json_flag_can_come_first() {
    let output = run(&["--summary", "--json", "samples/demo.log"]);
    assert!(output.status.success());
    let value: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout is valid JSON");
    assert!(value["events"].as_u64().unwrap() > 0);
}

#[test]
fn refuses_to_merge_more_than_4_gb() {
    let dir = std::env::temp_dir();
    let first = dir.join(format!("syslumen-merge-a-{}.log", std::process::id()));
    let second = dir.join(format!("syslumen-merge-b-{}.log", std::process::id()));
    for path in [&first, &second] {
        // Sparse files: the sizes are real, the disk use is not.
        let file = std::fs::File::create(path).unwrap();
        file.set_len(2_200_000_000).unwrap();
    }
    let output = run(&[first.to_str().unwrap(), second.to_str().unwrap()]);
    std::fs::remove_file(&first).unwrap();
    std::fs::remove_file(&second).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("4 GB"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn bad_arguments_exit_with_usage_error() {
    for args in [
        &["--tab", "nope", "samples/demo.log"][..],
        &["--sort", "bad", "samples/demo.log"],
        &["--min-duration", "abc", "samples/demo.log"],
        &["--tab"],
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn summary_of_a_missing_file_exits() {
    let output = run(&["--summary", "/nonexistent/trace.log"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("failed to read"));
}

#[test]
fn export_writes_every_format() {
    let dir = std::env::temp_dir();
    for (format, marker) in [
        ("csv", "time,pid,syscall"),
        ("json", "\"syscall\""),
        ("markdown", "| time | pid | syscall"),
        ("html", "<table id=\"t\">"),
        ("chrome", "traceEvents"),
    ] {
        let path = dir.join(format!(
            "syslumen-export-{}-{}.out",
            format,
            std::process::id()
        ));
        let output = run(&[
            "--export",
            format,
            path.to_str().unwrap(),
            "samples/demo.log",
        ]);
        assert!(
            output.status.success(),
            "{format}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(text.contains(marker), "{format} output is missing {marker}");
    }
}

#[test]
fn export_to_stdout_and_bad_format() {
    let output = run(&["--export", "json", "-", "samples/demo.log"]);
    assert!(output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .trim_start()
            .starts_with('[')
    );

    let output = run(&["--export", "nope", "/tmp/x", "samples/demo.log"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown export format"));
}
