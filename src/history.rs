//! Clipboard history storage. The JSON layout on disk is byte-compatible with
//! the Go version: text items carry the literal string `"null"` as their
//! `filePath`, image items carry an absolute path.
//!
//! Mutations are exposed as standalone functions that acquire an advisory
//! lock, re-read the file, mutate, and write back atomically — the same
//! read-modify-write pattern the Go version uses, which keeps the long-lived
//! TUI and the short-lived `--wl-store` watcher from clobbering each other.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use anyhow::{anyhow, Result};
use chrono::Duration;
use serde::{Deserialize, Serialize};

use crate::config;
use crate::utils;

/// Sentinel `filePath` value marking a text (non-image) item.
const NULL_PATH: &str = "null";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardItem {
    pub value: String,
    pub recorded: String,
    pub file_path: String,
    pub pinned: bool,
}

impl ClipboardItem {
    pub fn is_image(&self) -> bool {
        self.file_path != NULL_PATH
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct HistoryFile {
    #[serde(rename = "clipboardHistory")]
    items: Vec<ClipboardItem>,
}

/// Hold an advisory `flock` for the duration of a mutation. Released when
/// dropped (the underlying fd closes). The `File` is never read; it exists
/// only to keep the locked fd alive.
#[allow(dead_code)]
struct LockFile(std::fs::File);

fn acquire_lock(path: &Path) -> Option<LockFile> {
    use std::os::unix::io::AsRawFd;
    let lock_path = path.with_extension("lock");
    let f = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .open(&lock_path)
        .ok()?;
    // `LOCK_EX` (without `LOCK_NB`) blocks until the lock is available.
    // SAFETY: `f`'s raw fd is valid and owned by this process.
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) } == 0 {
        Some(LockFile(f))
    } else {
        None
    }
}

fn read_file(path: &Path) -> Result<Vec<ClipboardItem>> {
    match fs::read_to_string(path) {
        Ok(s) if !s.trim().is_empty() => {
            let data: HistoryFile = serde_json::from_str(&s)
                .map_err(|e| anyhow!("failed to parse {}: {e}", path.display()))?;
            Ok(data.items)
        }
        _ => Ok(Vec::new()),
    }
}

fn write_file(path: &Path, items: &[ClipboardItem]) -> Result<()> {
    let file = HistoryFile {
        items: items.to_vec(),
    };
    let json = serde_json::to_string(&file)
        .map_err(|e| anyhow!("failed to serialize history: {e}"))?;
    if let Some(parent) = path.parent() {
        if parent != Path::new("") {
            let _ = fs::create_dir_all(parent);
        }
    }
    let tmp = path.with_file_name(format!(
        "{}.tmp-{}",
        path.file_name()
            .and_then(|f| f.to_str())
            .unwrap_or("clipboard_history.json"),
        std::process::id()
    ));
    fs::write(&tmp, json).map_err(|e| anyhow!("failed writing history: {e}"))?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(anyhow!("failed saving history: {e}"));
    }
    Ok(())
}

/// Go's `isItemDuplicate`: text items duplicate by value, image items by
/// the byte-length identifier in their title (Go's `GetImgIdentifier`).
fn is_item_duplicate(item: &ClipboardItem, new: &ClipboardItem) -> bool {
    match (item.file_path == NULL_PATH, new.file_path == NULL_PATH) {
        (true, true) => item.value == new.value,
        (false, false) => utils::img_identifier(&item.value) == utils::img_identifier(&new.value),
        _ => false,
    }
}

/// Drop unpinned items older than the configured `deleteAfter`.
fn apply_expiry(items: Vec<ClipboardItem>) -> Vec<ClipboardItem> {
    let cfg = config::get();
    if cfg.delete_after <= 0 {
        return items;
    }
    let now = chrono::Local::now().naive_local();
    items
        .into_iter()
        .filter(|item| {
            if item.pinned {
                return true;
            }
            match utils::parse_recorded(&item.recorded) {
                Some(recorded) => {
                    let deletion_time = recorded + Duration::seconds(cfg.delete_after as i64);
                    !(deletion_time < now)
                }
                None => true,
            }
        })
        .collect()
}

fn delete_all_images() {
    let cfg = config::get();
    if let Ok(entries) = fs::read_dir(&cfg.temp_dir) {
        for entry in entries.flatten() {
            if entry.path().is_file() {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

/// A loaded, lock-guarded history used to perform a single mutation.
struct History {
    path: std::path::PathBuf,
    items: Vec<ClipboardItem>,
    _lock: Option<LockFile>,
}

impl History {
    fn load_for_edit(path: &Path) -> Result<Self> {
        let lock = acquire_lock(path);
        let items = apply_expiry(read_file(path)?);
        Ok(History {
            path: path.to_path_buf(),
            items,
            _lock: lock,
        })
    }

    fn save(&self) -> Result<()> {
        write_file(&self.path, &self.items)
    }

    fn add_text(&mut self, value: &str) {
        self.insert(ClipboardItem {
            value: utils::sanitize_chars(value),
            recorded: utils::now_string(),
            file_path: NULL_PATH.to_string(),
            pinned: false,
        });
    }

    fn add_image(&mut self, title: &str, file_path: &str) {
        self.insert(ClipboardItem {
            value: utils::sanitize_chars(title),
            recorded: utils::now_string(),
            file_path: file_path.to_string(),
            pinned: false,
        });
    }

    /// Insert `item` at the top, collapsing duplicates (inheriting their pin
    /// state, deleting the superseded image files) and trimming to
    /// `max_history` — Go's `AddClipboardItem` core.
    fn insert(&mut self, mut item: ClipboardItem) {
        let cfg = config::get();

        if !cfg.allow_duplicates {
            let mut dup_ts: Vec<String> = Vec::new();
            let mut inherited_pinned = false;
            for other in &self.items {
                if is_item_duplicate(other, &item) {
                    dup_ts.push(other.recorded.clone());
                    if other.pinned {
                        inherited_pinned = true;
                    }
                }
            }
            if !dup_ts.is_empty() {
                let dup_set: HashSet<&str> = dup_ts.iter().map(|s| s.as_str()).collect();
                self.items.retain(|it| {
                    if dup_set.contains(it.recorded.as_str()) {
                        if it.is_image() {
                            let _ = fs::remove_file(&it.file_path);
                        }
                        false
                    } else {
                        true
                    }
                });
            }
            item.pinned = inherited_pinned;
        }

        self.items.insert(0, item);

        // Trim down to max_history: drop the oldest unpinned entry.
        if self.items.len() > cfg.max_history {
            if let Some(pos) = (0..self.items.len()).rev().find(|&i| !self.items[i].pinned) {
                let dropped = self.items.remove(pos);
                if dropped.is_image() {
                    let _ = fs::remove_file(&dropped.file_path);
                }
            }
        }
    }

    fn delete_by_timestamps(&mut self, timestamps: &[&str]) {
        if timestamps.is_empty() {
            return;
        }
        let to_delete: HashSet<&str> = timestamps.iter().copied().collect();
        let mut kept = Vec::with_capacity(self.items.len());
        for item in std::mem::take(&mut self.items) {
            if to_delete.contains(item.recorded.as_str()) {
                if item.is_image() {
                    let _ = fs::remove_file(&item.file_path);
                }
                continue;
            }
            kept.push(item);
        }
        self.items = kept;
    }

    /// Toggle the pinned state of the item recorded at `timestamp`.
    /// Returns the previous pinned state, or `None` if no item matched.
    fn toggle_pin(&mut self, timestamp: &str) -> Option<bool> {
        for item in &mut self.items {
            if item.recorded == timestamp {
                let old = item.pinned;
                item.pinned = !old;
                return Some(old);
            }
        }
        None
    }

    fn clear(&mut self, kind: &str) {
        match kind {
            "all" => {
                delete_all_images();
                self.items.clear();
            }
            "images" => {
                self.items.retain(|it| !it.is_image());
                delete_all_images();
            }
            "text" => {
                self.items.retain(|it| it.is_image());
            }
            _ => {
                self.items.retain(|it| it.pinned);
            }
        }
    }

    fn sanitize(&mut self) {
        let mut kept = Vec::with_capacity(self.items.len());
        for mut item in std::mem::take(&mut self.items) {
            if item.is_image() {
                if Path::new(&item.file_path).exists() {
                    kept.push(item);
                }
            } else {
                item.value = utils::sanitize_chars(&item.value);
                kept.push(item);
            }
        }
        self.items = kept;
    }
}

/* Public, lock-guarded operations. */

/// Read-only snapshot of the history (with `deleteAfter` expiry applied).
pub fn load_entries(path: &Path) -> Result<Vec<ClipboardItem>> {
    Ok(apply_expiry(read_file(path)?))
}

pub fn add_text(path: &Path, value: &str) -> Result<()> {
    let mut h = History::load_for_edit(path)?;
    h.add_text(value);
    h.save()
}

pub fn add_image(path: &Path, title: &str, file_path: &str) -> Result<()> {
    let mut h = History::load_for_edit(path)?;
    h.add_image(title, file_path);
    h.save()
}

pub fn delete_by_timestamps(path: &Path, timestamps: &[&str]) -> Result<()> {
    let mut h = History::load_for_edit(path)?;
    h.delete_by_timestamps(timestamps);
    h.save()
}

pub fn toggle_pin(path: &Path, timestamp: &str) -> Result<Option<bool>> {
    let mut h = History::load_for_edit(path)?;
    let old = h.toggle_pin(timestamp);
    h.save()?;
    Ok(old)
}

pub fn clear(path: &Path, kind: &str) -> Result<()> {
    let mut h = History::load_for_edit(path)?;
    h.clear(kind);
    h.save()
}

pub fn sanitize(path: &Path) -> Result<()> {
    let mut h = History::load_for_edit(path)?;
    h.sanitize();
    h.save()
}

/// Create the history file with an empty `clipboardHistory` array when it does
/// not exist (4-space pretty JSON, matching the Go version).
pub fn ensure_history_file(path: &Path) -> Result<()> {
    if !path.exists() {
        if let Some(parent) = path.parent() {
            if parent != Path::new("") {
                fs::create_dir_all(parent)?;
            }
        }
        let file = HistoryFile::default();
        let value = serde_json::json!({ "clipboardHistory": file.items });
        fs::write(path, config::pretty4(value))
            .map_err(|e| anyhow!("failed creating history file: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_null_path_is_text() {
        let text = ClipboardItem {
            value: "hi".into(),
            recorded: "2026-01-01 00:00:00.000000000".into(),
            file_path: NULL_PATH.into(),
            pinned: false,
        };
        assert!(!text.is_image());
        let img = ClipboardItem {
            value: "img".into(),
            recorded: "2026-01-01 00:00:00.000000000".into(),
            file_path: "/tmp/x.png".into(),
            pinned: false,
        };
        assert!(img.is_image());
    }

    #[test]
    fn test_is_item_duplicate() {
        let text_a = ClipboardItem {
            value: "hi".into(),
            recorded: "r1".into(),
            file_path: NULL_PATH.into(),
            pinned: false,
        };
        let text_b = ClipboardItem {
            value: "hi".into(),
            recorded: "r2".into(),
            file_path: NULL_PATH.into(),
            pinned: false,
        };
        let text_c = ClipboardItem {
            value: "bye".into(),
            recorded: "r3".into(),
            file_path: NULL_PATH.into(),
            pinned: false,
        };
        let img_a = ClipboardItem {
            value: "📷 12345-1.png".into(),
            recorded: "r4".into(),
            file_path: "/tmp/12345-1.png".into(),
            pinned: false,
        };
        let img_same = ClipboardItem {
            value: "📷 12345-999.png".into(),
            recorded: "r5".into(),
            file_path: "/tmp/12345-999.png".into(),
            pinned: false,
        };
        let img_diff = ClipboardItem {
            value: "📷 99999-1.png".into(),
            recorded: "r6".into(),
            file_path: "/tmp/99999-1.png".into(),
            pinned: false,
        };

        assert!(is_item_duplicate(&text_a, &text_b)); // same text value
        assert!(!is_item_duplicate(&text_a, &text_c));
        assert!(is_item_duplicate(&img_a, &img_same)); // same byte length
        assert!(!is_item_duplicate(&img_a, &img_diff));
        assert!(!is_item_duplicate(&text_a, &img_a)); // mixed kinds never
    }

    #[test]
    fn test_camel_case_serialization() {
        let item = ClipboardItem {
            value: "hi".into(),
            recorded: "r".into(),
            file_path: "null".into(),
            pinned: true,
        };
        let json = serde_json::to_string(&item).unwrap();
        assert_eq!(
            json,
            r#"{"value":"hi","recorded":"r","filePath":"null","pinned":true}"#
        );
    }
}
