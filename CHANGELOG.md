# Changelog

All notable changes to Syslumen are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.1.0] - 2026-12-29

The first public release. Everything was developed in a private series first;
0.1.0 is that series' complete feature set at the point of publication. The
entries below (0.5.23 and older) record the private development history.

### Changed

- The weekly Bench workflow now runs every bench target (it ran only the
  parser, so the regression check reported the rest as missing), and the
  insights pass is benched too.
- Debug builds show the element-tree build time of the last frame in the
  corner (`view X ms`), so a slow view is measured, not guessed.
- The events table formats each row's texts once (they were built twice,
  for the cells and the aria label) and the Summary no longer clones its
  rows every frame. Same output, less work per frame.
- `SyslumenApp`'s 105 fields are grouped into `UiState`, `SessionState` and
  `Caches` (same behaviour, checked by the compiler and the full test suite).
- The diff algorithm moved into the library (`model::diff`) together with its
  tests, and is benchmarked (`benches/diff.rs`: 20k events in ~3.8 ms).
- The filter query language moved into the library (`model::query`), is
  benchmarked (`benches/query.rs`: 100k events in ~7 ms) and fuzzed with the
  rest of the pipeline.
- The `unparsed` header chip is muted at zero (it was warning-coloured with
  nothing to warn about), and the `errors only` pill only turns red while it
  is active.

### Added

- `--summary` prints the plain-word findings after the table, and
  `--summary --json` carries them as a `findings` array.
- `m` opens the man page of the selected syscall in a modal (section 2, then
  3), cleaned of groff overstrikes, with a friendly line when the page or
  `man` itself is missing.
- The `fd:` filter field matches the descriptor an event names first (the
  same rule as the `[` / `]` fd jump), so one descriptor's whole life can be
  listed from the box.
- A "credentials" finding: arguments that look like a password, token, secret,
  API key, bearer token or private key are counted and named by kind (never
  repeated), as a warning before the trace or its export is shared.
- Timestamps prefixed with a date (`2026-12-21 10:00:00.123456`) are parsed
  like plain times, so date-stamped trace files open cleanly.
- A "silent gaps" finding: stretches over 100 ms with no syscall finishing,
  measured from the end of the previous call (a long blocking call with `-T`
  does not count). It points at the longest one; merged traces whose events
  are not time-ordered are left alone.
- The HTML export opens with the "What stands out" findings and the
  per-syscall summary (plus the `strace -c` comparison when the trace carries
  its own table), so a shared report reads on its own before the event table.
- The `time:` filter field matches the clock time as shown in the table
  (`time:16:50`), so a minute or an hour can be selected from the box.
- The Diff tab's sequence view can jump between changed blocks with
  `prev` / `next` (and `top` to return): the view parks on the chosen hunk.
- The "Path probing" finding now names where the probed file was finally
  found, when a later call of the same basename succeeded.
- The Summary's slowest list keeps waiting calls (futex, poll, sleep) in a
  separate list, hidden unless the `waiting` toggle asks for them: they are
  usually the longest but rarely the interesting ones.
- The `cat:` / `category:` filter field matches the syscall family (`io`,
  `file`, `memory`, `process`, `sync`, `network`), backed by one shared
  `model::category` used by the timeline legend, the colours and the query.
- A "Futex contention" section in the Summary: every contended futex address
  with its waits, threads and total time; clicking a row filters the events
  to that address.
- When the trace text also contains strace's own `-c` table, the Summary
  compares it with the computed call counts and names every disagreement
  (instead of silently showing two different numbers).
- A `copy` button next to "What stands out" copies the findings as text, for
  pasting into a bug report.
- A leading `?` in the filter searches without narrowing the table:
  matching rows are highlighted, `n`/`N` jump between them and the counter
  shows the match position.
- Two more "What stands out" findings: calls that never returned (a
  possible hang) and permission denials grouped by syscall.
- The FAQ covers strace's microsecond duration precision, inline `(?i)`
  regexes and the reserved `[`/`]` keys.
- A "Network" section in the Summary: connect/accept endpoints with their
  results, failed network calls, and DNS query names decoded from the
  resolver buffers.
- A "File I/O" section in the Summary: bytes read and written per path,
  summed from the return values of read/write (and their families) on the
  `-y`-annotated descriptors.
- A "What stands out" section in the Summary: plain-word findings (waiting
  share, ENOENT path probing, EAGAIN loops, mmap churn, clock calls that
  missed the vDSO, the slowest syscall by time), computed once per trace
  generation.
- The detail pane shows a hex + ASCII dump of the buffer argument of the
  data-carrying syscalls (read, write, send/recv, getdents64, ...).
- Thread names set with `prctl(PR_SET_NAME)` label the timeline lanes and
  the per-thread sections of the Summary.
- `[` and `]` jump between the events that name the same file descriptor
  (the annotated one, else the fd argument, else an open's return value).
- The Summary panel copies its table in `strace -c` format (`copy -c`), so
  a run can be compared with strace's own summary.
- A `syslumen-git` PKGBUILD draft under `packaging/archive/aur/` (archived:
  AUR upload needs the maintainer's account) and a release-workflow step
  that publishes to crates.io only when the token secret is set.
- A workspace: `w` (or the palette) opens another window, so several traces
  are open at once, each with its own filter, selection and tabs.
- The Diff tab keeps several comparison traces open at once and switches
  between them with chips; `--compare` is repeatable.
- A benchmark regression check: `benches/check_regression.py` compares the
  parser benches with `benches/baseline.txt`, run weekly (advisory) by the
  `Bench` workflow.
- An optional `file` column (off by default, enabled in Settings) shows which
  merged trace each event came from.
- The table columns can be shown, hidden and reordered from Settings; a
  hidden column gives its width to the rest.
- Stdin is streamed into the GUI: a pipe that is still being written keeps
  appending to the open trace (the CLI still reads it in one go).
- Sorting takes a second key: shift-click a column header (it shows `^2`/`v2`)
  and the filter history restores both keys.
- The detail pane decodes numeric signal arguments and access(2) modes as
  well as open flags.
- Rows support a multi selection (ctrl-click toggles, shift-click extends);
  `y` copies every selected line and `b` bookmarks them all.
- Right-clicking a row opens a menu: bookmark, copy the raw line or the
  arguments, filter by pid or syscall (Escape or a click elsewhere closes it).
- Dragging a range on the timeline filters to it; a short drag still selects
  the nearest event.
- The timeline zooms with the wheel around the cursor: the time under the
  pointer stays put (pinch is not exposed by gpui 0.3.0).
- The filter language supports `or`, `not`, parentheses and numeric
  comparisons (`duration>1000`, `pid=1234`; duration is in microseconds).
- `perf trace` one-line output is detected and parsed (`perf.rs`), with its
  duration, pid and errno text.
- An end-to-end follow test appends to a file and asserts the table grows.
- The exporters moved into the library (`model::export`) and the fuzz target
  now exercises every export format.
- The filter history (alt+left / alt+right) also restores the table sort.
- A command palette (ctrl+k) with fuzzy search over the actions: switch
  tabs, toggle the filters and follow, reset the filter, open a trace,
  export, settings, help and the welcome screen.
- A "Follow system" theme option reads the desktop color scheme
  (`gsettings color-scheme`) at launch and when it is switched on.
- The Summary tab detects retry loops: the same failing call (pid, syscall
  and errno) repeated three or more times in a row, longest first, each row
  jumping to the first event of the run.
- The Summary tab lists the calls still open at the end (never resumed)
  and counts resumes without an open call; each row jumps to the event.
- The process tree in the Summary tab shows how many signals each pid got
  and marks the ones that exited.
- The Summary table sorts by calls, total time, p95 or errors (click a
  header, click again for the other direction) and a chip cycles how many
  rows it shows (10 / 40 / 100 / all).
- The flame graph has an icicle toggle (root at the bottom), can colour
  frames by module instead of depth, and the search box narrows frames.
- The Diff tab can show only the syscalls that differ, the search box
  narrows its rows by syscall name, and the diff exports as JSON.
- Clicking a flame frame zooms into its subtree; a "reset zoom" chip in the
  header goes back to the whole graph.
- The Summary tab can export itself as JSON (via the save dialog) and each
  syscall row has a copy action.
- Hovering a flame frame shows its name, module, time and share of the
  total in the header readout.
- Timeline legend entries toggle their category: clicking "sync" (or any
  other group) hides those events and dims the entry.
- The detail pane has an "open" button when the call touched an absolute
  path; it hands the file to the desktop's default application.
- `restore_last` now brings back the tab and the filter too, not only the
  file (the last view is stored in `last_session`).
- Filter history: alt+left / alt+right (or the arrows beside the search box)
  go back and forward through the applied filters.
- The Summary tab has a "Time per executable" table (total time and calls,
  grouped by the process name from execve, cached per trace generation).
- The scroll position is remembered per file and restored when the file is
  opened again.
- Calls at or above the trace's p99 are highlighted in the duration column
  (the percentile is sampled on huge traces so it stays cheap).
- Recent files can be pinned (kept through the 8-entry cap and "clear"),
  removed one by one, or cleared from the welcome screen.
- Each detail-pane field copies its value on click, Enter or Space.
- Timeline lane labels show the process name from execve next to the pid.
- The window position is restored on launch, not only its size
  (`window_x` / `window_y` in the config).
- Follow mode only jumps to the newest event while the list is at the
  bottom: scrolling up pauses the jump, scrolling back resumes it.
- `g` / `G` jump to the first / last event and page up / page down move 20
  rows, next to the existing `j` / `k` and arrow keys.
- `--export <FORMAT> <FILE>` writes the trace as CSV, JSON, Markdown, HTML or
  Chrome trace JSON from the command line and exits (`-` prints to stdout).
- Settings can be exported to and imported from a JSON file (Settings ->
  Settings file), so a configuration can be backed up or shared.
- `docs/configuration.md` documents every config field and the palette
  override format.
- The Summary tab lists unparsed lines with the reason each one failed
  (bounded to the first 10k), instead of only counting them.
- `--filter <QUERY>`, `--errors` and `--min-duration <US>` open the GUI with
  that filter already applied.

### Added

- An Extra large text size, an About section in Settings (version, license,
  repository) and a "Reset all settings" action.
- A search box in Settings that filters the sections by title.
- A colour-blind safe theme using the Okabe-Ito hues (Settings -> Theme).
- Large traces are parsed on every core: each chunk is parsed independently
  and unfinished/resumed pairs split across chunks are rejoined afterwards
  (133 MB: 0.9 s -> 0.6 s end to end on this machine, ~2x for the parse alone,
  which is memory bound). The parallel result is checked field by field
  against the sequential parser on fixtures and 200 random line soups.

### Added

- When the open file changes on disk (and follow is off) a bar offers
  Reload or Ignore; the size+mtime stamp is checked each frame.
- Numeric open/openat flags in the detail pane are decoded into their
  `O_*` names (e.g. `0x241` -> O_WRONLY|O_CREAT|O_TRUNC).
- The Summary tab attributes wall time: how much was spent waiting in
  futex/poll/epoll/sleep/wait calls versus working, with the percentage.
- The Summary tab shows descriptor lifetimes: when each fd was opened,
  when it closed (or "still open"), longest-lived first, from the -y
  replay. Reuse of an fd number ends the old lifetime.
- Each syscall row in the Summary draws its latency distribution as a
  small bar per log2 histogram bucket, next to p95.
- The process tree also shows each pid's total time and error count (the
  aggregates are part of `model::proctree` now).
- The summary export writes an HTML table when the chosen file ends in
  `.html` (JSON otherwise).
- Dropping files on a window that already shows a trace asks whether to
  replace or merge them (merge keeps the open trace and adds the new
  events in time order; the 4 GB span guard still applies).
- A GPUI test renders every tab at a 2x scale factor, so the High-DPI
  layout is checked on each run.
- The process-tree, fd and flame aggregations live in the library
  (`syslumen::model::{proctree, fds, flame}`), so the robust fuzz target
  covers them.
- The README has a walkthrough with a real strace command and its real
  `--summary` output.
- Keyboard focus is consistent: every focusable control keeps the accent
  ring, including the Summary rows that used to replace it with a plain
  background.
- The library API is fully documented and `#![warn(missing_docs)]` now
  guards it.
- Logging has error/warn/info/debug levels (`SYSLUMEN_LOG`) and can be
  appended to a file with `SYSLUMEN_LOG_FILE`; every line carries its level.
- CI pins its GitHub Actions by commit SHA, runs Miri over the model and
  fails when line coverage drops below 72% (currently 76.1%); a weekly job
  runs mutation testing on the library.

### Fixed

- Following a trace no longer counts a line twice when the file ended in
  the middle of a line: the partial tail is re-parsed only once complete
  (found by the new `robust` fuzz target).
- The strace log directory is removed by a drop guard, and leftovers from a
  killed run are swept on the next run.
- A corrupt config file is moved aside (`config.json.broken`) instead of being
  silently ignored, and the config is written with mode 0600.
- `run under strace` keeps 256 argument characters (`-s 256`) instead of the
  strace default of 32.
- Long paths and argument blobs in the detail pane get soft wrap points, so a
  narrow pane wraps them instead of clipping.
- Empty states for the timeline and summary tabs.
- The recent-files list on the welcome screen shows the name and the path.
- Tabbing into the event table selects the focused row (also Enter or Space),
  and the events list exposes the visible count to screen readers.
- A GPUI test drags a column handle; another clicks a Settings chip.
- Export as Chrome trace-event JSON (read by chrome://tracing and Perfetto),
  alongside CSV, JSON, Markdown and HTML.
- The Summary tab replays the `-y` annotations into the open file descriptors
  per thread (last known path, kept after exit), marks threads that exited with
  descriptors still open and lists the files opened more than once.
- The Diff tab aligns both traces (bounded Myers LCS) and lists the changed
  events with the unchanged runs collapsed; `--compare <FILE>` loads the
  comparison trace from the command line.
- The Summary tab shows the process tree inferred from clone/fork return
  values, with each process's executable and event count.
- Opening a large trace shows a progress bar and can be cancelled; the parse
  cooperates through `ParseControl` (also exposed in the library API).
- A Flame tab renders the `strace -k` call stacks as a flame graph weighted by
  syscall duration (empty state when a trace has no stacks).
- The detail pane lists `-k` stack frames and resolves them to `file:line`
  with addr2line when the module has DWARF info (cached per frame).

### Changed

- `src/app/mod.rs` (3487 lines) split into focused modules: columns, diff,
  export, follow, input, keymap, query, settings_ops, trace_ops, widgets.
- `Settings` grouped into window, table and colors sub-structs (still stored
  flat in the config file).
- A narrowing filter reuses the previous filter pass instead of rescanning
  the whole trace; the filter bar no longer clones the trace or the query.
- The help panel scrolls instead of clipping on short windows.
- The help, export, settings overlays carry tooltips on their controls.
- The timeline finds the hovered event by binary search.
- The docs screenshots are regenerated from the current build.
- One `TraceCache` replaces the per-view generation fields, notes are shared
  behind an `Arc`, and the visible index is pre-sized.
- The flame graph and the diff are computed on the background executor instead
  of blocking the first frame of their tab.

### Added

- `docs/faq.md` answers common capture, display, export and configuration
  problems, and the README links it.
- Releases attach a CycloneDX SBOM (`packaging/sbom.py`).
- The HTML export highlights the rows matched by its in-page filter, and
  `docs/exports.md` documents every export format with examples.

### Fixed

- Export says why it cannot run instead of opening the menu (and writing an
  empty file) when no event is visible.
- An open modal occludes the window behind it, so background rows no longer
  show tooltips over the overlay.
- The header no longer keeps the previous file's directory after going home.
- The args column cannot be dragged below its minimum width.
- Modifier-only keys are no longer captured as shortcuts.
- `--summary --json` accepts `--json` before the file name.
- Merging several files on the command line is rejected above 4 GB instead of
  truncating spans.
- The `run under strace` log lives in a private temp directory.
- Durations saturate instead of wrapping in the summary.
- Unit tests use one config file per test thread.

### Removed

- `mutants.out/` and `mutants.out.old/` mutation-test scratch output from the
  repository (they stay on disk, now ignored).

**Private development series** (pre-public; kept for reference)

## [0.5.23] - 2026-12-19

### Changed

- Buttons share one color role, and the Settings editor now offers only accent,
  button, error and warning instead of every palette role.

## [0.5.22] - 2026-12-19

### Added

- A Colors section in Settings: every palette role can be recolored, and the
  overrides persist in the config file.

## [0.5.21] - 2026-12-19

### Added

- The args column has its own width and resize handle.

### Fixed

- A column drag now normalizes the widths to the window first, so the column
  follows the cursor instead of jumping the other way.
- The file name in the header is shown in full contrast with its directory.

## [0.5.20] - 2026-12-19

### Fixed

- Table rows are full width. They used to size to their content, so each row
  put result and duration at a different x depending on the args length.

## [0.5.19] - 2026-12-19

### Fixed

- Column widths are fitted to the window at render time, so the args column
  keeps a readable minimum (its header can no longer collapse) and the right
  columns stay reachable after the window shrinks.
- The time and args cells truncate instead of wrapping onto a second line.

## [0.5.18] - 2026-12-19

### Fixed

- The table header and rows now share the same column geometry: the header
  cells lost their extra padding and the args cell can shrink like the rows,
  so result and duration stay aligned while a column is dragged.

## [0.5.17] - 2026-12-19

### Fixed

- Column resizing no longer squeezes the args column away: each column is
  capped by the window width, the drag handle is visible, and dragging does not
  also sort the column.

## [0.5.16] - 2026-12-18

### Added

- A custom minimum-duration input next to the duration chip.
- The detail pane can be dragged and reset (Settings -> Table -> Reset panel
  layout).
- Reset buttons for column widths and the whole table in Settings.
- A caret marks the note field while it is focused.

### Changed

- The detail buttons (star, copy, close) are colored by meaning.

## [0.5.15] - 2026-12-18

### Changed

- The header drops the product name, puts `home` first and shows events,
  syscalls, errors and unparsed as colored pills.
- Header buttons are colored by meaning (open blue, settings purple, help green).
- The pid and result columns are right aligned, matching duration.
- The Settings window is capped to the screen and its content scrolls.

### Removed

- The export format section in Settings; the Export menu picks the format.

## [0.5.14] - 2026-12-18

### Changed

- Settings chips are keyboard reachable, so Tab cycles inside the modal.

## [0.5.13] - 2026-12-18

### Changed

- Focus is trapped in an open modal: background tabs, buttons and chips leave
  the tab order.
- The event table uses a roving tab index: only the selected row is in the tab
  order and it shows a focus ring.

## [0.5.12] - 2026-12-18

### Changed

- The filter chips carry semantic colors (errors red, duration amber, bookmarks
  purple, notes teal, follow green, export blue) instead of one muted tone.

### Changed

- The footer shortcut hints are gone. Settings -> Keyboard shortcuts lists every
  global shortcut and lets you rebind it: click a key, press any key (Esc
  cancels, reserved keys are ignored).

## [0.5.11] - 2026-12-18

### Added

- A `home` button returns to the welcome screen.
- The `Export` button opens a menu to pick CSV, JSON, Markdown or HTML for that
  export (the format in Settings stays the default).

### Fixed

- Typing in the note field no longer triggers the global keyboard shortcuts.

## [0.5.10] - 2026-12-18

### Added

- Table column widths can be dragged from the header edges and are remembered
  in the settings.
- A GitHub Actions workflow builds and publishes the release assets for every
  `v*` tag.

### Fixed

- Unit tests use a temporary config file, so running them never changes the
  user's real settings.

## [0.5.9] - 2026-12-18

### Added

- Hovering the timeline shows the event under the cursor (time, syscall,
  duration) in a readout line.

## [0.5.8] - 2026-12-18

### Added

- p95 latency per syscall in the Summary tab (approximate, from a log2
  histogram that keeps memory flat on huge traces).

## [0.5.7] - 2026-12-18

### Added

- High-contrast theme as a third palette (Settings -> Theme).
- Parser test for epoch (`-ttt`) timestamps and `-yy` fd annotations.

## [0.5.6] - 2026-12-18

### Added

- `y` copies the selected raw trace line to the clipboard.
- `deny.toml`; CI now runs `cargo deny check` (advisories, licenses, banned
  crates and sources) instead of `cargo audit`.

## [0.5.5] - 2026-12-18

### Added

- The Summary tab lists the ten slowest calls and the errors grouped by errno;
  both are clickable and update incrementally while following a trace.

### Fixed

- Derived views (summary extras) are computed for the initial trace opened from
  the command line, not only after opening another file.

## [0.5.4] - 2026-12-18

### Added

- Errno names in the detail pane carry a short description (for example
  `ENOENT - No such file or directory`).
- SECURITY.md, CODE_OF_CONDUCT.md, issue and pull request templates, and a
  ROADMAP.
- An MSRV job in CI that builds the library on Rust 1.100.

## [0.5.3] - 2026-12-18

### Added

- HTML export: a self-contained report with an in-page filter that can be
  opened in any browser and shared.

## [0.5.2] - 2026-12-18

### Added

- `strace -k` stack lines are folded into the syscall event they belong to
  instead of counting as unparsed lines.

## [0.5.1] - 2026-12-18

### Fixed

- Traces with invalid UTF-8 bytes open with replacement characters instead of
  being rejected (mmap falls back to a lossy copy).

## [0.5.0] - 2026-12-18

### Fixed

- An open modal now owns the keyboard: shortcuts no longer change state behind
  it and Escape always closes it.

### Changed

- The GUI is an optional `gui` feature (enabled by default), so the library
  builds and tests without GPUI; docs.rs documents the library only.
- CI builds and tests the library without the GUI.

### Added

- Light theme, switchable in Settings; every color now comes from one palette.

## [0.4.1] - 2026-12-18

### Added

- Filter chips are Tab-focusable and activate with Enter or Space.
- The window title follows the open trace.
- A short status line confirms an export.
- `--summary` reads from stdin when no file is given and stdin is piped.

## [0.4.0] - 2026-12-18

### Changed

- CSV, JSON and Markdown exports are streamed to the file from the background
  executor instead of being built as one large string on the UI thread.
- Window size is remembered; settings writes are debounced and flushed on exit.
- `--summary --json` prints machine-readable output.
- `n` focuses the note field; the search, command and note fields expose text-field roles.
- README badges and a `cargo audit` step in CI.
- Every filter action has a keyboard shortcut (`e`, `d`, `x`, `f`, `o`, `s`, `h`);
  tabs and header buttons are Tab-focusable with a focus ring and Enter/Space activation.
- Field filters (`pid:`, `syscall:`, `path:`, `errno:`), `re:` regular expressions
  and `-term` exclusion.
- Clicking the timeline selects the event nearest in time.
- Clicking a summary row filters the events table by that syscall.
- GPUI keystroke interaction test.
- Confirmation before opening traces above 1.5 GB.
- Diff tab reports the first event where the two traces diverge.
- Following a growing trace updates the summary and visible list incrementally
  instead of rebuilding them from every event.
- Indonesian README (`README.id.md`).

### Changed

- Release profile with thin LTO, one codegen unit and stripped symbols:
  binary 39.5 -> 24.9 MB, parse about 10% faster, lane grouping about 37% faster.

## [0.3.1] - 2026-12-18

### Added

- Published on crates.io: `cargo install syslumen`.
- The man page ships in the tarball and with `install.sh`.

### Fixed

- Settings are written atomically, so a crash or a second instance cannot
  leave a truncated config behind.
- A panic now appends to `~/.local/state/syslumen/crash.log` before the usual
  message.

### Fixed

- The parser no longer panics on malformed timestamps or a missing return value.
- Merging traces whose combined size exceeds 4 GB is rejected with a clear message.

## [0.3.0] - 2026-12-18

### Added

- Recent files on the welcome screen, recorded for both CLI and UI opens.
- Empty state when a filter matches no events.
- Man page (`docs/syslumen.1`); the desktop entry now accepts several files.
- Filter keystrokes are debounced so very large traces filter once.
- Export as CSV, JSON or Markdown; the format is a setting.
- Run a command under strace from the welcome screen or with `--run`.
- Live tail parses only the appended bytes instead of the whole file.
- Per-event notes, persisted per trace, with a notes-only filter.
- Opt-in logging with `SYSLUMEN_LOG=1` (or `debug`).
- Headless GPUI smoke test that renders every tab.
- `render()` split into header, filter bar, tab bar and footer.
- Typed `AppError` for the banner instead of plain strings.
- The GPUI smoke test now asserts filtering, sorting and CSV export too.

### Fixed

- CSV exports neutralize spreadsheet formulas (`=`, `+`, `-`, `@`).
- `--help` and `--version` print usage instead of being treated as paths;
  unknown options exit with code 2.
- Files above 4 GB are rejected instead of silently overflowing 32-bit spans.

## [0.2.0] - 2026-12-18

### Added

- Live tail with `--follow`: the trace reloads as the file grows.
- Multi-file merge: `parse_many`, several CLI paths, multi-select in the open
  dialog and drag and drop of multiple traces.
- Diff tab that compares per-syscall call counts, time and errors against a
  second trace.
- Bookmarks (`b` or the star button) and a bookmarks-only filter.
- Reusable saved filters, persisted in the settings file.
- Timeline density aggregation for traces with more calls than pixels.
- Scrollable detail pane.
- Parser benchmarks with Criterion.
- Memory-mapped parsing for single-file opens; the 512 MB limit is gone.
- `perf script` and `ftrace` syscall formats, detected automatically.
- `strace -r` relative timestamps are accumulated, and padded pid fields are accepted.
- Trace input from stdin (`-`), so journald, SSH, Docker or HTTP output can be piped in.
- Larger click targets and keyboard-shortcut metadata for accessibility.
- Captioned tour video (`docs/tour.mp4`).
- Accessibility roles and labels for tabs, buttons and event rows.
- Desktop icon, `.desktop` entry, install script and release tarball script.

## [0.1.0] - 2026-12-18

### Added

- `strace` line parser for `-f -tt -ttt -T -y` output, including
  `<unfinished ...>` / `<... resumed>` pairing and padded return separators.
- Span-based event model that keeps the original text in memory once.
- Syscall summary aggregation (count, total duration, errors).
- GPUI desktop UI: virtualized event table, detail pane, filters (text, errors
  only, minimum duration), per-thread timeline canvas with zoom and pan, and a
  summary tab.
- Welcome screen with the bundled demo trace.
- Drag and drop of trace files onto the window.
- Open and export dialogs through the XDG desktop portal.
- Tooltips on every control and an in-app help panel.
- `syslumen --summary <file>` headless mode.
- `--tab` and `--sort` command line options.
- Unit and integration tests over real captured traces, plus property tests.
- MIT license, README, screenshots and CI workflow.
