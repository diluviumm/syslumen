# Roadmap

Not a promise, just the current direction.

## Next

- Full sequence diff (LCS) between two traces.
- Export the visible events as Chrome/Perfetto trace-event JSON, so a trace can
  be opened in chrome://tracing or Perfetto next to the native view.
- Resolve `strace -k` stack lines to function and source line with addr2line
  (strace-tui does this today; Syslumen currently keeps the raw stack text).
- Attach to a running process (`strace -p`); needs ptrace permission, which
  this development sandbox does not grant.

## Later

- Workspace with several traces open at once.
- More input formats (`perf trace`, bpftrace).
- Distribution packages beyond the AppImage.
- Flame graph view of syscall durations.
- Process tree view (which thread spawned which).
- Open file descriptor list per process, from the `-y` annotations.

## Done

See [CHANGELOG.md](CHANGELOG.md).
