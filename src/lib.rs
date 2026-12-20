//! Syslumen as a library: the trace model and the strace runner.
#![warn(missing_docs)]

/// The trace model: parsing, events, summaries.
pub mod model;
/// Run a command under strace.
pub mod run;
