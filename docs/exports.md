# Exports

The Export menu writes the **visible** events - after the filter and the sort -
to the chosen format. `export_format` in the config picks the default; the
menu picks one for that export. The examples below all come from one event,
`1 10:00:00.000000 read(3, "x", 1) = 1 <0.000002>`, captured from `t.log`.

## CSV

```csv
time,pid,syscall,args,result,duration_ns,raw
10:00:00.000,1,read,"3, ""x"", 1",1,2000,"1 10:00:00.000000 read(3, ""x"", 1) = 1 <0.000002>"
```

Fields are quoted when they contain a comma or a quote. Values that would be
read as a spreadsheet formula (`=`, `+`, `-`, `@`) are prefixed with `'`.

## JSON

```json
[
  {"time":"10:00:00.000","pid":1,"syscall":"read","args":"3, \"x\", 1","result":"1","duration_ns":2000,"raw":"1 10:00:00.000000 read(3, \"x\", 1) = 1 <0.000002>"}
]
```

`duration_ns` is null when the call has no measured duration.

## Markdown

```markdown
# t.log

1 of 1 events visible

| time | pid | syscall | args | result | duration |
|---|---|---|---|---|---|
| 10:00:00.000 | 1 | read | 3, "x", 1 | 1 | 2.0 us |
```

## HTML

A single self-contained file: the "What stands out" findings and the
per-syscall summary (plus the `strace -c` comparison when the trace carries
its own table) above the event table, an inline style and a small script
with a filter box that hides non-matching rows and highlights matches. It
declares a strict Content-Security-Policy (`default-src 'none'`), so it loads
nothing from the network and can be shared or opened offline.

## Chrome trace

```json
{"traceEvents":[
  {"name":"read","cat":"syscall","ph":"X","ts":36000000000.000,"dur":2.000,"pid":1,"tid":1,"args":{"result":"1","args":"3, \"x\", 1"}}
],"displayTimeUnit":"ms","metadata":{"source":"Syslumen"}}
```

This is the Trace Event Format read by `chrome://tracing` and
[Perfetto](https://ui.perfetto.dev): one complete event (`ph: "X"`) per
syscall, `ts` and `dur` in microseconds, one track per thread. Events without
a duration are written as instants (`ph: "i"`).

Open it in Perfetto with "Open trace file", or in Chrome at `chrome://tracing`
with "Load".
