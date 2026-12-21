# FAQ and troubleshooting

## Capturing a trace

**The table is empty and every line is unparsed.** Syslumen needs timestamps.
Capture with `-tt`, `-ttt` or `-r`:

```sh
strace -f -tt -T -y -o trace.log ./program
```

The Summary tab's "Unparsed lines" section shows the first lines that failed
and why (`no timestamp`, `unknown line`, `no return value`, ...).

**Arguments are cut short (`...`).** strace truncates strings at 32 characters
by default. Add `-s 256` (or more) when capturing. The "run under strace"
feature already passes `-s 256`. The hex view of a buffer shows exactly the
bytes strace kept - no more.

**Durations look rounded.** strace prints the time spent per call with
microsecond precision (`<0.000010>`), so Syslumen cannot show finer detail
than the trace carries.

**File names are missing from the fd column.** Use `-y` (or `-yy`); Syslumen
shows the paths strace prints.

**Unfinished/resumed pairs look broken.** They only pair when the resumed line
is in the same trace (`-f` follows threads) and the pid matches. Merged files
keep their own order, so pair within one file.

## Opening a trace

**"cannot merge ... more than the 4 GB span limit".** Spans are 32-bit. Open the
files separately or split the trace with `split`/`head`. A single file above
4 GB is rejected for the same reason.

**"failed to read ...".** Check the path and permissions. Piping through
`syslumen -` avoids the file entirely.

**The trace is gzipped (`.gz`).** Syslumen reads text, so decompress on the way
in: `zcat trace.log.gz | syslumen -` (same for `.zst`: `zstd -dc`, `.xz`: `xz -dc`).
Follow mode works on the pipe too.

**The window is blank or fails to start.** Syslumen needs a Wayland or X11
display and Vulkan. On a headless machine try `Xvfb :99 & DISPLAY=:99 syslumen`.

**The app is slow to start with `restore_last`.** It reopens the last file;
turn it off in Settings (or delete `last_file` in the config).

## Using the views

**A filter hides everything.** `Esc` in the search box clears it, or press the
`x` at the right of the filter bar. Field filters are `pid:`, `syscall:`,
`path:`, `errno:`, `cat:` (the syscall family: io, file, memory, process,
sync, network), `fd:` (a descriptor, by the same rule as the fd jump) and `time:`
(the clock time shown in the table); a leading `-`
excludes (`-ENOENT`); `re:` enables a regex (case-insensitive with an inline
flag: `re:(?i)open.*`).

**futex dominates my trace.** futex is how Linux implements locks and thread
sleeps, so a thread waiting on a mutex shows up as `futex(FUTEX_WAIT)`. The
Summary's "Futex contention" section groups the waits by address (waits,
threads and total time) and a row filters the events to that address. The
address-to-lock mapping is a userspace fact strace cannot see.

**Where did my bookmark go?** Bookmarks and notes are stored per trace file
name in the config. Moving or renaming the trace starts a fresh set.

**The Flame tab is empty.** It needs `strace -k` stacks. Without them there is
nothing to aggregate, and the tab says so.

**The Diff tab needs a second trace.** Pick one with "Compare with a trace..."
or start with `syslumen --compare other.log trace.log`.

**The timeline is one lane per pid.** With `-f`, strace prints thread ids;
Syslumen does not merge threads into their process.

## Exports

**CSV opens as one column in a spreadsheet.** The export is comma separated
with a quote around fields that contain commas or quotes; use the import
wizard and pick comma as the separator.

**The HTML report does not load anything external.** It is self-contained by
design (and declares a strict Content-Security-Policy).

**Chrome trace JSON.** `chrome://tracing` and Perfetto read the export;
durations are in microseconds, one track per thread.

## Configuration

The config lives at `~/.config/syslumen/config.json` (or
`$XDG_CONFIG_HOME`). A corrupt file is moved aside as `config.json.broken` and
the defaults are used; see [configuration.md](configuration.md) for every
field.

Shortcuts are rebindable in Settings; reserved keys (arrows, Enter, Esc,
`1`-`5`, `j`, `k`, `[`, `]`) stay fixed.

## Reporting a problem

Open an issue with the version (`syslumen --version`), what you did, and - if
possible - a small trace that reproduces it. A crash is also appended to
`~/.local/state/syslumen/crash.log`. Security reports go through the private
channel in [SECURITY.md](../SECURITY.md), not a public issue.
