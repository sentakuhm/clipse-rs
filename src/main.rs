mod clipboard;
mod config;
mod history;
mod listener;
mod logger;
mod procs;
mod tui;
mod theme;
mod utils;

use clap::{ArgAction, Parser};

/// The version printed by `-v`: the crate version from Cargo.toml, so it
/// always matches the release (divergence from Go, which prints its own).
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Parser)]
#[command(
    name = "clipse",
    about = "Simple clipboard history manager for Wayland",
)]
struct Cli {
    /// Add text to the history (argument or stdin)
    #[arg(short = 'a', long = "add", num_args = 0..=1, default_missing_value = "")]
    add: Option<String>,

    /// Copy text to the clipboard (argument or stdin)
    #[arg(short = 'c', long = "copy", num_args = 0..=1, default_missing_value = "")]
    copy: Option<String>,

    /// Print the clipboard content to stdout
    #[arg(short = 'p', long = "paste", action = ArgAction::SetTrue)]
    paste: bool,

    /// Start the detached clipboard watcher
    #[arg(long, action = ArgAction::SetTrue)]
    listen: bool,

    /// Print the instructions for a shell clipboard listener
    #[arg(long = "listen-shell", action = ArgAction::SetTrue)]
    listen_shell: bool,

    /// Kill all clipse processes (TUI, watcher, pauses)
    #[arg(long, action = ArgAction::SetTrue)]
    kill: bool,

    /// Clear the history, keeping pinned items
    #[arg(long = "clear", action = ArgAction::SetTrue)]
    clear: bool,

    /// Clear the entire history, including pinned items
    #[arg(long = "clear-all", action = ArgAction::SetTrue)]
    clear_all: bool,

    /// Clear image items from the history
    #[arg(long = "clear-images", action = ArgAction::SetTrue)]
    clear_images: bool,

    /// Clear text items from the history
    #[arg(long = "clear-text", action = ArgAction::SetTrue)]
    clear_text: bool,

    /// Sanitize the history file (remove invalid entries)
    #[arg(long, action = ArgAction::SetTrue)]
    clean: bool,

    /// Print every text item; format: raw | unescaped
    #[arg(long, value_name = "format")]
    output_all: Option<String>,

    /// Pause clipboard monitoring for a duration, e.g. 5m
    #[arg(long, value_name = "duration")]
    pause: Option<String>,

    /// Open the TUI with live re-rendering on history changes
    #[arg(long = "enable-real-time", action = ArgAction::SetTrue)]
    real_time: bool,

    /// Internal: feed the wl-paste --watch stdin to the history
    #[arg(long, action = ArgAction::SetTrue, hide = true)]
    wl_store: bool,

    /// Print the version
    #[arg(short = 'v', action = ArgAction::SetTrue)]
    v: bool,

    /// Keep the TUI open after copying an item
    #[arg(value_parser = clap::builder::PossibleValuesParser::new(["keep"]))]
    keep: Option<String>,
}

/// Read all of stdin as a string (empty string on failure).
fn read_stdin() -> String {
    use std::io::Read;
    let mut s = String::new();
    let _ = std::io::stdin().read_to_string(&mut s);
    s
}

/// Go `%q`-style quoting for `--output-all raw`.
fn go_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\u{0c}' => out.push_str("\\f"),
            '\u{08}' => out.push_str("\\b"),
            '\x07' => out.push_str("\\a"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Go `time.Duration` style: `5m0s`, `1h30m0s`, `45s`.
fn go_duration(secs: u64) -> String {
    let h = secs / 3600;
    let m = secs % 3600 / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}h{m}m{s}s")
    } else if m > 0 {
        format!("{m}m{s}s")
    } else {
        format!("{s}s")
    }
}

fn usage(msg: &str) -> i32 {
    eprintln!("{msg}");
    eprintln!("Usage: clipse -pause <duration>");
    eprintln!("Example: clipse -pause 5m");
    1
}

fn handle_add(input: Option<String>) -> i32 {
    let text = match input {
        Some(s) if !s.is_empty() => s,
        _ => read_stdin(),
    };
    match history::add_text(&config::get().history_file, &text) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("failed to add item: {e}");
            1
        }
    }
}

fn handle_copy(input: Option<String>) -> i32 {
    let text = match input {
        Some(s) if !s.is_empty() => s,
        _ => read_stdin(),
    };
    match clipboard::copy_text(&text) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("failed to copy: {e}");
            1
        }
    }
}

fn handle_paste() -> i32 {
    match clipboard::paste_text() {
        Ok(text) => {
            print!("{text}");
            0
        }
        Err(e) => {
            eprintln!("failed to paste: {e}");
            1
        }
    }
}

fn handle_clear(kind: &str) -> i32 {
    match history::clear(&config::get().history_file, kind) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("failed to clear history: {e}");
            1
        }
    }
}

fn handle_output_all(format: &str) -> i32 {
    let cfg = config::get();
    let items = match history::load_entries(&cfg.history_file) {
        Ok(items) => items,
        Err(e) => {
            eprintln!("failed to load history: {e}");
            return 1;
        }
    };
    let texts: Vec<&str> = items
        .iter()
        .filter(|i| i.file_path == "null")
        .map(|i| i.value.as_str())
        .collect();
    match format {
        "raw" => {
            for t in texts {
                println!("{}", go_quote(t));
            }
            0
        }
        "unescaped" => {
            for t in texts {
                println!("{t}");
            }
            0
        }
        other => {
            eprintln!("Invalid argument to -output-all: {other}");
            eprintln!("Usage: clipse --output-all <raw|unescaped>");
            1
        }
    }
}

fn handle_pause(s: &str) -> i32 {
    if !procs::is_listener_running() {
        eprintln!("No active clipboard monitoring process found. Cannot pause.");
        return 1;
    }
    if s == "0" {
        return usage("Invalid duration. Use a positive duration to pause clipboard monitoring.");
    }
    let secs = match utils::parse_duration(s) {
        Ok(secs) => secs,
        Err(e) => return usage(&format!("Invalid duration format: {e}")),
    };
    procs::kill_watchers_and_pauses();
    println!("Pausing clipboard monitoring for {}...", go_duration(secs));
    listener::restart_after(secs);
    0
}

fn run() -> i32 {
    let cli = Cli::parse();
    if let Err(e) = config::init() {
        eprintln!("failed to initialize config: {e}");
        return 1;
    }
    let cfg = config::get();
    let _ = logger::init(&cfg.log_file);
    let theme = theme::load();

    let flags = [
        cli.v,
        cli.add.is_some(),
        cli.copy.is_some(),
        cli.paste,
        cli.listen,
        cli.listen_shell,
        cli.kill,
        cli.clear,
        cli.clear_all,
        cli.clear_images,
        cli.clear_text,
        cli.clean,
        cli.output_all.is_some(),
        cli.pause.is_some(),
        cli.real_time,
        cli.wl_store,
    ]
    .iter()
    .filter(|b| **b)
    .count();
    if flags > 1 {
        eprintln!("Too many flags provided. Use clipse --help for more info.");
        return 1;
    }

    let keep = cli.keep.as_deref() == Some("keep");
    // Dispatch in the Go flag order (at most one flag is allowed).
    if cli.v {
        println!("{VERSION}");
        return 0;
    }
    if cli.wl_store {
        listener::store_wl_data();
        return 0;
    }
    if let Some(add) = cli.add {
        return handle_add(Some(add));
    }
    if cli.paste {
        return handle_paste();
    }
    if let Some(copy) = cli.copy {
        return handle_copy(Some(copy));
    }
    if cli.listen {
        listener::start();
        return 0;
    }
    if cli.listen_shell {
        println!("Wayland systems use the `wl-paste --watch` util. See https://github.com/bugaevc/wl-clipboard");
        return 0;
    }
    if cli.kill {
        procs::kill_all();
        return 0;
    }
    if cli.clear {
        return handle_clear("default");
    }
    if cli.clear_all {
        return handle_clear("all");
    }
    if cli.clear_images {
        return handle_clear("images");
    }
    if cli.clear_text {
        return handle_clear("text");
    }
    if cli.clean {
        return handle_clean();
    }
    if let Some(format) = cli.output_all {
        return handle_output_all(&format);
    }
    if let Some(s) = cli.pause {
        return handle_pause(&s);
    }
    if cli.real_time {
        return tui::run(keep, true, &theme);
    }
    // No flags (the `keep` positional is optional): launch the TUI.
    tui::run(keep, false, &theme)
}

fn handle_clean() -> i32 {
    match history::sanitize(&config::get().history_file) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("failed to clean history: {e}");
            1
        }
    }
}

fn main() {
    std::process::exit(run());
}
