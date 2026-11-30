//! The clipboard history TUI (ratatui + crossterm). Image items are listed
//! by their `<icon> <file>` title (icon from the `icons` config section)
//! and copied back as images; the TUI does no in-terminal image rendering
//! (no sixel/kitty).

pub mod view;

use std::collections::HashSet;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent, MouseEventKind};
use fuzzy_matcher::skim::SkimMatcherV2;
use fuzzy_matcher::FuzzyMatcher;

use crate::clipboard;
use crate::config;
use crate::history;
use crate::theme::Theme;
use crate::utils;

/// Rows of terminal used before the item list starts (rows 0-3: blanks,
/// title, filter/blank).
pub const ITEMS_START: usize = 4;
const PAGE_SIZE: usize = 3;
const STATUS_TTL: Duration = Duration::from_millis(2000);
const PREVIEW_PAGE: usize = 10;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Confirmation,
}

/// One history entry as shown in the list.
#[derive(Clone)]
pub struct Entry {
    pub title: String,
    pub title_full: String,
    pub timestamp: String,
    /// Absolute path of the image file for image items, `"null"` for text.
    pub file_path: String,
    pub pinned: bool,
    pub selected: bool,
}

impl Entry {
    fn from_item(item: &history::ClipboardItem, max_len: usize) -> Self {
        Entry {
            title: utils::shorten(&item.value, max_len),
            title_full: item.value.clone(),
            timestamp: item.recorded.clone(),
            file_path: item.file_path.clone(),
            pinned: item.pinned,
            selected: false,
        }
    }

    fn is_image(&self) -> bool {
        self.file_path != "null"
    }
}

#[derive(Clone, PartialEq)]
pub struct Binding {
    pub code: KeyCode,
    pub mods: KeyModifiers,
    pub label: String,
    pub desc: String,
}

fn key_name_to_code(name: &str) -> Option<KeyCode> {
    Some(match name {
        "enter" | "return" => KeyCode::Enter,
        "esc" => KeyCode::Esc,
        "space" => KeyCode::Char(' '),
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "backspace" => KeyCode::Backspace,
        "tab" => KeyCode::Tab,
        _ => return None,
    })
}

/// Go's `getHelpChar`: whole-string substitution only.
fn help_label(s: &str) -> String {
    match s {
        "enter" => "↵".into(),
        "space" => "␣".into(),
        "up" => "↑".into(),
        "down" => "↓".into(),
        "right" => "→".into(),
        "left" => "←".into(),
        "backspace" => "⌫".into(),
        other => other.to_string(),
    }
}

impl Binding {
    /// Parse a config value like `esc`, `enter`, `ctrl+s`, `shift+down`, `Q`.
    fn from_str(raw: &str, desc: &str) -> Self {
        let mut code = KeyCode::Null;
        let mut mods = KeyModifiers::NONE;
        for part in raw.split('+') {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            let pl = p.to_ascii_lowercase();
            if pl == "ctrl" || pl == "control" {
                mods |= KeyModifiers::CONTROL;
            } else if pl == "shift" {
                mods |= KeyModifiers::SHIFT;
            } else if pl == "alt" || pl == "opt" {
                mods |= KeyModifiers::ALT;
            } else if let Some(c) = key_name_to_code(&pl) {
                code = c;
            } else {
                let c = p.chars().next().unwrap_or(' ');
                code = KeyCode::Char(c);
                if c.is_ascii_uppercase() {
                    mods |= KeyModifiers::SHIFT;
                }
            }
        }
        Binding {
            code,
            mods,
            label: help_label(raw.trim()),
            desc: desc.to_string(),
        }
    }

    fn matches(&self, code: KeyCode, mods: KeyModifiers) -> bool {
        code == self.code
            && (mods
                & (KeyModifiers::CONTROL
                    | KeyModifiers::SHIFT
                    | KeyModifiers::ALT
                    | KeyModifiers::SUPER))
                == self.mods
    }
}

/// All keybindings, parsed from the config (Go `keyMap` + `defaultOverrides`).
pub struct Keys {
    pub filter: Binding,
    pub quit: Binding,
    pub force_quit: Binding,
    pub more: Binding,
    pub choose: Binding,
    pub remove: Binding,
    pub clear_all: Binding,
    pub toggle_pin: Binding,
    pub toggle_pinned: Binding,
    pub preview: Binding,
    pub select_down: Binding,
    pub select_up: Binding,
    pub select_single: Binding,
    pub clear_selected: Binding,
    pub yank_filter: Binding,
    pub up: Binding,
    pub down: Binding,
    pub next_page: Binding,
    pub prev_page: Binding,
    pub home: Binding,
    pub end: Binding,
}

/// Go's 20 actions plus the port-only `clearAll` (default `D`, wipes the
/// whole history behind a confirmation prompt; Go has no such key).
const KEY_DEFAULTS: [(&str, &str); 21] = [
    ("filter", "/"),
    ("quit", "esc"),
    ("forceQuit", "Q"),
    ("more", "?"),
    ("choose", "enter"),
    ("remove", "backspace"),
    ("clearAll", "D"),
    ("togglePin", "p"),
    ("togglePinned", "tab"),
    ("preview", "space"),
    ("selectDown", "shift+down"),
    ("selectUp", "shift+up"),
    ("selectSingle", "s"),
    ("clearSelected", "S"),
    ("yankFilter", "ctrl+s"),
    ("up", "up"),
    ("down", "down"),
    ("nextPage", "right"),
    ("prevPage", "left"),
    ("home", "home"),
    ("end", "end"),
];

impl Keys {
    fn from_config(cfg: &config::Config) -> Self {
        let get = |name: &str, desc: &str| {
            let raw = cfg
                .key_bindings
                .get(name)
                .map(|s| s.as_str())
                .unwrap_or_else(|| KEY_DEFAULTS.iter().find(|(k, _)| *k == name).unwrap().1);
            Binding::from_str(raw, desc)
        };
        Keys {
            filter: get("filter", "filter"),
            quit: get("quit", "quit"),
            force_quit: get("forceQuit", "force quit"),
            more: get("more", "more"),
            choose: get("choose", "copy"),
            remove: get("remove", "delete"),
            clear_all: get("clearAll", "delete all"),
            toggle_pin: get("togglePin", "pin/unpin"),
            toggle_pinned: get("togglePinned", "show pinned"),
            preview: get("preview", "preview"),
            select_down: get("selectDown", "select down"),
            select_up: get("selectUp", "select up"),
            select_single: get("selectSingle", "select single"),
            clear_selected: get("clearSelected", "clear selected"),
            yank_filter: get("yankFilter", "yank filter results"),
            up: get("up", "up"),
            down: get("down", "down"),
            next_page: get("nextPage", "page down"),
            prev_page: get("prevPage", "page up"),
            home: get("home", "start"),
            end: get("end", "end"),
        }
    }
}

/// Full TUI application state (the port of Go's `app.Model`).
pub struct App {
    pub mode: Mode,
    pub keys: Keys,
    pub keep: bool,
    /// The `run` loop uses its own parameter; kept for parity with the Go model.
    #[allow(dead_code)]
    pub real_time: bool,

    /// Every entry in the history file, newest first.
    pub all: Vec<Entry>,
    /// Entries currently displayed (pinned view / filter applied).
    pub items: Vec<Entry>,
    pub cursor: usize,
    /// Direction of the last `selectDown`/`selectUp` (direction locking).
    pub prev_direction: Option<&'static str>,

    pub pinned_view: bool,
    pub full_help: bool,
    pub filtering: bool,
    pub filter_query: String,
    pub filter_active: bool,
    pub filter_term: String,

    pub pending: Vec<Entry>,
    pub confirm_index: usize,
    /// True when the confirmation prompt is for `clearAll` (wipe everything)
    /// instead of deleting the `pending` items.
    pub confirm_all: bool,

    pub preview_open: bool,
    pub preview_lines: Vec<String>,
    pub preview_top: usize,

    pub status: String,
    pub status_until: Option<Instant>,

    pub done: bool,
    pub exit_code: i32,
}

impl App {
    pub fn new(keep: bool, real_time: bool) -> Self {
        let cfg = config::get();
        let items = history::load_entries(&cfg.history_file).unwrap_or_default();
        let all: Vec<Entry> = items
            .iter()
            .map(|it| Entry::from_item(it, cfg.max_entry_length))
            .collect();
        App {
            mode: Mode::Normal,
            keys: Keys::from_config(cfg),
            keep,
            real_time,
            items: all.clone(),
            all,
            cursor: 0,
            prev_direction: None,
            pinned_view: false,
            full_help: false,
            filtering: false,
            filter_query: String::new(),
            filter_active: false,
            filter_term: String::new(),
            pending: Vec::new(),
            confirm_index: 0,
            confirm_all: false,
            preview_open: false,
            preview_lines: Vec::new(),
            preview_top: 0,
            status: String::new(),
            status_until: None,
            done: false,
            exit_code: 0,
        }
    }

    fn set_status(&mut self, s: &str) {
        self.status = s.to_string();
        self.status_until = Some(Instant::now() + STATUS_TTL);
    }

    fn clamp_cursor(&mut self) {
        if self.items.is_empty() {
            self.cursor = 0;
        } else {
            self.cursor = self.cursor.min(self.items.len() - 1);
        }
    }

    /// Rebuild all state from the history file (Go's real-time re-render
    /// builds a fresh model; the cursor is preserved by timestamp).
    fn reload(&mut self) {
        let cfg = config::get();
        let ts = self.items.get(self.cursor).map(|e| e.timestamp.clone());
        let items = history::load_entries(&cfg.history_file).unwrap_or_default();
        self.all = items
            .iter()
            .map(|it| Entry::from_item(it, cfg.max_entry_length))
            .collect();
        self.mode = Mode::Normal;
        self.filtering = false;
        self.filter_active = false;
        self.filter_query.clear();
        self.filter_term.clear();
        self.pending.clear();
        self.confirm_all = false;
        self.preview_open = false;
        self.preview_lines.clear();
        self.preview_top = 0;
        self.prev_direction = None;
        self.recompute();
        if let Some(ts) = &ts {
            self.cursor = self
                .items
                .iter()
                .position(|e| &e.timestamp == ts)
                .unwrap_or(0);
        }
    }

    /// Base list for the current view (pinned view shows pinned only).
    fn base_list(&self) -> Vec<Entry> {
        self.all
            .iter()
            .filter(|e| !self.pinned_view || e.pinned)
            .cloned()
            .collect()
    }

    /// Recompute `items` from the base list and the active filter.
    fn recompute(&mut self) {
        let base = self.base_list();
        let query = if self.filtering {
            self.filter_query.clone()
        } else if self.filter_active {
            self.filter_term.clone()
        } else {
            String::new()
        };
        if query.is_empty() {
            self.items = base;
        } else {
            let q = utils::strip_nonprintable(&query.to_lowercase());
            let mut scored: Vec<(usize, f64)> = Vec::new();
            let matcher = SkimMatcherV2::default();
            for (i, e) in base.iter().enumerate() {
                let hay = utils::strip_nonprintable(&e.title.to_lowercase());
                if let Some(score) = matcher.fuzzy_match(&hay, &q) {
                    scored.push((i, score as f64));
                }
            }
            scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            self.items = scored.iter().map(|(i, _)| base[*i].clone()).collect();
        }
        self.clamp_cursor();
    }

    /// Full-value of the items that contain the current filter term
    /// (case-insensitive substring, Go's `filterMatches`).
    fn filter_matches(&self) -> Vec<String> {
        let term = if self.filtering {
            self.filter_query.to_lowercase()
        } else {
            self.filter_term.to_lowercase()
        };
        self.items
            .iter()
            .filter(|e| e.title_full.to_lowercase().contains(&term))
            .map(|e| e.title_full.clone())
            .collect()
    }

    fn yank_filter_matches(&mut self) {
        let matches = self.filter_matches();
        if !matches.is_empty() {
            if let Err(e) = clipboard::copy_text(&matches.join("\n")) {
                crate::logger::error(&format!("failed to copy filtered items: {e}"));
            }
            self.set_status(&format!("Copied {} filtered item(s)", matches.len()));
        }
    }

    /// Reset the filter completely (Go's `ResetFilter`).
    fn reset_filter(&mut self) {
        self.filtering = false;
        self.filter_active = false;
        self.filter_query.clear();
        self.filter_term.clear();
        self.recompute();
    }

    /// Toggle between the normal and the pinned-only view (Go's
    /// `togglePinView`): always re-reads the history from disk.
    fn toggle_pinned_view(&mut self) {
        self.pinned_view = !self.pinned_view;
        self.reload();
        if self.items.is_empty() && self.pinned_view {
            self.pinned_view = false;
            self.reload();
            self.set_status("No pinned items");
        }
    }

    fn reset_selected(&mut self) {
        for e in &mut self.items {
            e.selected = false;
        }
    }

    fn remove_timestamps(&mut self, timestamps: &[&str]) {
        let set: HashSet<&str> = timestamps.iter().copied().collect();
        self.items
            .retain(|e| !set.contains(e.timestamp.as_str()));
        self.all.retain(|e| !set.contains(e.timestamp.as_str()));
        self.clamp_cursor();
    }

    fn selected_indices(&self) -> Vec<usize> {
        (0..self.items.len())
            .filter(|&i| self.items[i].selected)
            .collect()
    }

    /// `choose` key: copy the cursor item (plus any multi-selected items,
    /// cursor last) to the system clipboard. A bare image item goes back
    /// to the clipboard as an image (Go's `CopyImage`); multi-selection
    /// always copies text.
    fn choose(&mut self) {
        let cur = self.cursor;
        let selected = self.selected_indices();

        if selected.is_empty() && self.items[cur].is_image() {
            let path = self.items[cur].file_path.clone();
            if let Err(e) = clipboard::copy_image(std::path::Path::new(&path)) {
                crate::logger::error(&format!("failed to copy image to clipboard: {e}"));
                return;
            }
            if self.keep {
                self.set_status(&format!("Copied to clipboard: {}", self.items[cur].title));
            } else {
                self.done = true;
                self.exit_code = 0;
            }
            return;
        }

        let full = self.items[cur].title_full.clone();
        let yank = if selected.is_empty() {
            full
        } else {
            let mut out = String::new();
            for &i in &selected {
                if self.items[i].title_full != full {
                    out.push_str(&self.items[i].title_full);
                    out.push('\n');
                }
            }
            out.push_str(&full);
            out
        };
        if let Err(e) = clipboard::copy_text(&yank) {
            crate::logger::error(&format!("failed to copy to clipboard: {e}"));
            return;
        }
        if self.keep {
            if selected.is_empty() {
                self.set_status(&format!("Copied to clipboard: {}", self.items[cur].title));
            } else {
                self.set_status("Copied to clipboard: *selected items*");
            }
        } else {
            self.done = true;
            self.exit_code = 0;
        }
    }

    /// `remove` key: delete the cursor item plus multi-selected items,
    /// asking for confirmation when any of them is pinned.
    fn remove_items(&mut self) {
        let cur = self.cursor;
        let mut pending: Vec<Entry> = Vec::new();
        pending.push(self.items[cur].clone());
        let mut any_pinned = self.items[cur].pinned;
        for (i, e) in self.items.iter().enumerate() {
            if e.selected && i != cur {
                pending.push(e.clone());
                any_pinned |= e.pinned;
            }
        }
        if any_pinned {
            self.pending = pending;
            self.confirm_index = 0;
            self.mode = Mode::Confirmation;
            return;
        }
        let ts: Vec<&str> = pending.iter().map(|e| e.timestamp.as_str()).collect();
        let status = if pending.len() > 1 {
            "Deleted: *selected items*".to_string()
        } else {
            format!("Deleted: {}", pending[0].title)
        };
        if let Err(e) = history::delete_by_timestamps(&config::get().history_file, &ts) {
            crate::logger::error(&format!("failed to delete items: {e}"));
        }
        self.remove_timestamps(&ts);
        self.set_status(&status);
    }

    /// `clearAll` key: wipe the whole history — pinned items included, so
    /// it always goes through the confirmation prompt.
    fn clear_all(&mut self) {
        if self.all.is_empty() {
            self.set_status("History is already empty");
            return;
        }
        self.confirm_all = true;
        self.confirm_index = 0;
        self.mode = Mode::Confirmation;
    }

    fn confirm_select(&mut self) {
        if self.confirm_index == 0 {
            self.pending.clear();
            self.confirm_all = false;
            self.mode = Mode::Normal;
            return;
        }
        if self.confirm_all {
            self.confirm_all = false;
            self.mode = Mode::Normal;
            if let Err(e) = history::clear(&config::get().history_file, "all") {
                crate::logger::error(&format!("failed to clear history: {e}"));
                return;
            }
            self.all.clear();
            self.cursor = 0;
            self.reset_filter();
            self.set_status("Cleared all history");
            return;
        }
        let pending = std::mem::take(&mut self.pending);
        let ts: Vec<&str> = pending.iter().map(|e| e.timestamp.as_str()).collect();
        let status = if pending.len() == 1 {
            format!("Deleted: {}", pending[0].title_full)
        } else {
            "Deleted: *selected items*".to_string()
        };
        if let Err(e) = history::delete_by_timestamps(&config::get().history_file, &ts) {
            crate::logger::error(&format!("failed to delete items: {e}"));
        }
        self.remove_timestamps(&ts);
        self.mode = Mode::Normal;
        self.set_status(&status);
    }

    fn toggle_pin(&mut self) {
        let cur = self.cursor;
        let title = self.items[cur].title.clone();
        let ts = self.items[cur].timestamp.clone();
        let old = match history::toggle_pin(&config::get().history_file, &ts) {
            Ok(o) => o,
            Err(e) => {
                crate::logger::error(&format!("failed to toggle pin: {e}"));
                return;
            }
        };
        let was_pinned = old.unwrap_or(false);
        for e in &mut self.all {
            if e.timestamp == ts {
                e.pinned = !was_pinned;
            }
        }
        self.items[cur].pinned = !was_pinned;
        // Go: a pin toggle while filtered resets the filter.
        if self.filter_active || self.filtering {
            self.reset_filter();
        }
        let verb = if was_pinned { "Unpinned" } else { "Pinned" };
        self.set_status(&format!("{verb}: {title}"));
    }

    /// `selectDown`/`selectUp` with direction locking (Go's `toggleSelected`).
    fn select(&mut self, dir: &'static str) {
        if self.filter_active || self.filtering {
            self.set_status("cannot select items with filter applied");
            return;
        }
        let cur = self.cursor;
        if self.prev_direction.is_none() {
            self.prev_direction = Some(dir);
        }
        let was_selected = self.items[cur].selected;
        if was_selected {
            self.items[cur].selected = false;
        } else if self.prev_direction == Some(dir) {
            self.items[cur].selected = true;
        } else {
            self.prev_direction = None;
        }
        if dir == "down" {
            if cur + 1 < self.items.len() {
                self.cursor += 1;
            }
        } else if cur > 0 {
            self.cursor -= 1;
        }
    }

    fn select_single(&mut self) {
        if self.filter_active || self.filtering {
            self.set_status("cannot select items with filter applied");
            return;
        }
        self.prev_direction = None;
        self.items[self.cursor].selected = !self.items[self.cursor].selected;
    }

    fn open_preview(&mut self) {
        let cur = self.cursor;
        // Image items have no text body; preview the stored file path.
        if self.items[cur].is_image() {
            self.preview_lines = vec![self.items[cur].file_path.clone()];
        } else {
            self.preview_lines = self.items[cur].title_full.lines().map(String::from).collect();
        }
        self.preview_top = 0;
        self.preview_open = true;
    }

    fn exit(&mut self, code: i32) {
        self.done = true;
        self.exit_code = code;
    }

    /// Entry point for every key event (Go's `Update`).
    pub fn on_key(&mut self, ev: &KeyEvent) {
        if ev.kind != KeyEventKind::Press {
            return;
        }
        if self.mode == Mode::Confirmation {
            self.on_confirm_key(ev.code, ev.modifiers);
        } else if self.filtering {
            self.on_filter_key(ev.code, ev.modifiers);
        } else if self.preview_open {
            self.on_preview_key(ev.code, ev.modifiers);
        } else {
            self.on_main_key(ev.code, ev.modifiers);
        }
    }

    fn on_main_key(&mut self, code: KeyCode, mods: KeyModifiers) {
        let k = &self.keys;
        if k.filter.matches(code, mods) {
            if self.full_help {
                self.full_help = false;
            }
            self.start_filtering();
            return;
        }
        // Global action: works even when the current view is empty (the
        // empty-list gate below only restricts navigation keys).
        if k.clear_all.matches(code, mods) {
            self.clear_all();
            return;
        }
        // With an empty list only a handful of keys work (Go parity).
        if self.items.is_empty() {
            if k.more.matches(code, mods) {
                self.full_help = !self.full_help;
            } else if k.toggle_pinned.matches(code, mods) {
                self.toggle_pinned_view();
            } else if k.quit.matches(code, mods) {
                if self.pinned_view {
                    self.toggle_pinned_view();
                } else {
                    self.exit(1);
                }
            } else if k.force_quit.matches(code, mods) {
                self.exit(1);
            }
            return;
        }
        if k.choose.matches(code, mods) {
            self.choose();
        } else if k.remove.matches(code, mods) {
            self.remove_items();
        } else if k.toggle_pin.matches(code, mods) {
            self.toggle_pin();
        } else if k.toggle_pinned.matches(code, mods) {
            self.toggle_pinned_view();
        } else if k.select_down.matches(code, mods) {
            self.select("down");
        } else if k.select_up.matches(code, mods) {
            self.select("up");
        } else if k.select_single.matches(code, mods) {
            self.select_single();
        } else if k.clear_selected.matches(code, mods) {
            self.reset_selected();
        } else if k.yank_filter.matches(code, mods) {
            self.set_status("no filtered items");
        } else if k.more.matches(code, mods) {
            self.full_help = !self.full_help;
        } else if k.up.matches(code, mods) {
            self.prev_direction = None;
            if self.cursor > 0 {
                self.cursor -= 1;
            }
        } else if k.down.matches(code, mods) {
            self.prev_direction = None;
            if self.cursor + 1 < self.items.len() {
                self.cursor += 1;
            }
        } else if k.next_page.matches(code, mods) {
            self.prev_direction = None;
            let page = self.cursor / PAGE_SIZE + 1;
            self.cursor = ((page + 1) * PAGE_SIZE).min(self.items.len() - 1);
        } else if k.prev_page.matches(code, mods) {
            self.prev_direction = None;
            let page = self.cursor / PAGE_SIZE;
            self.cursor = if page > 0 { (page - 1) * PAGE_SIZE } else { 0 };
        } else if k.home.matches(code, mods) {
            self.prev_direction = None;
            self.cursor = 0;
        } else if k.end.matches(code, mods) {
            self.prev_direction = None;
            self.cursor = self.items.len() - 1;
        } else if k.preview.matches(code, mods) {
            self.open_preview();
        } else if k.quit.matches(code, mods) {
            if self.filter_active {
                self.reset_filter();
            } else {
                self.exit(1);
            }
        } else if k.force_quit.matches(code, mods) {
            self.exit(1);
        }
    }

    fn start_filtering(&mut self) {
        self.filtering = true;
        self.filter_query.clear();
        self.recompute();
    }

    /// Keys while the filter input is active (Go's filterKeymap): only
    /// printable input, Enter (apply), Esc (cancel) and yankFilter work.
    fn on_filter_key(&mut self, code: KeyCode, mods: KeyModifiers) {
        if code == KeyCode::Enter {
            self.filter_term = self.filter_query.clone();
            self.filter_active = !self.filter_term.is_empty();
            self.filtering = false;
            self.recompute();
        } else if code == KeyCode::Esc {
            self.reset_filter();
        } else if self.keys.yank_filter.matches(code, mods) {
            self.yank_filter_matches();
        } else if let KeyCode::Char(c) = code {
            if c == ' ' || c.is_ascii_graphic() {
                self.filter_query.push(c);
                self.recompute();
            }
        } else if code == KeyCode::Backspace {
            self.filter_query.pop();
            self.recompute();
        }
    }

    /// Keys while the preview is open (Go's previewKeymap).
    fn on_preview_key(&mut self, code: KeyCode, mods: KeyModifiers) {
        let k = &self.keys;
        let lines = self.preview_lines.len();
        if k.up.matches(code, mods) {
            self.preview_top = self.preview_top.saturating_sub(1);
        } else if k.down.matches(code, mods) {
            if self.preview_top + 1 < lines {
                self.preview_top += 1;
            }
        } else if k.next_page.matches(code, mods) {
            self.preview_top = (self.preview_top + PREVIEW_PAGE)
                .min(lines.saturating_sub(1));
        } else if k.prev_page.matches(code, mods) {
            self.preview_top = self.preview_top.saturating_sub(PREVIEW_PAGE);
        } else if k.choose.matches(code, mods) {
            self.choose();
        } else if k.preview.matches(code, mods) || k.quit.matches(code, mods) {
            self.preview_open = false;
            self.preview_top = 0;
        } else if k.force_quit.matches(code, mods) {
            self.exit(1);
        }
    }

    /// Keys while the delete-pinned confirmation is shown (Go's
    /// confirmationKeymap): up/down move No/Yes, choose selects, back
    /// (the quit binding) goes back.
    fn on_confirm_key(&mut self, code: KeyCode, mods: KeyModifiers) {
        let k = &self.keys;
        if k.up.matches(code, mods) {
            self.confirm_index = 0;
        } else if k.down.matches(code, mods) {
            self.confirm_index = 1;
        } else if k.choose.matches(code, mods) {
            self.confirm_select();
        } else if k.quit.matches(code, mods) {
            self.pending.clear();
            self.confirm_all = false;
            self.mode = Mode::Normal;
        } else if k.force_quit.matches(code, mods) {
            self.exit(1);
        }
    }

    /// Row -> item index for mouse events (items start at `ITEMS_START`).
    fn item_row(&self, row: u16) -> Option<usize> {
        let per = view::lines_per_item();
        let idx = (row as usize).saturating_sub(ITEMS_START) / per;
        if idx < self.items.len() {
            Some(idx)
        } else {
            None
        }
    }

    /// Mouse events (Go: gated on `EnableMouse`, disabled in the preview).
    pub fn on_mouse(&mut self, ev: MouseEvent) {
        if self.preview_open {
            return;
        }
        match ev.kind {
            MouseEventKind::Moved => {
                if let Some(row) = self.item_row(ev.row) {
                    self.cursor = row;
                }
            }
            MouseEventKind::Down(button) => match button {
                crossterm::event::MouseButton::Left => {
                    if self.mode == Mode::Confirmation {
                        if let Some(row) = self.item_row(ev.row) {
                            self.confirm_index = row.min(1);
                            self.confirm_select();
                        }
                    } else {
                        self.choose();
                    }
                }
                crossterm::event::MouseButton::Right => {
                    if self.mode != Mode::Confirmation {
                        if let Some(row) = self.item_row(ev.row) {
                            self.items[row].selected = !self.items[row].selected;
                            self.cursor = row;
                        }
                    }
                }
                _ => {}
            },
            MouseEventKind::ScrollUp => {
                if self.cursor > 0 {
                    self.cursor -= 1;
                }
            }
            MouseEventKind::ScrollDown => {
                if self.items.len() > 1 {
                    self.cursor = (self.cursor + 1).min(self.items.len() - 1);
                }
            }
            _ => {}
        }
    }
}

fn file_mtime(path: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

/// Run the TUI and return the process exit code (0 = copied, 1 = quit).
pub fn run(keep: bool, real_time: bool, theme: &Theme) -> i32 {
    crate::procs::kill_tuis();
    let cfg = config::get();
    let mut app = App::new(keep, real_time);
    let mut terminal = ratatui::init();
    if cfg.enable_mouse {
        let _ = crossterm::queue!(
            std::io::stdout(),
            crossterm::event::EnableMouseCapture
        );
    }
    let poll = Duration::from_millis(u64::max(cfg.poll_interval as u64, 10));
    let mut mtime = if real_time { file_mtime(&cfg.history_file) } else { None };
    let result = loop {
        if let Some(until) = app.status_until {
            if Instant::now() >= until {
                app.status.clear();
                app.status_until = None;
            }
        }
        let _ = terminal.draw(|f| view::draw(f, &app, theme));
        if app.done {
            break app.exit_code;
        }
        let timeout = if real_time { poll } else { Duration::from_millis(50) };
        match crossterm::event::poll(timeout) {
            Ok(true) => match crossterm::event::read() {
                Ok(event) => match event {
                    crossterm::event::Event::Key(ev) if ev.kind == KeyEventKind::Press => {
                        app.on_key(&ev);
                    }
                    crossterm::event::Event::Mouse(ev) if cfg.enable_mouse => {
                        app.on_mouse(ev);
                    }
                    _ => {}
                },
                Err(e) => {
                    crate::logger::error(&format!("event read failed: {e}"));
                }
            },
            Ok(false) if real_time => {
                match file_mtime(&cfg.history_file) {
                    Some(new) if Some(new) != mtime => {
                        mtime = Some(new);
                        app.reload();
                    }
                    _ => {}
                };
            }
            Ok(false) => {}
            Err(e) => {
                crate::logger::error(&format!("event poll failed: {e}"));
            }
        };
    };
    if cfg.enable_mouse {
        let _ = crossterm::queue!(
            std::io::stdout(),
            crossterm::event::DisableMouseCapture
        );
    }
    ratatui::restore();
    result
}
