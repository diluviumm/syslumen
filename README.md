# Syslumen

[![CI](https://github.com/diluviumm/syslumen-staging/actions/workflows/ci.yml/badge.svg)](https://github.com/diluviumm/syslumen-staging/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/syslumen)](https://crates.io/crates/syslumen)
[![license](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

A native syscall trace explorer for Linux, built with Rust and GPUI.
Bahasa Indonesia: [README.id.md](README.id.md). Open an
`strace` log and read it as a filterable table, a per-thread timeline and a
summary instead of a wall of text.

```
┌ Syslumen ─ trace.log ─────────────────────────────────────────────────────┐
│ 1.2M events | 1.1M syscalls | 48k errors | 0 unparsed | 3.4k paired       │
├───────────────────────────────────────────────────────────────────────────┤
│ [filter: openat          ] [errors only] [>= 100 us]   312 / 1.2M events  │
├───────────────────────────────────────────────────────────────────────────┤
│ [Events] [Timeline] [Summary]                                              │
│ time       pid    syscall     args                    result    duration    │
│ 16:50:27   209723 openat      AT_FDCWD, "/etc/ld.so…  3         4 us        │
│ 16:50:27   209726 rt_sigproc  SIG_SETMASK, [INT…      0         4 us        │
└───────────────────────────────────────────────────────────────────────────┘
```

## Why

`strace` is one of the most useful diagnostics on Linux, but its output is raw
text. Answering questions like "why does this program take 3 seconds to start",
"which file is opened over and over" or "which syscall is failing" means
grepping and losing context. Existing viewers are terminal UIs, browser pages you paste a trace into, or
heavyweight trace analyzers; Syslumen is a native desktop explorer.

## Features

- Parses `strace -f -tt -T -y` output, including `<unfinished ...>` /
  `<... resumed>` pairs and `-y` fd annotations.
- Also reads `perf script`, `ftrace` and `perf trace` syscall output (enter/exit
  pairs and one-line calls are detected automatically).
- Reads from stdin with `-`, so journald, SSH, Docker or HTTP sources can be piped in.
- Runs a command under strace from the UI (or with `--run` on the CLI) and opens the result.
- Merge several traces: pass several paths, multi-select in the open dialog or
  drop them together; they are merged in time order.
- Drag and drop a trace onto the window, or explore the bundled demo trace.
- A progress bar while a large trace opens, with a cancel button that stops
  the parse.
- Virtualized event table with time, pid, syscall, args, result and duration.
- Click a column header to sort; click again to reverse, a third time to clear.
  Drag the edge of a header to resize the column.
- Keyboard navigation: `j`/`k` or arrows to move, `[`/`]` to jump between the
  events of one file descriptor, `1`-`4` for tabs, `/` to
  filter, `m` for the man page of the selected syscall, `?` for help, `Esc` to close. Every global shortcut can be rebound.
- Filters: free text (syscall, args/path, pid), field filters (`pid:`,
  `syscall:`, `path:`, `errno:`, `cat:`, `time:`, `fd:`), `-term` exclusion, errors only, minimum
  duration; a leading `?` searches without narrowing the table (matching
  rows are highlighted and `n`/`N` jump between them).
- Detail pane with parsed args, return value, flags, a hex dump of buffer
  arguments, copy and close; `-k`
  stacks are listed there and resolved to source lines when the module still
  has debug info.
- Per-thread timeline with zoom and pan, colored by syscall category,
  labelled with the thread's own name (`prctl(PR_SET_NAME)`) when it set one.
- Flame graph of the `strace -k` call stacks, weighted by syscall duration.
- Summary of syscalls by count, total time and error count, plain-word
  findings ("what stands out": waiting share, futex contention by address,
  ENOENT probing, EAGAIN loops, silent gaps, credentials in arguments,
  mmap churn, clock calls that missed the vDSO), plus the process
  tree (from clone/fork returns), the open file descriptors replayed from the
  `-y` annotations (with leaks, repeatedly opened files and bytes
  read/written per file flagged), the network activity (connect/accept
  peers, DNS query names), and the
  unparsed lines with their reasons, and strace's own `-c` table compared
  with the computed counts when the trace contains one.
- Diff tab comparing the open trace with a second one, syscall by syscall
  and as an aligned sequence diff (LCS). `--compare other.log` loads it from the CLI.
- Bookmarks (`b` or the star button) and reusable saved filters.
- Per-event notes, saved per trace, with a notes-only filter.
- Open and export dialogs through the desktop portal; CSV, JSON, Markdown, a
  self-contained HTML report (with an in-page filter), or Chrome trace-event
  JSON for chrome://tracing and Perfetto, of the filtered events.
- Settings (theme and colors, row density, text size, tooltip delay, keyboard
  shortcuts, column widths, window size, bookmarks, notes, saved filters,
  recent files) with a search box, persisted in `~/.config/syslumen/config.json`
  - see [docs/configuration.md](docs/configuration.md).
- Tooltip on every control and an in-app help panel for beginners.
- Tolerant parser: unknown lines are counted, never fatal, and the Summary
  lists the first ones with the reason they failed.

## Build

Requires Rust 1.100 or newer and a Linux desktop with Wayland or X11 plus
Vulkan support.

```sh
cargo build --release
```

Install from crates.io:

```sh
cargo install syslumen
```

Install the desktop entry and icon for the current user:

```sh
./packaging/install.sh
```

Prebuilt AppImages and tarballs are attached to the releases on GitHub; each
release also ships a `SHA256SUMS` file.
Or build a portable tarball / AppImage yourself:

```sh
./packaging/build-tarball.sh
./packaging/build-appimage.sh
```

## Usage

Capture a trace:

```sh
strace -f -tt -T -y -o trace.log ./your-program
```

Open it:

```sh
syslumen trace.log
```

Open a specific view:

```sh
syslumen --tab timeline trace.log   # events | timeline | summary | diff | flame
syslumen --sort duration:desc trace.log
syslumen --filter "openat -ENOENT" --min-duration 100 trace.log
syslumen --errors trace.log
syslumen --compare other.log trace.log
syslumen --run "ls /etc"
syslumen --export markdown events.md trace.log   # csv | json | markdown | html | chrome
```

### From a pipe or a remote source

`-` reads the trace from stdin, so any command can feed Syslumen:

```sh
ssh host cat /var/log/app.log | syslumen -
docker exec app cat /tmp/trace.log | syslumen -
journalctl -o cat ... | syslumen -
curl -s https://example.com/trace.log | syslumen -
```

Print a terminal summary (headless, useful for scripts):

```sh
syslumen --summary trace.log
syslumen --summary trace.log --json
```

Set `SYSLUMEN_LOG=1` (or `info`, `warn`, `error`, `debug`) to print diagnostics
to stderr, or `SYSLUMEN_LOG_FILE=/path/log.txt` to append them to a file instead.

### Walkthrough with a real trace

Trace a small command and read the result:

```sh
strace -f -tt -T -y -o walk.log sh -c 'cat /etc/hostname > /dev/null'
syslumen --summary walk.log
```

```
lines=283 parsed=283 unparsed=0 events=273 syscalls=270 errors=62
      71       0.231 ms     48 err  newfstatat
      29       0.185 ms      0 err  mmap
      22       0.064 ms      0 err  rt_sigaction
      19       0.080 ms      7 err  openat
      15       0.047 ms      0 err  rt_sigprocmask
```

`syslumen walk.log` opens the same trace in the GUI, where the events,
timeline, summary, diff and flame tabs read it.

Supported strace flags: `-f`, `-tt` or `-ttt`, `-r`, `-T`, `-y` or `-yy`, and
`-k` (its stack lines stay attached to the syscall). The timestamp is required;
without `-tt`/`-ttt`/`-r` lines cannot be placed in time.

`perf script`, `ftrace` and `perf trace` output is detected automatically.
Enter/exit pairs are paired by pid; `perf trace` lines already carry their
duration and return value. Paths, pids and timestamps are read as printed in
the trace.

## Demo

A 21-second captioned tour of the main screens: [docs/tour.mp4](docs/tour.mp4)

It is a slideshow of real screenshots, not a live recording.

## Screenshots

Welcome screen (drop a file or open the demo):

![Welcome](docs/welcome.png)

Events table:

![Events](docs/events.png)

Detail pane:

![Events and detail](docs/detail.png)

Per-thread timeline:

![Timeline](docs/timeline.png)

Summary:

![Summary](docs/summary.png)

Flame graph (from `strace -k` stacks):

![Flame graph](docs/flame.png)

Help panel:

![Help](docs/help.png)

Diff:

![Diff](docs/diff.png)

Settings:

![Settings](docs/settings.png)

## How it works

The parser stores byte spans into the original trace text instead of copying
argument strings, and pairs unfinished/resumed lines per thread. The UI keeps a
precomputed visible index and only renders visible rows. See
`src/model/parser.rs` for the line grammar and `src/app/` for the views.

## Performance

Measured on a 16-core Linux machine with the release build (`--summary`, which
runs the full parser and aggregation):

| Trace | Lines | Parse time | Peak RSS |
|---|---|---|---|
| 133 MB | 1.47M | 0.6 s | 383 MB |

Memory grows linearly (about 2.9x the file size), so a 1.5 GB trace needs
around 4.4 GB of RAM - the app warns before opening one.

## Exports

CSV, JSON, Markdown, HTML and Chrome trace output are described with examples
in [docs/exports.md](docs/exports.md).

## Troubleshooting

Common problems (empty table, truncated arguments, huge files, headless
displays, missing stacks) are answered in [docs/faq.md](docs/faq.md).

## Roadmap

See [ROADMAP.md](ROADMAP.md) for what comes next.

## License

MIT.
