# Pallago desktop (Rust)

`desktop/` is Pallago's app: Rust and Tauri 2. `crates/pallago-core/` holds the logic with no UI, `src-tauri/` the window shell, and `ui/` the Svelte screens.

- Design: `docs/superpowers/specs/2026-12-12-cross-platform-rust-design.md`
- Plan: `docs/superpowers/plans/2026-12-12-core.md`

## Commands

Run these from `desktop/`, using rustup's cargo. The toolchain is pinned in `rust-toolchain.toml`.

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo run --example pallago-probe -- 127.0.0.1:38281 <slot name> [password]
```

- Tests that need the dev helper skip themselves and print the reason when it is missing. Build
  the helper once with `mise run setup` from the repository root (it creates `helper/.dev`).
- `pallago-probe` joins a room as a tracker and prints each session snapshot as JSON. To try it,
  start a local room with `mise run room` from the repository root, then give items with
  `/send <player> <item>` in the room's console.
