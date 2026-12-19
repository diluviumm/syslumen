# Backlog - every open candidate

Exhaustive list, grouped by area. Tags: **[S]** small, **[M]** medium,
**[L]** large, **[?]** needs Mael's decision, ****[blocked]**** cannot be done here.
Nothing here is a promise; it is the pool to pick from.

## Product and input

- [ ] Workspace with several traces open at once (tabs or windows). **[L]**
- [ ] `perf trace` input format. **[M]**
- [ ] bpftrace input format. **[M]**
- [ ] Attach to a running process (`strace -p`). ****[blocked]**** needs ptrace.
- [ ] Streaming stdin: follow a pipe while it is still being written. **[M]**
- [ ] `--filter <QUERY>`, `--errors`, `--min-duration` CLI flags to open filtered. **[S]**
- `--compare` exists; [ ] `--export <FORMAT> <PATH>` for headless exports. **[S]**
- [ ] Follow mode pauses when the user scrolls up, resumes at the bottom. **[S]**
- [ ] Reload prompt when the open file changes on disk (outside follow). **[M]**
- [ ] Per-file source column and toggles when several traces are merged. **[M]**
- [ ] Session restore: reopen the same files, tab and filter on launch. **[M]**
- [ ] Recent files: remove one, clear all, pin. **[S]**
- [ ] Drag a file onto an open window: replace, merge or new window choice. **[S]**
- [ ] Remember window position, not only size. **[S]**
- [ ] Remember scroll position per file. **[S]**
- [ ] Auto theme that follows the system preference. **[M]**

## Analysis

- [ ] Unparsed-lines view: show the lines and why they failed. **[S]** high value
- [ ] Argument decoding: flags (`O_RDONLY|O_CLOEXEC`), structs, signal names. **[M]**
- [ ] Slow-call outliers: calls above p99 highlighted in the table. **[S]**
- [ ] Wall-time attribution: blocked (futex, poll, nanosleep) vs working time. **[M]**
- [ ] Latency histogram per syscall, not only p95. **[M]**
- [ ] fd lifetime view: when each descriptor was opened and closed. **[M]**
- [ ] fd leak detection: opened and never closed at exit. **[S]**
- [ ] Repeated-open detection ("this file is opened 400 times"). **[S]**
- [ ] Retry-loop detection (same syscall failing repeatedly). **[M]**
- [ ] Per-thread and per-process aggregates in the Summary. **[M]**
- [ ] Query language for filters: OR, parentheses, `duration>1000`. **[M]**
- [ ] Process-level aggregate of time per executable (from execve). **[S]**
- [ ] Signal and exit events surfaced per process. **[S]**
- [ ] Event-pair view: unfinished calls still open at the end. **[S]**
- [ ] Export the summary as JSON/HTML.

## Table and navigation

- [ ] Next/previous match (`n`/`N`) and match highlight for the filter. **[S]**
- [ ] Filter history (back/forward). **[S]**
- [ ] Column chooser: show, hide and reorder columns. **[M]**
- [ ] Multi-column sort (secondary key). **[M]**
- [ ] Frozen columns on horizontal scroll. **[M]**
- [ ] Right-click context menu on a row (bookmark, copy, filter by pid). **[M]**
- [ ] Multi-row selection and bulk copy/bookmark. **[M]**
- [ ] `g`/`G` and page up/down navigation. **[S]**
- [ ] Command palette (fuzzy action search). **[M]**
- [ ] Undo/redo for filter and sort state. **[M]**
- [ ] Copy the detail fields individually. **[S]**
- [ ] Open the file a syscall touched with xdg-open. **[S]**

## Timeline, Summary, Diff and Flame

- [ ] Timeline brush: drag a range to filter, not only "filter to view". **[M]**
- [ ] Timeline wheel zoom and pinch gestures. **[M]**
- [ ] Timeline lane labels show process names (execve) beside pids. **[S]**
- [ ] Timeline legend toggles by category. **[S]**
- [ ] Click a timeline block selects it. **[S]**
- [ ] Summary table: sortable columns, top-N selector. **[M]**
- [ ] Summary export and copy-row actions. **[S]**
- [ ] Diff: only-changed toggle, per-syscall filter, export the diff. **[M]**
- [ ] Diff across more than two traces. **[L]**
- [ ] Flame: click a frame to zoom into its subtree. **[M]**
- [ ] Flame: search frames, invert (icicle), colour by module. **[M]**
- [ ] Flame: tooltip with frame time, share and module. **[S]**

## Accessibility and UX polish

- [ ] Live-region announcement for filter counts. ****[blocked]**** gpui 0.3.0.
- [ ] Tooltips on every control (some new ones have none). **[S]**
- [ ] Disabled states for controls with no trace. **[S]**
- [ ] Colour-blind safe palette option. **[M]**
- [ ] More text sizes and a reduce-motion setting. **[S]**
- [ ] High-DPI scaling check.
- [ ] Focus ring consistency pass. **[S]**
- [ ] Settings search and "reset all settings". **[S]**
- [ ] Import/export the settings file. **[S]**
- [ ] In-app About box (version, links, license). **[S]**
- [ ] Localisation (the UI is English only). **[L]**

## Performance and scale

- [ ] Background computation for diff, fd table, process tree and flame layout
      (they are computed on the UI thread, cached per generation). **[M]**
- [ ] Loading progress bar and a cancel button for huge traces. **[M]**
- [ ] Parallel parsing for large files. **[L]**
- [ ] Intern syscall names to shrink per-event memory. **[M]**
- [ ] Multi-file merge by mmap instead of copying all text. **[M]**
- [ ] Reuse the visible buffer capacity between filter passes. **[S]**
- [ ] Store notes as `Arc<HashMap<..>>` so rendering does not clone them. **[S]**
- [ ] Bench the app-side algorithms (filter, lanes, diff) by moving them to the
      library or a bench harness. **[M]**

## Robustness and security

- [ ] Config corruption recovery: keep a backup, reset cleanly. **[S]**
- [ ] Config file permissions 0600. **[S]**
- [ ] Fuzz the exporters and the flame/process/fd aggregators. **[S]**
- [ ] Add `-s 256` to the strace run command for longer argument strings. **[S]**
- [ ] Clean up the strace temp dir if the process is killed mid-run. **[S]**
- [ ] HTML export: add a CSP and highlight the in-page filter hits. **[S]**
- [ ] Pin GitHub Actions by commit SHA. **[S]**
- [ ] SBOM in the release artifacts. **[S]**
- [ ] Review the two unsafe blocks (mmap, from_utf8_unchecked) once more. **[S]**

## Developer

- [ ] Split `panels.rs` (1532 lines) into settings / summary / diff / help.
      **[M]**
- [ ] Group the ~70 `SyslumenApp` fields into sub-structs (ui, trace, caches).
      **[M]**
- [ ] One cache struct instead of four `Option<(generation, ..)>` fields. **[S]**
- [ ] Move fds / proctree / flame aggregation into the library so they are
      testable without the GUI. **[M]**
- [ ] Structured logging with levels and an optional log file. **[S]**
- [ ] Document the public library API (`#![warn(missing_docs)]`). **[M]**
- [ ] Verify the MSRV with the GUI feature enabled (new deps may need newer).
      **[S]**

## Testing

- [ ] Snapshot tests for HTML, JSON and Chrome trace exports. **[S]**
- [ ] Property test for the diff algorithm (random sequences, valid script).
      **[S]**
- [ ] Fuzz targets for the exporters and the flame graph. **[S]**
- [ ] End-to-end follow test: append to a file and assert the table grows.
      **[M]**
- [ ] Coverage gate in CI (llvm-cov). **[M]**
- [ ] Miri for the model in CI. **[M]**
- [ ] Mutation testing in CI for the model. **[L]**
- [ ] Benchmark regression check in CI. **[L]**

## Packaging and docs

- [ ] AUR package. **[?]**
- [ ] deb / rpm / Flatpak / Snap / Nix flake. **[L]** **[?]**
- [ ] Publish 0.5.23 to crates.io. ****[blocked]**** needs Mael's token.
- [ ] `cargo publish` step in the release workflow (with a token secret). **[?]**
- [ ] Release script that bumps the version everywhere.
- [ ] README walkthrough with a real trace and its output.
- [ ] User guide: getting started, FAQ, troubleshooting. **[M]**
- [ ] Document the HTML and Chrome trace exports with examples. **[S]**
- [ ] Architecture doc kept in sync (it is updated per change now). **[S]**

## Parked

- AUR package, crates.io token, attach-to-pid: waiting on Mael or the sandbox.
