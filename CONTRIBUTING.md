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
```

Keep the parser tolerant: unknown input must be counted, never panic. When you
touch `src/model/parser.rs`, add a case to `tests/parser.rs` using a real trace
line (capture one with `strace -f -tt -T -y -o trace.log command`).

## Style

- English for code, comments, UI text and documentation.
- Short functions, explicit names, no speculative abstraction.
- UI changes should be checked visually. On Linux you can capture just the
  window with `grim -g "<x>,<y> <w>x<h>" shot.png` while Syslumen runs.

## Commits

Conventional prefixes: `feat:`, `fix:`, `docs:`, `test:`, `chore:`, `perf:`.
One logical change per commit.
