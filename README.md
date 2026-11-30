# clipse (Rust)

A configurable, low-memory clipboard manager with a TUI for Wayland.
This is a Rust port of the [clipse](https://github.com/savedra1/clipse) Go
application. The port targets the same CLI surface, the same JSON config /
history / theme formats, and the same TUI behavior, with a much smaller
resident footprint: the only long-lived processes are two tiny
`wl-paste --watch` processes (text and image/png) from
[wl-clipboard](https://github.com/bugaevc/wl-clipboard); the `clipse`
binary itself only runs on demand.

Text and image clipboard: copied PNG images are stored in the temp dir
and can be copied back from the TUI. In-terminal image rendering (sixel
/ kitty), x11-clipboard, darwin, and auto-paste features from the
original are intentionally out of scope. Clipboard access shells out to
`wl-copy` / `wl-paste`, so those tools must be installed.

## Building

```sh
cargo build --release
```

The release profile uses `lto`, `codegen-units = 1` and `strip` for a
small, fast binary. Unit tests:

```sh
cargo test
```

## Usage

Run with no arguments (or `keep`) to open the TUI and pick a clip to copy:

```sh
clipse            # open the TUI
clipse keep       # keep the TUI open after choosing
```

Common one-liners:

```sh
echo "hello" | clipse -a            # add to history (also: clipse -a "hello")
clipse -c "hello"                   # copy to clipboard (also via stdin)
clipse -p                           # print the clipboard content
clipse --output-all raw             # dump every text item (also: unescaped)
```

Full options (identical to the Go CLI):

```
Arguments:
  [KEEP]                     Keep the TUI open after copying an item [possible values: keep]

Options:
  -a, --add [<ADD>]          Add text to the history (argument or stdin)
  -c, --copy [<COPY>]        Copy text to the clipboard (argument or stdin)
  -p, --paste                Print the clipboard content to stdout
      --listen               Start the detached clipboard watcher
      --listen-shell         Print the instructions for a shell clipboard listener
      --kill                 Kill all clipse processes (TUI, watcher, pauses)
      --clear                Clear the history, keeping pinned items
      --clear-all            Clear the entire history, including pinned items
      --clear-images         Clear image items from the history
      --clear-text           Clear text items from the history
      --clean                Sanitize the history file (remove invalid entries)
      --output-all <format>  Print every text item; format: raw | unescaped
      --pause <duration>     Pause clipboard monitoring for a duration, e.g. 5m
      --enable-real-time     Open the TUI with live re-rendering on history changes
  -v                         Print the version
  -h, --help                 Print help
```

### Starting the watcher

`clipse --listen` spawns two detached watchers,
`wl-paste --type text --watch` and `wl-paste --type image/png --watch`.
wl-clipboard re-runs this binary as `<self> --wl-store` on every matching
change, piping the new content to its stdin; `--wl-store` (hidden) stores
it — text as a history item, PNG payloads as an image file in the temp dir
(`<byteLength>-<timestamp>.png`, listed with the image icon prefix — a
Nerd Font glyph by default) — skipping
sensitive data (`CLIPBOARD_STATE=sensitive`) and excluded source apps.
Choosing an image item in the TUI copies it back via `wl-copy -t image/png`.

To have your shell start the watcher automatically, use the instructions
from `clipse --listen-shell` in your shell rc. `--pause 5m` suspends
monitoring for a Go-style duration (`30s`, `5m`, `1h`); `--kill` stops
everything, including an active pause.

### TUI

- `↑`/`↓` move, `home`/`end` jump, `→`/`←` page.
- `enter` copies the selected item (exit code 0), `esc` quits (exit code 1).
- `⌫` deletes; deleting a pinned item asks for confirmation.
- `D` deletes **all** history (pinned items included) after a
  confirmation prompt; stored image files are removed too.
- `p` pins/unpins (pinned items are shown with a yellow pin glyph and kept
  by `--clear`).
- `tab` toggles the pinned-only view.
- `/` starts a live fuzzy filter, `s` selects one item, `shift+↑`/`shift+↓`
  extend the selection, `S` clears it, `ctrl+s` copies the filter results.
- `␣` opens the preview — the item's text, or the stored file path for
  image items (`↑`/`↓`, pages, `␣`/`esc` to close).
- `?` toggles the full help, `Q` force-quits without copying.
- `--enable-real-time` re-renders the list when the history file changes
  (polled at `pollInterval` ms).

## Configuration

Files live in `$XDG_CONFIG_HOME/clipse` (default
`~/.config/clipse`), same names and JSON field names as the Go version, so
config, history and theme files are interchangeable:

- `config.json` — created with Go-compatible defaults on first run.
  Notable fields: `maxHistory` (100), `pollInterval` (50),
  `maxEntryLength` (65), `deleteAfter` (0 = keep forever),
  `enableDescription`, `enableMouse`, `keyBindings` (21 bindable actions,
  e.g. `"preview": "space"`, `"clearAll": "D"`), `excludedApps` (source apps whose clipboard
  content is never stored), `icons` (TUI glyphs, see below), and path
  overrides (`historyFile`, `themeFile`, `tempDir` for stored images,
  which also accept absolute paths).
- `clipboard_history.json` — `{"clipboardHistory":[{value, recorded,
  filePath, pinned}]}`; `filePath` is the string `"null"` for text items.
  Writes are guarded by an advisory `flock` on `clipboard_history.lock`.
- `icons` in `config.json` — the TUI pin glyph and the image title
  prefix. Defaults are Nerd Font Font Awesome glyphs (thumbtack `"\uf08d"`,
  image `"\uf03e"` — the closest terminal-renderable equivalents of
  Lucide's pin/image icons; Nerd Fonts ships no Lucide set). They are
  monochrome, so the pin renders in the theme's yellow
  `PinIndicatorColor`. Any single whitespace-free character works, e.g.
  `"pin": "📌"` to fall back to emoji:

  ```json
  "icons": {
      "pin": "\uf08d",
      "image": "\uf03e"
  }
  ```
- `custom_theme.json` — theme colors (created from Go-compatible defaults).

## Resource usage

No long-lived clipse process is required. Measured on this system
(Arch + Hyprland, `VmRSS` from `/proc`):

| Component | RSS | Lifetime |
|---|---|---|
| `wl-paste --watch` (text + image/png, resident watchers) | ~2.7 MB each (1 thread) | always, while monitoring |
| `clipse --wl-store` (store burst, one per clipboard change) | ~14.2 MB peak | ~10 ms, then exits |
| `clipse` TUI | — | only while it is open |

Steady-state footprint is ~5.4 MB (two watchers), with a short ~14 MB
transient on each clipboard change (the burst binary loading, mostly
linked crates) that returns to baseline. This compares to the Go original,
which keeps a full Go process resident for its watcher.

## Differences from the Go original

- Images are stored as-is from the clipboard payload instead of the Go
  decode-and-re-encode step (no image-decode dependency), so the file-size
  identifier keys off the clipboard payload length.
- No in-terminal image rendering (sixel / kitty); image items are listed
  by their `<icon> <file>` title and the preview shows the file path.
- The pin and image icons are configurable (`icons` in `config.json`),
  defaulting to Nerd Font glyphs in yellow/foreground color (the Go build
  hardcodes 📌/📷; its pin is a private-use glyph that often renders as a
  missing-glyph box). Existing history items keep whatever icon was stored
  in their title.
- Real-time TUI updates poll the history file's mtime instead of
  notifications.
- `-v` reports this port's own version (the crate version from
  `Cargo.toml`) instead of the Go release's `1.2.1`.
- The TUI adds a `clearAll` key (default `D`) that wipes the entire
  history behind a confirmation prompt; the Go TUI has no such key
  (Go clears history via the `--clear` flag).
