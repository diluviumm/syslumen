# Backlog - every open candidate

Exhaustive list, grouped by area. Tags: **[S]** small, **[M]** medium,
**[L]** large, **[?]** needs Mael's decision, ****[blocked]**** cannot be done here.
Nothing here is a promise; it is the pool to pick from.

## Product and input

- [x] Timestamps with a date prefix (`2026-12-21 10:00:00.123456`) parse like
      plain times. **[S]**
- [x] A "silent gaps" finding (no syscall finished for over 100 ms, measured
      from the end of the previous call; skipped when events are not ordered). **[S]**
- [x] Workspace with several traces open at once (tabs or windows). **[L]**
      Windows route: `w` or the palette opens another window, each with its
      own trace, filter and selection. Tabs inside one window can come later.
- [x] `perf trace` input format. **[M]**
- [x] Syscall family filter field (`cat:` / `category:`: io, file, memory,
      process, sync, network), backed by one shared `model::category` that the
      timeline legend and colours use too. **[S]**
- [ ] `dtruss` (macOS) input format. **[?]** Syslumen is Linux-only by design;
      a second platform's grammar cannot be tested here. Parked until Mael
      says otherwise.
- [ ] bpftrace input format. **[M]** **[?]** bpftrace has no fixed output
      format (it prints whatever the probe's `printf` emits), so it needs a
      real sample from Mael before it can be parsed honestly. Parked
      (Mael, 21 Dec: no sample yet).
- [ ] Attach to a running process (`strace -p`). ****[blocked]**** needs ptrace.
- [x] Streaming stdin: follow a pipe while it is still being written. **[M]**
- `--compare` exists; [x] `--export <FORMAT> <PATH>` for headless exports. **[S]**
- [x] Follow mode pauses when the user scrolls up, resumes at the bottom. **[S]**
- [x] Reload prompt when the open file changes on disk (outside follow). **[M]**
- [x] Per-file source column and toggles when several traces are merged. **[M]**
      The optional `file` column (column chooser) shows which source each
      event came from; open records every file, merge appends the new ones.
- [x] Session restore: reopen the same files, tab and filter on launch. **[M]**
- [x] Recent files: remove one, clear all, pin. **[S]**
- [x] Drag a file onto an open window: replace or merge (no second window
      exists, so the choice is replace / merge / cancel). **[S]**
- [x] Remember window position, not only size. **[S]**
- [x] Remember scroll position per file. **[S]**
- [x] Auto theme that follows the system preference. **[M]**

## Analysis

- [x] Decode numeric `open`/`openat` flags (`0x241` -> `O_WRONLY|O_CREAT|O_TRUNC`)
      in the detail pane.
- [x] Decode structs and signal names in the arguments. **[M]**
      Done: numeric signals (kill, tkill, tgkill, rt_sigqueueinfo,
      pidfd_send_signal) and access(2)/faccessat modes in the detail pane.
      Struct fields are printed by strace itself when it can; pointer
      arguments cannot be dereferenced from a trace alone.
- [x] Slow-call outliers: calls above p99 highlighted in the table. **[S]**
- [x] Wall-time attribution: blocked (futex, poll, nanosleep) vs working time. **[M]**
- [x] Latency histogram per syscall, not only p95. **[M]**
- [x] fd lifetime view: when each descriptor was opened and closed. **[M]**
- [x] Retry-loop detection (same syscall failing repeatedly). **[M]**
- [x] Per-thread and per-process aggregates in the Summary. **[M]**
- [x] Futex contention: waits grouped by address, with the threads and the
      total time on the worst one (a hint for lock debugging). **[S]**
- [x] The `strace -c` table embedded in the trace is parsed and compared with
      the computed counts; disagreements are named in the Summary. **[M]**
- [x] `m` opens the selected syscall's man page in a modal (section 2, then 3;
      groff overstrikes stripped; a friendly line when it is missing). **[M]**
- [x] A "credentials" finding: arguments that look like a password, token,
      secret, API key, bearer token or private key are counted by kind (the
      values are never repeated) as a warning before sharing the trace. **[S]**
- [x] `fd:` filter field: the descriptor an event names first, by the same rule
      as the `[` / `]` fd jump. **[S]**
- [x] Errors grouped by errno carry a plain-word meaning next to each group
      (from `errno_description`). **[S]**
- [x] For an ENOENT chain, the finding names where the path was finally
      found (the later successful call of the same basename). **[M]**
- [x] Futex contention section in the Summary: every contended address
      (top 10) with waits, threads and total time; clicking a row filters the
      events to that address (shared with the old one-line finding). **[M]**
- [x] Time selection from the query language: `time:16:50` matches the clock
      time as displayed (a prefix, so a minute or an hour); numeric ranges stay
      on the timeline brush, where the bounds are unambiguous. **[S]**
- [x] Slowest calls: waiting syscalls (futex/poll/sleep) kept in their own
      list, hidden behind a `waiting: hidden/shown` toggle in the Summary. **[S]**
- [x] Query language for filters: OR, parentheses, `duration>1000`. **[M]**
- [x] Process-level aggregate of time per executable (from execve). **[S]**
- [x] Signal and exit events surfaced per process. **[S]**
- [x] Event-pair view: unfinished calls still open at the end. **[S]**
- [x] Export the summary as JSON/HTML.

## Table and navigation

- ~~Next/previous match (`n`/`N`)~~: the table only lists matching events, so
  it would duplicate `j`/`k`. Rejected; a highlight-only search mode would be
  the real feature if wanted.
- [x] Filter history (back/forward). **[S]**
- [x] Column chooser: show, hide and reorder columns. **[M]**
- [x] Multi-column sort (secondary key). **[M]**
- ~~Frozen columns on horizontal scroll~~: decided against (Mael, 21 Dec).
  The table fits every column into the window, and columns are hideable and
  reorderable, so horizontal scrolling is not worth the complexity.
- [x] Right-click context menu on a row (bookmark, copy, filter by pid). **[M]**
- [x] Multi-row selection and bulk copy/bookmark. **[M]**
- [x] Diff: jump between changed blocks (`prev` / `next` / `top` in the
      sequence header); the view parks on the selected hunk. **[S]**
- [x] `g`/`G` and page up/down navigation. **[S]**
- [x] Command palette (fuzzy action search). **[M]**
- [x] Undo/redo for filter and sort state. **[M]**
- [x] Copy the detail fields individually. **[S]**
- [x] Open the file a syscall touched with xdg-open. **[S]**

## Timeline, Summary, Diff and Flame

- [x] Timeline brush: drag a range to filter, not only "filter to view". **[M]**
- [x] Timeline wheel zoom around the cursor (pinch: gpui 0.3.0 exposes no
      pinch gesture, so the wheel covers it). **[M]**
- [x] Timeline lane labels show process names (execve) beside pids. **[S]**
- [x] Timeline legend toggles by category. **[S]**
- [x] Click a timeline block selects it. **[S]**
- [x] Summary table: sortable columns, top-N selector. **[M]**
- [x] Summary export and copy-row actions. **[S]**
- [x] Diff: only-changed toggle, per-syscall filter, export the diff. **[M]**
- [x] Diff across more than two traces. **[L]** Several comparison traces
      can be open at once (repeatable `--compare`, or picked one by one) and
      the Diff tab switches between them with chips; the alignment itself
      stays pairwise, which is what the Myers diff gives.
- [x] Flame: click a frame to zoom into its subtree. **[M]**
- [x] Flame: search frames, invert (icicle), colour by module. **[M]**
- [x] Flame: tooltip with frame time, share and module. **[S]**

## Accessibility and UX polish

- [ ] Live-region announcement for filter counts. ****[blocked]**** gpui 0.3.0.
- [x] Tooltips on the controls that lacked one: help/settings close, export
      formats, colour roles, swatches and key bindings (the labelled Settings
      chips are self-explanatory).
- [x] Export is disabled (dimmed, with a status message) when no event is
      visible instead of writing an empty file.
- [x] High-DPI scaling check.
- [x] Focus ring consistency pass. **[S]**
- [x] Copy the "What stands out" findings as text (for a bug report). **[S]**
- [x] Import/export the settings file. **[S]**
- ~~Localisation~~: decided English only (Mael, 21 Dec). The UI stays in
  English, which is also what CONTRIBUTING says for UI text.

## Performance and scale

- [x] Background computation for the flame graph and the diff: both are
      built on the background executor with a `Derived` cache and a
      "Computing..." placeholder; the light fd/process tables stay synchronous.
- [x] Opening a trace shows a progress bar (bytes parsed) and a cancel
      button; `ParseControl` makes the model parse cooperatively cancellable.
- ~~Intern syscall names~~: events already hold spans into the text, not name
  strings, and the summary keeps one string per distinct syscall. Rejected as
  already optimal.
- ~~Multi-file merge by mmap~~: the model addresses one text buffer with
  32-bit spans, so merging keeps one contiguous text by design. Rejected.
- [x] Bench the app-side algorithms: the filter language moved to
      `model::query` (fuzzed too) and is benched in `benches/query.rs`;
      lane grouping was already benched. **[M]**
- [x] Bench the diff algorithm: it now lives in the library
      (`model::diff`) and is benched in `benches/diff.rs` (20k events ≈ 3.8 ms).
- [x] Frame-time overlay in debug builds: the element-tree build time per
      frame at the bottom right (measure before optimizing). **[S]**
- [x] Audit every render path for per-frame clones and allocations: the
      events table formatted each row's time/name/return twice (cell + aria
      label) and the Summary cloned up to 40 `NameAgg` (each with its
      histogram) per frame; both fixed. Timeline, detail and chrome only
      clone `Arc`s or small structs. **[M]**
- ~~Debounce the filter input~~: already there. `schedule_filter` coalesces
  keystrokes with a 120 ms generation-checked timer, so a large trace is
  filtered once, not per key.

## Robustness and security

- [x] Fuzz the exporters and the flame/process/fd aggregators. **[S]**
      The model pipeline (parse, summary, merge, append) is fuzzed by
      `fuzz/fuzz_targets/robust.rs` together with the exporters
      (`model::export`, every format checked for valid UTF-8) and the
      flame/process/fd aggregators.
- [x] Clean up the strace temp dir if the process is killed mid-run. **[S]**

## Developer

- [x] Split `panels.rs` (1532 lines) into settings / summary / diff / help.
      **[M]** Settings, summary, diff and help already have their own files;
      the rest (detail pane, welcome screen) now lives in `detail.rs` and
      `welcome.rs`.
- [x] Group the ~70 `SyslumenApp` fields into sub-structs (ui, trace, caches).
      **[M]** Done: 105 fields → `ui` (57), `session` (40, the trace side),
      `caches` (8); the compiler checked every reference.
- [x] Move the proctree aggregation into the library (`model::proctree`),
      where the robust fuzz target exercises it.
- [x] Move the fds aggregation into the library (`model::fds`), where the
      robust fuzz target checks every listed path against the source text.
- [x] Move the flame aggregation into the library (`model::flame`), fuzzed
      with the rest of the pipeline.
- [x] Structured logging with levels and an optional log file. **[S]**
- [x] Document the public library API (`#![warn(missing_docs)]`). **[M]**

## Testing

      **[S]**
- [x] Fuzz targets for the exporters and the flame graph. **[S]**
- [x] End-to-end follow test: append to a file and assert the table grows.
      **[M]**
- [x] The futex row click (filter to that address) is a tested app method
      (`filter_futex`), not an anonymous closure. **[S]**
- [x] Coverage gate in CI: `cargo llvm-cov --fail-under-lines 72`
      (measured 76.1% on 2026-12-19).
- [x] Mutation testing in CI: a weekly `mutants.yml` runs cargo-mutants on the
      library (29 mutants on `stack.rs`: 25 caught, 3 semantically minor
      survivors).
- [x] Benchmark regression check in CI. **[L]** `benches/check_regression.py`
      compares a bench run with `benches/baseline.txt` (25% tolerance); the
      weekly `Bench` workflow runs it advisably (shared runners are noisy).
- [x] Compare the embedded `strace -c` table: the note text now lives in
      `Summary::strace_c_note` and is unit-tested; the render path is covered
      by `renders_every_tab`. **[S]**

## Packaging and docs

- [ ] AUR package. **[?]** Archived for now (`packaging/archive/aur/`
      PKGBUILD draft): the focus is a release from the official repo first;
      the AUR upload needs Mael's AUR account.
- ~~deb / rpm / Flatpak / Snap / Nix flake~~: decided not needed (Mael,
  21 Dec). The AUR draft plus the release tarball and AppImage cover it.
- [ ] Publish 0.5.23 to crates.io. ****[blocked]**** needs Mael's token.
- [x] `cargo publish` step in the release workflow: runs only when the
      `CARGO_REGISTRY_TOKEN` secret is set, skipped otherwise. **[?]**
- [x] `packaging/bump_version.py <version> [--write]` bumps Cargo.toml, the
      man page and the CHANGELOG (dry run by default).
- [x] README walkthrough with a real trace and its output.
- [x] The man page documents every CLI flag (it was missing `--run` and
      `--json`). **[S]**
- [x] README.id.md kept in sync with README.md (it had drifted: hex dump,
      futex, the network view, thread names, multi-window, exports and
      troubleshooting were missing). **[S]**
- [x] The HTML report carries the "What stands out" findings, the per-syscall
      summary and the embedded `strace -c` note before the filterable event
      table (it was events only). **[M]**
- [x] docs/architecture.md lists the newer model modules (category, insights,
      net, payload). **[S]**
- [x] The FAQ covers futex (why it dominates, what the contention section
      shows) and the `cat:` / `time:` fields. **[S]**
- [x] FAQ: gzipped traces are read through a pipe (`zcat trace.gz | syslumen -`,
      same for `zst`/`xz`); no new dependency. **[S]**
- [x] `--summary` also prints the plain-word findings, and `--json` carries
      them as a `findings` array (a headless run says what the tab says). **[S]**
- [x] Property test: a date prefix never changes the parsed timestamp (and a
      pid before the date still wins). **[S]**
- [x] Bench the insights pass (`benches/insights.rs`, ~33 ms per 100k events)
      and fix the weekly Bench workflow: it ran only the parser target while
      the regression check expects every baseline entry. **[M]**
- [x] Architecture doc kept in sync (it is updated per change now). **[S]**

## Parked

- AUR upload (Mael's account), crates.io token, bpftrace sample,
  attach-to-pid: waiting on Mael or the sandbox.
- [ ] Summary section navigation: the page now stacks 15+ sections. A
  collapse-per-header, a section index bar or sub-tabs are all plausible;
  the shape is a taste call, so it waits for Mael. **[?]**
