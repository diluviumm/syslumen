# Contributing

Thanks for helping Syslumen.

## Setup

```sh
git clone https://github.com/diluviumm/syslumen
cd syslumen
cargo run -- samples/demo.log
```

Requirements: Rust 1.100 or newer, Linux with Wayland or X11, and Vulkan.

## Before sending a change

```sh
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
cargo deny check   # advisories, licenses, banned crates and sources
```

Keep the parser tolerant: unknown input must be counted, never panic. When you
touch `src/model/parser.rs`, add a case to `tests/parser.rs` using a real trace
line (capture one with `strace -f -tt -T -y -o trace.log command`).

## Coverage and fuzzing

Line coverage needs `llvm-tools-preview` and `cargo-llvm-cov`:

```sh
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --locked
cargo llvm-cov --summary-only
```

Baseline (2026-12-19): 76.1% of lines overall, 94.7% in
`src/model/parser.rs` (UI code is mostly exercised by the GPUI smoke tests).
CI fails below 72% lines.

`tests/property.rs` feeds the parser line soup, arbitrary Unicode and
unfinished/resumed pairs; it runs on stable as part of `cargo test`.

Miri (nightly) checks the model for undefined behavior. The memory-mapped
tests are skipped because Miri does not implement `mmap`, and the four
throughput stress tests (50k-event cancellation, 20k-event parallel parse, the
200-iteration random parser and Myers loops) plus the directory-cleanup test in
`run.rs` carry `#[cfg_attr(miri, ignore)]`: they measure speed or touch the
filesystem, neither of which is undefined behavior. In CI, Miri runs weekly in
`miri.yml`:

```sh
rustup +nightly component add miri
cargo +nightly miri setup
cargo +nightly miri test --lib --no-default-features
MIRIFLAGS=-Zmiri-disable-isolation cargo +nightly miri test --test parser \
  --no-default-features -- --skip parse_file --skip parses_a_file --skip rejects_files
```

Mutation testing for one module (needs `cargo-mutants`; the GUI is skipped so
each mutant builds in about a second, and the scratch space must stay off the
small `/tmp` tmpfs):

```sh
cargo install cargo-mutants --locked
TMPDIR=~/.cache/mutants cargo mutants --file src/model/summary.rs \
  --no-default-features --copy-target false
```

Fuzzing needs nightly and `cargo-fuzz`:

```sh
rustup toolchain install nightly
cargo install cargo-fuzz --locked
cargo +nightly fuzz run parse -- -runs=100000
```

The `parse` target checks that parsing never panics and that every span stays
inside the text on a character boundary. It already found a panic in the
timestamp parser on a multibyte fraction, now covered by
`multibyte_fraction_does_not_panic` in `tests/parser.rs`.

## Style

- English for code, comments, UI text and documentation.
- Short functions, explicit names, no speculative abstraction.
- UI changes should be checked visually. On Linux you can capture just the
  window with `grim -g "<x>,<y> <w>x<h>" shot.png` while Syslumen runs.

## Commits

Conventional prefixes: `feat:`, `fix:`, `docs:`, `test:`, `chore:`, `perf:`.
One logical change per commit.
