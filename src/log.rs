//! Opt-in logging to stderr.
//!
//! Run with `SYSLUMEN_LOG=1` for lifecycle messages or `SYSLUMEN_LOG=debug`
//! for per-update details. A GUI app has no other diagnostic channel.

use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};

static LEVEL: AtomicU8 = AtomicU8::new(0);

pub fn init_from_env() {
    let level = match std::env::var("SYSLUMEN_LOG").as_deref() {
        Ok("debug") | Ok("2") => 2,
        Ok("") | Ok("0") | Err(_) => 0,
        Ok(_) => 1,
    };
    LEVEL.store(level, Ordering::Relaxed);
}

fn enabled(level: u8) -> bool {
    LEVEL.load(Ordering::Relaxed) >= level
}

pub fn info(message: impl Display) {
    if enabled(1) {
        eprintln!("[syslumen] {message}");
    }
}

pub fn debug(message: impl Display) {
    if enabled(2) {
        eprintln!("[syslumen] {message}");
    }
}
