# Changelog

All notable changes to Syslumen are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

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
