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
    // A private directory keeps the log out of a predictable shared path.
    let dir = std::env::temp_dir().join(format!("syslumen-run-{}-{unique}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let log = dir.join("trace.log");
    let output = match std::process::Command::new("strace")
        .args(["-f", "-tt", "-T", "-y", "-s", "256", "-o"])
        .arg(&log)
        .arg("sh")
        .arg("-c")
        .arg(command)
        .output()
    {
        Ok(output) => output,
        Err(err) => {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(err);
        }
    };
    // strace escapes most bytes, but a raw non-UTF-8 file name can still slip in.
    let text = std::fs::read(&log)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    Ok((parse(&text), output.status))
}
