# Syslumen

[![release](https://img.shields.io/github/v/release/diluviumm/syslumen?label=release)](https://github.com/diluviumm/syslumen/releases)
[![CI](https://github.com/diluviumm/syslumen/actions/workflows/ci.yml/badge.svg)](https://github.com/diluviumm/syslumen/actions/workflows/ci.yml)
[![license](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![rust](https://img.shields.io/badge/rust-1.100%2B-orange)](Cargo.toml)

**A native desktop viewer for Linux syscall traces.** Point it at an `strace`
log (or `perf script`, `ftrace`, `perf trace` output) and read it as a
filterable table, a per-thread timeline and a plain-word summary — instead of
scrolling a wall of text.

`strace` is the first tool a Linux developer reaches for when a program
misbehaves, but its output is raw text: answering *"why does startup take three
seconds?"*, *"which file is opened over and over?"* or *"which syscall keeps
failing?"* means grepping and losing context. Existing viewers are terminal
TUIs, browser pages you paste a trace into, or heavyweight trace analyzers.
Syslumen is a native desktop explorer, built in Rust with GPUI.

[Bahasa Indonesia](README.id.md)

```
┌ Syslumen ─ trace.log ─────────────────────────────────────────────────────┐
│ 1.2M events | 1.1M syscalls | 48k errors | 0 unparsed | 3.4k paired       │
├───────────────────────────────────────────────────────────────────────────┤
│ [filter: openat          ] [errors only] [>= 100 us]   312 / 1.2M events  │
├───────────────────────────────────────────────────────────────────────────┤
│ [Events] [Timeline] [Summary] [Diff] [Flame]                               │
│ time       pid    syscall     args                    result    duration    │
│ 16:50:27   209723 openat      AT_FDCWD, "/etc/ld.so…  3         4 us        │
│ 16:50:27   209726 rt_sigproc  SIG_SETMASK, [INT…      0         4 us        │
└───────────────────────────────────────────────────────────────────────────┘
```

## Install

Prebuilt binaries (Linux x86-64) are attached to every
[release](https://github.com/diluviumm/syslumen/releases): a portable tarball
and an AppImage, plus a `SHA256SUMS` file to verify them.

From source — Rust 1.100 or newer, a Linux desktop with Wayland or X11 and
Vulkan support:

```sh
git clone https://github.com/diluviumm/syslumen
cd syslumen
cargo install --path .        # or: cargo build --release
./packaging/install.sh        # desktop entry and icon for the current user
```

The crates.io package still carries the pre-public development series
(0.5.22 and older); the public release line lives in this repository.

## Quick start

Capture a trace and open it:

```sh
strace -f -tt -T -y -o trace.log ./your-program
syslumen trace.log
```

The keys you will actually use:

| Key | Does |
|---|---|
| `j` / `k` (or arrows) | move between events |
| `/` | filter — `openat`, `errno:ENOENT`, `path:/etc`, `pid:1234`, … |
| `e` | errors only |
| `[` / `]` | jump between the events of one file descriptor |
| `1`–`5` | tabs: events, timeline, summary, diff, flame |
| `m` | man page of the selected syscall |
| `b` / `n` | bookmark / note the selected event |
| `?` | the in-app help panel |

No trace at hand? The welcome screen opens a bundled demo trace.

## What it does

### Reading traces

- `strace -f -tt -ttt -r -T -y -yy -k` output, including `<unfinished ...>` /
  `<... resumed>` pairs and `-y` file-descriptor annotations. A timestamp is
  required: without `-tt`/`-ttt`/`-r` lines cannot be placed in time.
- `perf script`, `ftrace` and `perf trace` output, detected automatically
  (enter/exit pairs are paired per pid; `perf trace` lines already carry their
  duration and return value).
- A file, several files merged in time order (CLI arguments, multi-select in
  the open dialog, or drop them together), stdin via `-`, or drag and drop
  onto the window.
- A command run under strace from the UI, or `--run` on the CLI.
- `--follow` reloads the view as the file grows. Large traces open behind a
  progress bar with a cancel button, and an estimate warns before a trace that
  would not fit in memory is opened.
- A tolerant parser: unknown lines are counted, never fatal, and the Summary
  lists them with the reason they failed.

### Browsing

- Virtualized event table — time, pid, syscall, arguments, result, duration —
  that renders only the visible rows, so million-line traces scroll smoothly.
- Click a column header to sort, click again to reverse, a third time to
  clear; drag a header edge to resize the column.
- `w` opens another window with its own trace, filter and selection.

### Searching and filtering

- Free text matches the syscall name, its arguments (including paths) or the
  thread id.
- Field filters: `pid:`, `syscall:`, `path:`, `errno:`, `cat:` (io, file,
  memory, process, sync, network), `time:` (clock time shown in the table),
  `fd:`, and `re:` for a regular expression.
- A leading `-` excludes (`-read`). A leading `?` searches without narrowing
  the table: matches are highlighted and `n` / `N` jump between them.
- Chips for errors only and a minimum duration; bookmarks-only and notes-only
  filters; reusable saved filters; filter history on alt+← / alt+→.
- A command palette on `ctrl+k`.

### Understanding a trace

- Detail pane per event: parsed arguments, return value, flags, a hex dump of
  buffer arguments, the raw trace line, and the `-k` call stack resolved to
  source lines when the module still has debug info.
- Per-thread timeline with zoom and pan, colored by syscall category and
  labelled with the thread's own name (`prctl(PR_SET_NAME)`) when it set one.
- Flame graph of the `strace -k` call stacks, weighted by syscall duration.
- Summary: syscalls ranked by count, total time and errors, plus plain-word
  findings — waiting share, futex contention by address, ENOENT probing,
  EAGAIN loops, silent gaps, credentials in arguments, mmap churn, clock calls
  that missed the vDSO. It also shows the process tree (from clone/fork
  returns), the open file descriptors replayed from the `-y` annotations
  (leaks, files opened over and over, bytes read/written per file), network
  peers and DNS query names, the unparsed lines, and strace's own `-c` table
  cross-checked against the computed counts.
- The man page of the selected syscall on `m` (section 2, then 3).

### Comparing

- A Diff tab comparing the open trace with a second one: per syscall, and as
  an aligned sequence diff (LCS) with the changed blocks marked.
  `--compare other.log` loads it from the CLI.

### Sharing

- Export the filtered events as CSV, JSON, Markdown, a self-contained HTML
  report (with an in-page filter), or Chrome trace-event JSON for
  chrome://tracing and Perfetto.
- Headless `--summary` (and `--summary --json`) prints the same picture in a
  terminal, for scripts and CI.

### Comfort

- Bookmarks and per-event notes, saved per trace.
- Settings with a search box: theme and colors, row density, text size,
  tooltip delay, keyboard shortcuts, column widths, window size, recent files.
  Everything persists in `~/.config/syslumen/config.json` — see
  [docs/configuration.md](docs/configuration.md).
- A tooltip on every control and an in-app help panel written for beginners.

## Keyboard

Movement and view keys are fixed; the global actions can be rebound in
*Settings → Keyboard shortcuts*.

| Fixed key | Does |
|---|---|
| `j` / `k`, ↑ / ↓ | move between events |
| `g` / `G` | first / last row |
| PageUp / PageDown | jump 20 rows |
| `[` / `]` | jump between the events of one file descriptor |
| `n` / `N` | next / previous match while a `?` search is active |
| `1`–`5` | tabs: events, timeline, summary, diff, flame |
| alt+← / alt+→ | filter history |
| ctrl+k | command palette |
| Esc | close the open overlay |

| Default action key | Does |
|---|---|
| `/` | focus the filter |
| `?` | help |
| `m` | man page of the selected syscall |
| `e` | errors only |
| `d` | cycle the minimum duration |
| `x` / `i` | bookmarks only / notes only |
| `b` | bookmark the selected event |
| `n` | focus the note field (when no `?` search is active) |
| `y` | copy the selected line |
| `f` | follow the trace |
| `o` / `w` | open a trace / open a new window |
| `s` | settings |

Keys the app always uses (Esc, Enter, arrows, Home/End, `j k g G`,
PageUp/PageDown, `1`–`5`, `[` `]`) cannot be assigned to an action; everything
else is rebindable.

## Command line

| Option | Does |
|---|---|
| `--tab NAME` | open on `events`, `timeline`, `summary`, `diff` or `flame` |
| `--sort COLUMN[:asc\|:desc]` | sort by `time`, `pid`, `syscall`, `result` or `duration` |
| `--filter QUERY` | start with a filter (same syntax as the search box) |
| `--errors` | start with errors only |
| `--min-duration US` | hide syscalls faster than `US` microseconds |
| `--compare FILE` | open `FILE` on the Diff tab (repeatable) |
| `--follow` | reload the trace when the file grows |
| `--run COMMAND` | run a command under strace and open its trace |
| `--export FORMAT FILE` | write `csv`, `json`, `markdown`, `html` or `chrome` and exit; `-` prints to stdout |
| `--summary FILE` | print a terminal summary and exit (add `--json` for JSON) |
| `-h`, `-V` | help / version |

```sh
syslumen --tab timeline --sort duration:desc trace.log
syslumen --filter "openat -ENOENT" --min-duration 100 trace.log
syslumen --compare before.log after.log
syslumen --run "ls /etc"
syslumen --export markdown events.md trace.log
```

## Pipes, remote traces and headless use

`-` reads the trace from stdin, so any source can feed Syslumen:

```sh
ssh host cat /var/log/app.log | syslumen -
docker exec app cat /tmp/trace.log | syslumen -
journalctl -o cat ... | syslumen -
curl -s https://example.com/trace.log | syslumen -
```

`--summary` prints a terminal summary without opening a window — useful in
scripts and over SSH:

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

Set `SYSLUMEN_LOG=1` (or `info`, `warn`, `error`, `debug`) to print
diagnostics to stderr, or `SYSLUMEN_LOG_FILE=/path/log.txt` to append them to
a file instead.

## Exports

CSV, JSON, Markdown, HTML and Chrome trace output are described with examples
in [docs/exports.md](docs/exports.md).

## Performance

Measured on a 16-core Linux machine with the release build (`--summary`, which
runs the full parser and aggregation):

| Trace | Lines | Parse time | Peak RSS |
|---|---|---|---|
| 133 MB | 1.47M | 0.6 s | 383 MB |

Memory grows linearly (about 2.9× the file size), so a 1.5 GB trace needs
around 4.4 GB of RAM — the app warns before opening one.

## How it works

The parser stores byte spans into the original trace text instead of copying
argument strings, and pairs `<unfinished ...>` / `<... resumed>` lines per
thread. The UI keeps a precomputed visible index and renders only the rows on
screen. `src/model/parser.rs` holds the line grammar; `src/app/` holds the
views. More in [docs/architecture.md](docs/architecture.md).

## Screenshots

A 21-second captioned tour of the main screens: [docs/tour.mp4](docs/tour.mp4)
(a slideshow of real screenshots, not a live recording).

<table>
  <tr>
    <td><img src="docs/welcome.png" alt="Welcome screen"><br><em>Welcome: drop a file or open the demo</em></td>
    <td><img src="docs/events.png" alt="Events table"><br><em>Events table</em></td>
  </tr>
  <tr>
    <td><img src="docs/detail.png" alt="Detail pane"><br><em>Event with the detail pane</em></td>
    <td><img src="docs/timeline.png" alt="Per-thread timeline"><br><em>Per-thread timeline</em></td>
  </tr>
  <tr>
    <td><img src="docs/summary.png" alt="Summary"><br><em>Summary and findings</em></td>
    <td><img src="docs/flame.png" alt="Flame graph"><br><em>Flame graph from <code>strace -k</code></em></td>
  </tr>
  <tr>
    <td><img src="docs/diff.png" alt="Diff"><br><em>Diff against another trace</em></td>
    <td><img src="docs/settings.png" alt="Settings"><br><em>Settings</em></td>
  </tr>
  <tr>
    <td><img src="docs/help.png" alt="Help panel"><br><em>Help panel</em></td>
    <td></td>
  </tr>
</table>

## Documentation

- [docs/faq.md](docs/faq.md) — empty table, truncated arguments, huge files,
  headless displays, missing stacks, compressed traces.
- [docs/configuration.md](docs/configuration.md) — settings file format.
- [docs/exports.md](docs/exports.md) — every export format with examples.
- [docs/architecture.md](docs/architecture.md) — how the code is organized.
- [CHANGELOG.md](CHANGELOG.md) — release notes.
- [ROADMAP.md](ROADMAP.md) — what comes next.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Issues and pull requests are welcome.

## License

MIT.
