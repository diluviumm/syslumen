//! Run a command under `strace` and parse the resulting trace.

use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::model::{Trace, parse};

static NEXT_LOG: AtomicU64 = AtomicU64::new(0);

/// Removes its directory when dropped, so a panic or an early return does not
/// leak the strace log.
struct RunDir(Option<PathBuf>);

impl Drop for RunDir {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Deletes run directories left behind by processes that died mid-run
/// (a killed Syslumen never gets to run its destructors).
pub fn cleanup_stale_run_dirs() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(rest) = name.strip_prefix("syslumen-run-") else {
            continue;
        };
        let Some(pid) = rest
            .split('-')
            .next()
            .and_then(|pid| pid.parse::<u32>().ok())
        else {
            continue;
        };
        // On Linux /proc/<pid> exists exactly while the process is alive.
        if !Path::new(&format!("/proc/{pid}")).exists() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Runs `command` through `sh -c` under strace and returns the parsed trace
/// together with the command's exit status.
///
/// The trace is written to a temporary file, parsed, and deleted. An error is
/// returned only when strace itself cannot be started.
pub fn trace_command(command: &str) -> std::io::Result<(Trace, ExitStatus)> {
    cleanup_stale_run_dirs();
    let unique = NEXT_LOG.fetch_add(1, Ordering::Relaxed);
    // A private directory keeps the log out of a predictable shared path.
    let dir = std::env::temp_dir().join(format!("syslumen-run-{}-{unique}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let guard = RunDir(Some(dir.clone()));
    let log = dir.join("trace.log");
    let output = std::process::Command::new("strace")
        .args(["-f", "-tt", "-T", "-y", "-s", "256", "-o"])
        .arg(&log)
        .arg("sh")
        .arg("-c")
        .arg(command)
        .output()?;
    // strace escapes most bytes, but a raw non-UTF-8 file name can still slip in.
    let text = std::fs::read(&log)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    drop(guard);
    Ok((parse(&text), output.status))
}

#[cfg(test)]
mod tests {
    use super::cleanup_stale_run_dirs;

    #[test]
    #[cfg_attr(miri, ignore = "creates and removes directories on disk")]
    fn stale_run_dirs_are_cleaned_but_live_ones_stay() {
        let base = std::env::temp_dir();
        // A pid that cannot be alive on Linux (max is 2^22 by default).
        let stale = base.join("syslumen-run-999999999-0");
        let mine = base.join(format!("syslumen-run-{}-0", std::process::id()));
        std::fs::create_dir_all(&stale).unwrap();
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::write(stale.join("trace.log"), "x").unwrap();

        cleanup_stale_run_dirs();

        assert!(!stale.exists(), "a dead process's run dir is removed");
        assert!(mine.exists(), "the running process's dir is kept");
        std::fs::remove_dir_all(&mine).unwrap();
    }
}
