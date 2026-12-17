//! Run a command under `strace` and parse the resulting trace.

use std::process::ExitStatus;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::model::{Trace, parse};

static NEXT_LOG: AtomicU64 = AtomicU64::new(0);

/// Runs `command` through `sh -c` under strace and returns the parsed trace
/// together with the command's exit status.
///
/// The trace is written to a temporary file, parsed, and deleted. An error is
/// returned only when strace itself cannot be started.
pub fn trace_command(command: &str) -> std::io::Result<(Trace, ExitStatus)> {
    let unique = NEXT_LOG.fetch_add(1, Ordering::Relaxed);
    let log =
        std::env::temp_dir().join(format!("syslumen-run-{}-{unique}.log", std::process::id()));
    let output = std::process::Command::new("strace")
        .args(["-f", "-tt", "-T", "-y", "-o"])
        .arg(&log)
        .arg("sh")
        .arg("-c")
        .arg(command)
        .output()?;
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_file(&log);
    Ok((parse(&text), output.status))
}
