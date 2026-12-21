# Architecture

Syslumen is a single Rust binary with a small library core and a GPUI desktop
front end.

```
src/
├── main.rs            CLI entry: --summary, --tab, --sort, --follow, --compare,
│                      --filter, --errors, --min-duration, stdin
├── lib.rs             library root (model + shared types, fuzzed)
├── log.rs             structured logging with levels and an optional log file
├── run.rs             run strace as a child and stream its log
├── settings.rs        settings structs shared by the app and the CLI
├── app/
│   ├── mod.rs           app state, root view and the app tests
│   ├── cache.rs         derived values, rebuilt per trace generation
│   ├── chrome.rs        header, tabs and the filter bar
│   ├── columns.rs       column-width fitting and drag limits
│   ├── detail.rs        event detail pane
│   ├── diff.rs          comparison rows and the aligned sequence diff
│   ├── export.rs        CSV, JSON, Markdown, HTML and Chrome trace export
│   ├── flame.rs         flame tab: zoom, search, icicle, tooltip
│   ├── follow.rs        live-follow polling and incremental append
│   ├── help.rs          help panel and the export menu
│   ├── input.rs         keyboard, mouse and selection handling
│   ├── keymap.rs        default shortcuts and reserved keys
│   ├── palette.rs       command palette (fuzzy action search)
│   ├── settings_ops.rs  settings view and state, bookmarks, notes, filters
│   ├── summary.rs       summary tab (aggregates, processes, fds, unparsed)
│   ├── symbols.rs       addr2line resolution of -k stack frames
│   ├── table.rs         virtualized event table
│   ├── theme.rs         dark, light, high-contrast and colour-blind palettes
│   ├── timeline.rs      per-thread timeline canvas
│   ├── trace_ops.rs     opening, filtering and updating a trace
│   ├── tests.rs         the app tests (kept out of mod.rs)
│   ├── welcome.rs       welcome screen, command input, recent files
│   └── widgets.rs       shared small view helpers
└── model/
    ├── mod.rs         module root
    ├── event.rs       Span, Event, Ret, EventFlags, ParseStats, Trace, TraceText
    ├── category.rs    syscall families (io, file, memory, process, sync, network)
    ├── export.rs      CSV, JSON, Markdown, HTML and Chrome Trace exporters
    ├── diff.rs        per-syscall diff rows and the aligned sequence diff
    ├── insights.rs    plain-word findings and futex contention
    ├── net.rs         network activity (peers, failures, DNS names)
    ├── payload.rs     buffer arguments: C escapes decoded, hex dump
    ├── parser.rs      strace line grammar, unfinished/resumed pairing, parallel chunks
    ├── perf.rs        perf script / ftrace enter-exit pairing
    ├── stack.rs       -k stack frame parsing
    ├── summary.rs     per-syscall aggregation
    ├── fds.rs         open file descriptors replayed from -y annotations
    ├── flame.rs       flame graph aggregation of the -k call stacks
    ├── proctree.rs    process tree from the clone/fork returns
    └── query.rs       filter query language (boolean, fields, comparisons)
```

## Parsing model

The trace text is kept once in `Trace::text`. Every parsed field is a `Span`
(byte offset plus length) into that text, so a million events do not allocate a
million strings. Arguments are parsed lazily when the detail pane shows them.

The parser accepts both pid prefixes used by strace (`[pid 1234]` and a bare
`1234 `), time-of-day and epoch timestamps, and return values with arbitrary
padding (`)    = ?`). An `<unfinished ...>` line creates an event and registers
it per thread; the matching `<... name resumed>` line fills in the tail
arguments, return value and duration on that same event instead of adding a
duplicate.

perf/ftrace input is routed to a second parser: `sys_enter_X` lines become events
and the matching `sys_exit_X` line fills in the return value and duration per
pid.

Unknown lines increment `ParseStats::unparsed`; they never abort parsing.
strace escapes newlines inside arguments, so one syscall is always one line;
no continuation handling is needed (verified: 0 continuation lines in real
traces, 51/51 parsed). The
invariant `lines == parsed + unparsed` is checked by property tests.

## UI model

`SyslumenApp` owns the trace and a precomputed `visible: Vec<u32>` index. Any
filter or sort change rebuilds that index once; rendering only walks the rows
the virtualized list asks for. The timeline groups visible events into lanes by
thread and draws at most a bounded number of blocks per frame.

Parsing of a newly opened file happens on the background executor so the UI
stays responsive; the view is updated through a weak entity handle when it
finishes.

## Performance

Measured on a 16-core machine, release build, `--summary` (full parse plus
aggregation):

| Trace | Lines | Parse time | Peak RSS |
|---|---|---|---|
| 133 MB | 1.47M | 0.6 s | 383 MB |

Memory grows linearly with the file: with `--summary` on synthetic traces, a
100 MB trace (1.07M events) peaks at 296 MB RSS in 1.7 s and a 200 MB one
(2.13M events) at 585 MB in 3.2 s. That is about 2.9x the file size - the
mmapped text plus roughly 190 bytes per event - so the 1.5 GB warning
threshold means about 4.4 GB of RAM and the 4 GB span limit about 12 GB.
The GUI adds the visible index and lanes (8 bytes per event) on top.

Release profile: `lto = "thin"`, `codegen-units = 1`, `strip = true`. Measured on
this machine: binary 39.5 MB -> 24.9 MB, parse 100k lines 34.9 -> 31.4 ms,
summary 3.14 -> 2.70 ms, lane grouping 1.48 -> 0.94 ms.

Micro-benchmarks (`cargo bench --bench parser`, release build):

| Workload | Time |
|---|---|
| parse 100k lines | 25.2 ms |
| summary over 100k events | 2.4 ms |
| lane grouping over 100k events | 1.4 ms |

`benches/check_regression.py <bench.log>` compares a run with
`benches/baseline.txt` (25% tolerance by default); the weekly `Bench`
workflow runs it as an advisory check because shared runners are noisy.

## Known limits

- Timestamps are required (`-tt`, `-ttt` or `-r`); lines without one cannot be
  placed in time.
- Multi-line syscall arguments are not stitched into one event yet.
- A single trace file is memory-mapped (`TraceText::Mapped`); merging several
  files copies them into one owned buffer.
- Only Linux is targeted.
- Tooltips appear on hover only: GPUI has no focus-triggered tooltip, so keyboard
  users rely on the always-available help panel (`?`) and the footer shortcuts.
- The AppImage does not bundle system graphics libraries (Vulkan, Wayland/X11).

## Unsafe code

Two blocks, both in the model (reviewed 2026-12-19):

- `memmap2::Mmap::map` in `parse_file`. The mapping is read-only. The
  documented hazard is another process truncating the file while it is open,
  which is inherent to mmap; follow mode copies the text to owned memory
  before appending, and a single open never writes to the file.
- `str::from_utf8_unchecked` in `TraceText::as_str`. Only `parse_file` builds
  the mapped variant, and only after `std::str::from_utf8` validated the bytes
  (an invalid file falls back to a lossy owned copy, covered by
  `parse_file_accepts_invalid_utf8`).
