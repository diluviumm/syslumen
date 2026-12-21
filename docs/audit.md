# Syslumen audit - open findings

Living list from the review loop. `[x]` shipped, `[ ]` queued, `[?]` needs a
decision from Mael. Releases are on `diluviumm/syslumen-staging`.

## QA

- [x] 62 tests green (lib, app/UI, CLI, parser, properties, run), clippy 0,
      fmt clean, `cargo deny check` clean.
- [x] A GPUI test drags the time-column resize handle with
      `simulate_mouse_down/move/up` and asserts the width grew (`test-support`
      is already a dev-dependency, so element bounds are available).
- [x] All `docs/*.png` screenshots regenerated from the current build (1400x900,
      dark theme, demo trace); `tour.mp4` is rebuilt from them on every tag.
- [x] A GPUI test clicks the "Large" text-size chip in Settings and asserts it
      applies (and persists) the value.

## Performance

- [x] `palette()` skipped the override lock when nothing is overridden.
- [x] `render_filter_bar` no longer clones the trace (only the focus
      handle); labels are formatted in place.
- [x] Filtering is incremental: `apply_filter` reuses the previous visible
      list when the query can only narrow it (`query_refines`, guarded by
      `trace_generation`), with tests comparing it to a full rebuild.
- [x] Memory scales linearly: 100 MB -> 296 MB RSS, 200 MB -> 585 MB
      (about 2.9x the file), so 1.5 GB needs ~4.4 GB and 4 GB ~12 GB. The
      4 GB span guard has its own test. Recorded in docs/architecture.md.

## Accessibility

- [x] Roles and labels on rows, inputs and the table; focus trap in modals;
      roving tab index on rows; keyboard-reachable Settings chips.
- [x] Tabbing into the table selects the focused row (Tab, Enter or Space on
      a row), so the detail pane follows keyboard focus too.
- [ ] Screen-reader announcement when the filter changes the visible count.
      Blocked: gpui 0.3.0 exposes no live region. The count is part of the
      events list accessible label ("Events, N of M shown") instead.
- [x] Contrast of text, muted and error on the background is asserted for
      every theme (WCAG AA) by a test in `theme.rs`.

## UI / UX

- [x] Header redesigned (no product name, home first, stat pills).
- [x] Settings capped to the screen, colour editor, shortcut editor.
- [x] Column drag matches the cursor; args is resizable; reset buttons.
- [x] Detail pane wraps long raw lines and arguments (`soft_wrap`).
- [x] Empty states for the timeline and summary tabs.
- [x] The welcome screen lists recent files as full-width rows (name + path).
- [x] Chip colours stay one `button` colour (Mael, 2026-12-19).

## Developer

- [x] One palette (`theme.rs`), one settings struct, one keymap.
- [x] `src/app/mod.rs` is ~2700 lines; split state, actions and views further.
      The 2032-line test module moved to `src/app/tests.rs`; `mod.rs` is now
      ~1050 lines (state + root view).
- [x] `Settings` grouped into `WindowSettings`, `TableSettings` and
      `ColorSettings` (flattened, so the config file keeps its flat keys).
- [x] `docs/configuration.md` documents every config field.

## Security / robustness

- [x] No shell execution; paths are opened with std APIs only.
- [x] Release workflow signs the tag build; install script verifies SHA256SUMS.
- [x] `cargo +nightly fuzz run parse`: 759k runs over the corpus plus 292k
      runs seeded with truncated strace lines, no crash. The two crash
      artifacts from the earlier session no longer reproduce (fixed since).
- [x] `tests/robustness.rs` feeds truncated lines, absurd numbers and odd
      escapes to the parser and the summaries.

## Packaging / docs

- [x] Release workflow builds the tarball, AppImage and `tour.mp4` on every tag.
- [ ] crates.io is rate limited today (0.5.23 not published yet).
- [x] Already covered: the README documents the config path, the rebindable
      shortcuts and docs/configuration.md; the man page FILES entry names the
      config file, shortcuts and the Settings screen.
- [ ] AUR package? `[?]` - only if Mael wants it.

## Round 2 - full read-through (2026-12-19)

Fresh pass over every source file, test, doc and packaging script.

- [x] README and README.id still show the old performance table; update it
      with the measured 100/200 MB numbers.
- [x] README roadmap repeats ROADMAP.md and lists closed items (multi-line
      args). ROADMAP still lists "resize table columns", already shipped.
- [x] README `--tab` example omits `diff`.
- [x] CHANGELOG `[Unreleased]` does not mention this session's changes.
- [x] `--tab` error text in main.rs omits `diff`.
- [x] `syslumen a.log b.log` has no 4 GB guard before `parse_many`, so spans
      would silently truncate (the GUI guards this, the CLI does not).
- [x] `parse_many` casts the combined length to u32: document the limit.
- [x] `run.rs` writes its strace log to a predictable path in the temp dir;
      use a private unique directory.
- [x] The args column can be dragged below `ARGS_MIN_WIDTH` (resize_by clamps
      to the generic minimum).
- [x] `nearest_event` scans every visible event on each timeline mouse move;
      binary search when the list is in time order.
- [x] The Help panel clips its content on short windows (no scroll).
- [x] `capture_key` accepts modifier-only keys ("shift", "control") as
      shortcuts.
- [x] `--summary --json` only works with `--json` after the file.
- [x] The "Reset colors" chip looks active when no color is overridden.
- [x] Unit tests share one temporary config path, so parallel tests write the
      same file.
- [x] `NameAgg::record` adds durations with `+=`: saturate instead.
- [x] `render_header` clones the whole summary on every frame.
- [x] `mutants.out.old/` is tracked in git (mutation-test scratch output).
- [x] The release tarball misses docs/configuration.md and README.id.md.
- [x] Many clickable controls are not tab stops (detail star/copy/close,
      export formats, recent files, summary rows, modal close buttons, color
      chips and swatches, key chips, compare buttons).

## Round 3 - loop (2026-12-21)

Fresh pass driven by the competitor/UX research: strace-tui, strace-viewer
(streaky), the Chris Collins viewer, LogRocket's filter-UX guide and two
strace workflow articles.

- [x] `[`/`]` jump between the events of one file descriptor
      (`model::fds::event_fd`: annotation, else fd argument, else open return).
- [x] Thread names from `prctl(PR_SET_NAME)` label the timeline lanes and the
      Summary thread sections, with the incremental summary kept in sync.
- [x] Hex + ASCII dump of buffer arguments in the detail pane
      (`model::payload` decodes strace's C escapes).
- [x] Header chip/pill only warn when they mean it (`0 unparsed` and the idle
      `errors only` pill are muted).
- [x] "What stands out" findings: waiting share, never-returned calls (a
      possible hang), permission denials, ENOENT probing, EAGAIN loops, mmap
      churn, clock calls that missed the vDSO, the slowest syscall.
- [x] Bytes read/written per path (from read/write return values on the `-y`
      descriptors) and a Network section (connect/accept peers, failed calls,
      DNS query names decoded from the resolver buffers).
- [x] Panic audit of every `unwrap`/`expect` outside `#[cfg(test)]`: all are
      invariant expects (a parse without a control never cancels; the query
      builder pops one node it just counted; the diff key implies a
      comparison) - no input-reachable panic.
- [x] Settings serde round-trip is already covered (`json_round_trips`, the
      flat legacy keys test), and `from_json` returns `None` on garbage.
- [x] Highlight-only search mode: a leading `?` in the filter searches
      without narrowing the table, matching rows are highlighted, `n`/`N`
      jump between the matches (wrapping), and the counter shows
      `match k/N`. The table matcher is kept separate from the search
      matcher so the two modes never blend.
- [x] Keyboard tour: every raw `on_click` outside `activate_button`
      classified. The header `home` button was click-only and now goes
      through `activate_button` (tab stop + Enter/Space); the note and
      settings-search inputs are click-to-focus on controls that are tab
      stops already; the settings chips are tab stops with Enter/Space
      handlers; the flame frames stay mouse-first (a visualisation).
- ~~Filter chips + clear-all~~: not needed. The filter bar shows the active
      query in its box and has a clear (`x`) button plus back/forward history
      (Mael's anti-duplication: chips would repeat what the box already says).

## Round 4 - loop (2026-12-21, second pass)

Fresh pass driven by new sources: the Chris Collins strace viewer feature
list, strace-tui, DAPLab stracetools, two Stack Overflow threads (visualising
strace output; mapping a contended futex to a lock) and three GPUI guides
(render batching, allocations in the render path, virtualized lists, explicit
state ownership).

- [x] Futex contention finding: waits grouped by address with the thread
      count and total time (the address-to-lock mapping itself is a userspace
      fact strace cannot see; the queue is what it can show).
- [x] `cat:` syscall family filter, with the category match moved into
      `model::category` (it existed twice in `widgets.rs`).
- [x] The embedded `strace -c` table is compared with the computed counts:
      two different numbers for the same trace is the worst failure mode.
- [x] The findings can be copied as text.
- [x] ROADMAP.md was stale (it listed finished work under Later); it now
      points to the backlog.
- [x] Render-path audit: the events table built each row's time, name and
      return text twice (cell and aria label), and the Summary cloned up to
      40 `NameAgg` per frame (each carries a 48-bucket histogram). Both now
      compute once; the timeline, detail and chrome clones are `Arc` or small
      structs only.
- [x] Waiting calls are separated in "Slowest calls" (own list, `waiting`
      toggle).
- [x] Next/previous changed-block navigation in the Diff tab
      (`prev` / `next` / `top`).
- [x] Frame-time overlay in debug builds, plus the render-path allocation
      audit (see above).
- [x] The man page was missing `--run` and `--json`; it now documents every
      CLI flag (rendered with `man -l` to check the roff).
- [x] README.id.md had drifted from README.md (10+ features missing); it now
      mirrors the English list, usage examples, exports and troubleshooting.

## Round 5 - report and docs sweep (2026-12-21)

- [x] The HTML export was an events table only; it now opens with the
      findings and the per-syscall summary (and the `strace -c` note when the
      trace has its own table), all escaped - a shared report reads on its own.
- [x] docs/architecture.md was missing four model modules
      (`category`, `insights`, `net`, `payload`).
- [x] The FAQ explains futex and the newer filter fields.
- [x] The man page examples show `--export`.

## Round 6 - fresh-perspective sweep (2026-12-21)

Perspectives: the strace-tui and strace-ui feature lists (Jane Street blog),
the GPUI virtual-list guidance, a security analyst, a release engineer and a
script user of the CLI.

- [x] Date-prefixed timestamps (`2026-12-21 10:00:00.123456`) parse like plain
      times, with a property test that the prefix never changes `t_ns`.
- [x] A "silent gaps" finding: stretches over 100 ms with no syscall finishing,
      measured from the END of the previous call (so a blocking call with `-T`
      is not a gap), skipped when the events are not time-ordered (merge).
- [x] A "credentials" finding: password/token/secret/api-key/bearer/private-key
      markers in the arguments are counted by kind and never repeated - the
      warning is safe to share, the values are not.
- [x] `fd:` filter field, reusing `fds::event_fd` (the same rule as the
      `[` / `]` jump).
- [x] `m` opens the selected syscall's man page in a modal (section 2, then 3),
      with groff overstrikes stripped and a friendly line when it is missing.
- [x] The FAQ says how to read gzipped traces (`zcat trace.gz | syslumen -`).
- [x] `--summary` prints the findings; `--summary --json` carries them.
- [x] The weekly Bench workflow ran only the parser bench while the regression
      check expects every baseline entry; it now runs all four targets, and
      the insights pass has a bench (100k events, ~33 ms).
