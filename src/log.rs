//! Opt-in logging to stderr, or to a file with `SYSLUMEN_LOG_FILE`.
//!
//! Run with `SYSLUMEN_LOG=1` (or `info`) for lifecycle messages,
//! `warn`, `error`, or `debug` for per-update details. A GUI app has no
//! other diagnostic channel.

use std::fmt::Display;
use std::io::Write;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

/// 0 = off, 1 = error, 2 = warn, 3 = info, 4 = debug.
static LEVEL: AtomicU8 = AtomicU8::new(0);
static FILE: OnceLock<Mutex<Option<std::fs::File>>> = OnceLock::new();

fn level_from_name(value: Option<&str>) -> u8 {
    match value {
        Some("error") => 1,
        Some("warn") => 2,
        Some("info") => 3,
        Some("debug") | Some("2") => 4,
        // The historic mapping: "1" (or anything unknown) meant info.
        Some("") | Some("0") | Some("off") | None => 0,
        Some(_) => 3,
    }
}

pub fn init_from_env() {
    LEVEL.store(
        level_from_name(std::env::var("SYSLUMEN_LOG").ok().as_deref()),
        Ordering::Relaxed,
    );
    let file = std::env::var("SYSLUMEN_LOG_FILE").ok().and_then(|path| {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()
    });
    let _ = FILE.set(Mutex::new(file));
}

fn enabled(level: u8) -> bool {
    LEVEL.load(Ordering::Relaxed) >= level
}

fn log(level: u8, name: &str, message: impl Display) {
    if !enabled(level) {
        return;
    }
    let line = format!("[syslumen] {name} {message}");
    let mut guard = FILE.get().and_then(|file| file.lock().ok());
    emit(guard.as_mut().and_then(|file| file.as_mut()), &line);
}

/// Writes one line to the log file when there is one, else to stderr.
fn emit(file: Option<&mut std::fs::File>, line: &str) {
    match file {
        Some(file) => {
            let _ = writeln!(file, "{line}");
            let _ = file.flush();
        }
        None => eprintln!("{line}"),
    }
}

pub fn error(message: impl Display) {
    log(1, "error", message);
}

pub fn warn(message: impl Display) {
    log(2, "warn", message);
}

pub fn info(message: impl Display) {
    log(3, "info", message);
}

pub fn debug(message: impl Display) {
    log(4, "debug", message);
}

#[cfg(test)]
mod tests {
    use super::{emit, level_from_name};

    #[test]
    fn lines_go_to_the_file_when_one_is_open() {
        let path = std::env::temp_dir().join(format!("syslumen-log-{}.log", std::process::id()));
        let mut file = Some(std::fs::File::create(&path).unwrap());
        emit(file.as_mut(), "[syslumen] info hello");
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(text.contains("info hello"), "{text}");
    }

    #[test]
    fn level_names_map_to_levels() {
        assert_eq!(level_from_name(None), 0);
        assert_eq!(level_from_name(Some("0")), 0);
        assert_eq!(level_from_name(Some("off")), 0);
        assert_eq!(level_from_name(Some("error")), 1);
        assert_eq!(level_from_name(Some("warn")), 2);
        assert_eq!(level_from_name(Some("info")), 3);
        assert_eq!(
            level_from_name(Some("1")),
            3,
            "the old value still means info"
        );
        assert_eq!(level_from_name(Some("debug")), 4);
        assert_eq!(level_from_name(Some("2")), 4);
        assert_eq!(level_from_name(Some("anything")), 3);
    }
}
