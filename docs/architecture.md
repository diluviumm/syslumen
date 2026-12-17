# Architecture

Syslumen is a single Rust binary with a small library core and a GPUI desktop
front end.

```
src/
├── main.rs            CLI entry: --summary, --tab, --sort, or launch the GUI
├── app.rs             GPUI view: state, filters, table, timeline, summary, help
├── lib.rs
└── model/
    ├── event.rs       Span, Event, Ret, EventFlags, ParseStats, Trace
    ├── parser.rs      strace line grammar and unfinished/resumed pairing
    └── summary.rs     per-syscall aggregation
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

Unknown lines increment `ParseStats::unparsed`; they never abort parsing. The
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
| 115 MB | 975,000 | 398 ms | 300 MB |

Micro-benchmarks (`cargo bench --bench parser`, release build):

| Workload | Time |
|---|---|
| parse 100k lines | 25.2 ms |
| summary over 100k events | 2.4 ms |
| lane grouping over 100k events | 1.4 ms |

## Known limits

- Timestamps are required (`-tt` or `-ttt`); `-r` relative timestamps are not
  interpreted yet.
- A single trace file is memory-mapped (`TraceText::Mapped`); merging several
  files copies them into one owned buffer.
- Only Linux is targeted.
