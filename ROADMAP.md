# Roadmap

Not a promise, just the current direction.

## Next

- Full sequence diff (LCS) between two traces.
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

## Done

See [CHANGELOG.md](CHANGELOG.md).
