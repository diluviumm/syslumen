# Syslumen audit - open findings

Living list from the review loop. `[x]` shipped, `[ ]` queued, `[?]` needs a
decision from Mael. Releases are on `diluviumm/syslumen-staging`.

## QA

- [x] 62 tests green (lib, app/UI, CLI, parser, properties, run), clippy 0,
      fmt clean, `cargo deny check` clean.
- [ ] No UI test drives a real mouse drag; column and pane resizing are only
      unit-tested. A GPUI test with `simulate_mouse_down/move/up` would need
      element bounds, which this gpui build only exposes with the
      `test-support` feature.
- [ ] The screenshots under `docs/*.png` predate the header, chip and colour
      work; regenerate them.
- [ ] No test covers the Settings modal interactions (chips apply their value).

## Performance

- [x] `palette()` skipped the override lock when nothing is overridden.
- [ ] `render_filter_bar` clones the trace and re-formats several labels on
      every keystroke.
- [ ] Filtering rebuilds `visible` from scratch on each change; incremental
      filtering would help very large traces.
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
- [ ] Detail pane: the raw line and arguments can be very long; consider
      wrapping instead of horizontal squeeze.
- [ ] Empty states for the timeline and summary tabs.
- [ ] The welcome screen could list recent files more prominently.
- [?] Whether the semantic chip colours should return (they are now one
      `button` colour by request).

## Developer

- [x] One palette (`theme.rs`), one settings struct, one keymap.
- [ ] `src/app/mod.rs` is ~2700 lines; split state, actions and views further.
- [x] `Settings` grouped into `WindowSettings`, `TableSettings` and
      `ColorSettings` (flattened, so the config file keeps its flat keys).
- [x] `docs/configuration.md` documents every config field.

## Security / robustness

- [x] No shell execution; paths are opened with std APIs only.
- [x] Release workflow signs the tag build; install script verifies SHA256SUMS.
- [ ] Fuzz the parser against truncated strace lines (the property tests cover
      some invariants only).
- [x] `tests/robustness.rs` feeds truncated lines, absurd numbers and odd
      escapes to the parser and the summaries.

## Packaging / docs

- [x] Release workflow builds the tarball, AppImage and `tour.mp4` on every tag.
- [ ] crates.io is rate limited today (0.5.23 not published yet).
- [ ] `README.md` and the man page should mention the config file and keymap.
- [ ] AUR package? `[?]` - only if Mael wants it.
