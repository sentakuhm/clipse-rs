# AGENTS.md

Guidance for AI coding agents working in this repository.

## What this project is

`clipse` — a Rust port of the [Go clipse](https://github.com/savedra1/clipse)
Wayland clipboard-manager TUI. The Go source at `../clipse` is the **parity
reference**: CLI surface, JSON file formats, config defaults, and behavior
must match it. This port is text and **image clipboard** (no in-terminal
image display/sixel, no x11-clipboard, darwin, or auto-paste). Image support
is a deliberate extension of the original text-only scope, matching the Go
version's image capture: the watcher also runs `wl-paste --type image/png
--watch`, PNG payloads are stored in `temp_dir` as `<byteLength>-
<timestamp>.png` titled `<icon> <fileName>`, and the TUI copies them back via
`wl-copy -t image/png`. Unlike Go, the payload is stored as-is (no
decode/re-encode), so dedupe keys off the clipboard payload length.

## Commands

```sh
cargo build --release   # the only build that matters (release profile is tuned)
cargo test --release    # unit tests (history serialization, utils)
./target/release/clipse --help
```

- Release profile (`Cargo.toml`): `lto`, `codegen-units = 1`, `strip`.
  Keep it that way; the point of the port is a small, fast binary.
- Keep dependencies slim. Do not add a crate without a concrete need.

## The parity contract (do not break)

- **JSON compatibility**: `config.json`, `clipboard_history.json`, and the
  theme file must round-trip with the Go version — same field names
  (serde `rename`/`rename_all` in `config.rs`, `theme.rs`, `history.rs`).
  Text items use the string sentinel `filePath: "null"`. History entries:
  `{value, recorded, filePath, pinned}` inside `{"clipboardHistory": [...]}`.
  `history::tests::test_camel_case_serialization` guards this.
- **CLI parity**: flags, hidden `--wl-store`, positional `keep`, and help
  text follow `../clipse/cmd/root.go`. `-v` intentionally diverges: it
  prints the crate version (`CARGO_PKG_VERSION`), not Go's `1.2.1`.
- **Keybindings**: Go's 20 actions plus one port-only addition, `clearAll`
  (default `D`), which wipes the whole history — pinned items included,
  behind the confirmation prompt — via `history::clear(path, "all")` (also
  deletes stored image files). Go has no such TUI key (only the `--clear`
  CLI flag). Defaults live in `KEY_DEFAULTS` (`src/tui/mod.rs`),
  overridable via `keyBindings` in config. All key names go through
  `Binding::from_str` — new key names must be added to `key_name_to_code`
  (known trap: `"space"` was missing there, silently parsed as `Char('s')`).
- **Icons**: the `icons` config section (`pin`, `image`) sets the TUI pin
  glyph and the image title prefix. Defaults are Nerd Font Font Awesome
  glyphs (thumbtack `U+F08D`, image `U+F03E`) — monochrome, so the theme's
  yellow `PinIndicatorColor` actually applies (color emoji can't be
  re-colored by a terminal). Go hardcodes `📌`/`📷`. Values must be a single
  whitespace-free token: the image icon is the stored title prefix, split on
  the first space by `utils::img_identifier`. Nerd Fonts ships no Lucide set
  and Lucide's own `lucide.ttf` has unstable codepoints, so FA is the
  closest terminal-renderable equivalent.

## Layout

| File | Role |
|---|---|
| `src/main.rs` | CLI (clap), flag dispatch |
| `src/config.rs` | config load/create with Go-compatible defaults + path resolution |
| `src/theme.rs` | theme colors (PascalCase JSON fields, as in Go) |
| `src/history.rs` | history file model, `flock`-guarded read-modify-write |
| `src/clipboard.rs` | shell out to `wl-copy` / `wl-paste` |
| `src/listener.rs` | watcher lifecycle: `wl-paste --watch` → `<self> --wl-store` |
| `src/procs.rs` | `/proc`-based process management (kill TUIs/watchers/pauses) |
| `src/utils.rs`, `src/logger.rs` | duration parsing, truncation, logging |
| `src/tui/mod.rs` | app state, key dispatch, modes (normal/confirm/preview/filter) |
| `src/tui/view.rs` | ratatui drawing (title row 2, filter row 3, items 4+, status below) |

## Environment gotchas

- Config lives in `$XDG_CONFIG_HOME/clipse` (fallback `~/.config/clipse`).
  When running the binary for tests, set **both** `HOME` and
  `XDG_CONFIG_HOME` to a sandbox, or you'll write into the real
  `~/.config/clipse/`.
- `-c`/`-p` and the watcher touch the **real system clipboard**. Save it
  first (`clipse -p`), restore after. To exercise `--wl-store` without
  touching history: `CLIPBOARD_STATE=sensitive` (early return, no store).
- Process killing matches the running binary's **absolute path** in
  `/proc/<pid>/cmdline`, so it never touches other clipse builds or the
  Go version — but never weaken that matching to a name/substring.
- Status messages in the TUI have a 2 s TTL (`STATUS_TTL` in `tui/mod.rs`);
  the item count only renders after it expires.

## Testing conventions

- Unit tests live in-module (`cargo test`).
- TUI flow tests: drive `target/release/clipse` through a pty
  (`pty.openpty`, 24×80, `TIOCSWINSZ` before fork/exec). Because ratatui
  diff-renders (only changed cells, positioned via `CSI r;c H`), assert on a
  **screen snapshot** (emulate the terminal grid) rather than raw stream
  substrings, and wait past the 2 s status TTL for count assertions.
  Force-quit `Q` → exit code 1; `enter` → exit code 0.

## Style

- `anyhow::Result` at module boundaries, `?` propagation inside; no panics.
- SAFETY comments required for every `unsafe` block (several exist in
  `procs.rs`, `history.rs`, `tui/mod.rs`).
- Comments explain *why* (parity decisions, protocol quirks), not *what*.
