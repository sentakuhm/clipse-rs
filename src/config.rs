//! Configuration loading. The JSON layout on disk is compatible with the
//! Go version of clipse: missing keys fall back to the built-in defaults.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{anyhow, Result};
use serde::Deserialize;

use crate::utils;

pub const APP_NAME: &str = "clipse";
const CONFIG_FILE: &str = "config.json";

static CONFIG: OnceLock<Config> = OnceLock::new();

/// Returns the loaded configuration. `Config::init` must have run first.
pub fn get() -> &'static Config {
    CONFIG
        .get()
        .expect("config::init() was not called")
}

#[derive(Clone, Debug, Default)]
pub struct ImageDisplay {
    pub r#type: String,
    pub scale_x: i64,
    pub scale_y: i64,
    pub height_cut: i64,
}

#[derive(Clone, Debug, Default)]
pub struct AutoPaste {
    pub enabled: bool,
    pub keybind: String,
    pub buffer: i64,
}

/// Glyphs used by the TUI and the image item titles.
#[derive(Clone, Debug)]
pub struct Icons {
    /// Pin marker shown next to pinned entries (colored by the theme's
    /// `PinIndicatorColor`).
    pub pin: String,
    /// Prefix stored in image item titles: `<icon> <fileName>`.
    pub image: String,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub allow_duplicates: bool,
    pub history_file: PathBuf,
    pub max_history: usize,
    pub delete_after: i64,
    pub log_file: PathBuf,
    pub poll_interval: i64,
    pub max_entry_length: usize,
    pub theme_file: PathBuf,
    pub temp_dir: PathBuf,
    pub key_bindings: HashMap<String, String>,
    pub image_display: ImageDisplay,
    pub excluded_apps: Vec<String>,
    pub auto_paste: AutoPaste,
    pub enable_mouse: bool,
    pub enable_description: bool,
    pub icons: Icons,
}

/// Raw on-disk shape: every field optional so that missing keys
/// fall back to the defaults (same semantics as the Go version).
#[derive(Deserialize, Default)]
#[serde(default)]
struct RawConfig {
    #[serde(rename = "allowDuplicates")]
    allow_duplicates: Option<bool>,
    #[serde(rename = "historyFile")]
    history_file: Option<String>,
    #[serde(rename = "maxHistory")]
    max_history: Option<usize>,
    #[serde(rename = "deleteAfter")]
    delete_after: Option<i64>,
    #[serde(rename = "logFile")]
    log_file: Option<String>,
    #[serde(rename = "pollInterval")]
    poll_interval: Option<i64>,
    #[serde(rename = "maxEntryLength")]
    max_entry_length: Option<usize>,
    #[serde(rename = "themeFile")]
    theme_file: Option<String>,
    #[serde(rename = "tempDir")]
    temp_dir: Option<String>,
    #[serde(rename = "keyBindings")]
    key_bindings: Option<HashMap<String, String>>,
    #[serde(rename = "imageDisplay")]
    image_display: Option<RawImageDisplay>,
    #[serde(rename = "excludedApps")]
    excluded_apps: Option<Vec<String>>,
    #[serde(rename = "autoPaste")]
    auto_paste: Option<RawAutoPaste>,
    #[serde(rename = "enableMouse")]
    enable_mouse: Option<bool>,
    #[serde(rename = "enableDescription")]
    enable_description: Option<bool>,
    #[serde(rename = "icons")]
    icons: Option<RawIcons>,
}

/// Raw `icons` object. The image glyph doubles as the stored title prefix
/// (`<icon> <fileName>`), so both must stay a single whitespace-free token.
#[derive(Deserialize, Default)]
struct RawIcons {
    pin: Option<String>,
    image: Option<String>,
}

#[derive(Deserialize, Default)]
struct RawImageDisplay {
    r#type: Option<String>,
    #[serde(rename = "scaleX")]
    scale_x: Option<i64>,
    #[serde(rename = "scaleY")]
    scale_y: Option<i64>,
    #[serde(rename = "heightCut")]
    height_cut: Option<i64>,
}

#[derive(Deserialize, Default)]
struct RawAutoPaste {
    enabled: Option<bool>,
    keybind: Option<String>,
    buffer: Option<i64>,
}

fn default_key_bindings() -> HashMap<String, String> {
    [
        ("filter", "/"),
        ("quit", "esc"),
        ("forceQuit", "Q"),
        ("more", "?"),
        ("choose", "enter"),
        ("remove", "backspace"),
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
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

/// Defaults are Nerd Font Font Awesome glyphs ("thumbtack" U+F08D and
/// "image" U+F03E) — the closest terminal-renderable stand-ins for
/// Lucide's pin and image icons: Nerd Fonts ships no Lucide set, and
/// Lucide's own `lucide.ttf` codepoints are unstable between releases.
/// Both are monochrome, so the theme's `PinIndicatorColor` (yellow by
/// default) actually applies to the pin.
fn default_icons() -> Icons {
    Icons {
        pin: "\u{f08d}".into(),
        image: "\u{f03e}".into(),
    }
}

/// Trim an icon override; reject empty or whitespace-containing values
/// (whitespace would break the image title's first-space split used by
/// `utils::img_identifier`).
fn sanitize_icon(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() || t.chars().any(|c| c.is_whitespace()) {
        return None;
    }
    Some(t.to_string())
}

fn default_excluded_apps() -> Vec<String> {
    [
        "1Password",
        "Bitwarden",
        "KeePassXC",
        "LastPass",
        "Dashlane",
        "Password Safe",
        "Keychain Access",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

fn default_config() -> Config {
    Config {
        allow_duplicates: false,
        history_file: PathBuf::from("clipboard_history.json"),
        max_history: 100,
        delete_after: 0,
        log_file: PathBuf::from("clipse.log"),
        poll_interval: 50,
        max_entry_length: 65,
        theme_file: PathBuf::from("custom_theme.json"),
        temp_dir: PathBuf::from("tmp_files"),
        key_bindings: default_key_bindings(),
        image_display: ImageDisplay {
            r#type: "basic".into(),
            scale_x: 9,
            scale_y: 9,
            height_cut: 2,
        },
        excluded_apps: default_excluded_apps(),
        auto_paste: AutoPaste {
            enabled: false,
            keybind: "ctrl+v".into(),
            buffer: 10,
        },
        enable_mouse: true,
        enable_description: true,
        icons: default_icons(),
    }
}

/// Expand `~`, environment variables and relative paths (relative to `base_dir`).
pub fn expand_path(raw: &str, base_dir: &Path) -> PathBuf {
    let s = raw.trim();
    let expanded = if let Some(rest) = s.strip_prefix('~') {
        let home = std::env::var("HOME").unwrap_or_default();
        PathBuf::from(home).join(rest.trim_start_matches('/'))
    } else {
        PathBuf::from(utils::expand_env(s))
    };
    if expanded.is_absolute() {
        expanded
    } else {
        base_dir.join(expanded)
    }
}

/// 4-space pretty JSON (matches the Go version's MarshalIndent).
pub(crate) fn pretty4(v: serde_json::Value) -> String {
    serde_json::to_string_pretty(&v)
        .unwrap_or_default()
        .replace("  ", "    ")
}

/// Locate the config dir, create it and any missing files, and load
/// the config into the global.
pub fn init() -> Result<()> {
    let home = std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp"));
    let base = match std::env::var("XDG_CONFIG_HOME") {
        Ok(v) if Path::new(&v).is_absolute() => PathBuf::from(v),
        _ => home.join(".config"),
    };
    let dir = base.join(APP_NAME);
    fs::create_dir_all(&dir)?;
    let cfg_path = dir.join(CONFIG_FILE);

    let mut cfg = default_config();
    let mut raw_paths: HashMap<&'static str, String> = HashMap::new();
    raw_paths.insert("historyFile", cfg.history_file.to_string_lossy().into_owned());
    raw_paths.insert("logFile", cfg.log_file.to_string_lossy().into_owned());
    raw_paths.insert("themeFile", cfg.theme_file.to_string_lossy().into_owned());
    raw_paths.insert("tempDir", cfg.temp_dir.to_string_lossy().into_owned());

    let existing = cfg_path.exists();
    if existing {
        let data = fs::read_to_string(&cfg_path)?;
        if !data.trim().is_empty() {
            let raw: RawConfig = serde_json::from_str(&data).map_err(|e| {
                anyhow!("failed to parse {}: {e}", cfg_path.display())
            })?;
            if let Some(v) = raw.allow_duplicates {
                cfg.allow_duplicates = v;
            }
            if let Some(v) = raw.history_file {
                raw_paths.insert("historyFile", v.clone());
                cfg.history_file = PathBuf::from(v);
            }
            if let Some(v) = raw.max_history {
                cfg.max_history = v;
            }
            if let Some(v) = raw.delete_after {
                cfg.delete_after = v;
            }
            if let Some(v) = raw.log_file {
                raw_paths.insert("logFile", v.clone());
                cfg.log_file = PathBuf::from(v);
            }
            if let Some(v) = raw.poll_interval {
                cfg.poll_interval = v;
            }
            if let Some(v) = raw.max_entry_length {
                cfg.max_entry_length = v;
            }
            if let Some(v) = raw.theme_file {
                raw_paths.insert("themeFile", v.clone());
                cfg.theme_file = PathBuf::from(v);
            }
            if let Some(v) = raw.temp_dir {
                raw_paths.insert("tempDir", v.clone());
                cfg.temp_dir = PathBuf::from(v);
            }
            if let Some(v) = raw.key_bindings {
                cfg.key_bindings = v;
            }
            if let Some(id) = raw.image_display {
                if let Some(t) = id.r#type {
                    cfg.image_display.r#type = t;
                }
                if let Some(v) = id.scale_x {
                    cfg.image_display.scale_x = v;
                }
                if let Some(v) = id.scale_y {
                    cfg.image_display.scale_y = v;
                }
                if let Some(v) = id.height_cut {
                    cfg.image_display.height_cut = v;
                }
            }
            if let Some(v) = raw.excluded_apps {
                cfg.excluded_apps = v;
            }
            if let Some(ap) = raw.auto_paste {
                if let Some(v) = ap.enabled {
                    cfg.auto_paste.enabled = v;
                }
                if let Some(v) = ap.keybind {
                    cfg.auto_paste.keybind = v;
                }
                if let Some(v) = ap.buffer {
                    cfg.auto_paste.buffer = v;
                }
            }
            if let Some(v) = raw.enable_mouse {
                cfg.enable_mouse = v;
            }
            if let Some(v) = raw.enable_description {
                cfg.enable_description = v;
            }
            if let Some(ic) = raw.icons {
                if let Some(p) = ic.pin.as_deref().and_then(sanitize_icon) {
                    cfg.icons.pin = p;
                }
                if let Some(g) = ic.image.as_deref().and_then(sanitize_icon) {
                    cfg.icons.image = g;
                }
            }
        }
    }

    if !existing {
        // Write a fresh default config file (Go-compatible layout, 4-space indent).
        let value = serde_json::json!({
            "allowDuplicates": cfg.allow_duplicates,
            "historyFile": raw_paths["historyFile"],
            "maxHistory": cfg.max_history,
            "deleteAfter": cfg.delete_after,
            "logFile": raw_paths["logFile"],
            "pollInterval": cfg.poll_interval,
            "maxEntryLength": cfg.max_entry_length,
            "themeFile": raw_paths["themeFile"],
            "tempDir": raw_paths["tempDir"],
            "keyBindings": cfg.key_bindings,
            "imageDisplay": {
                "type": cfg.image_display.r#type,
                "scaleX": cfg.image_display.scale_x,
                "scaleY": cfg.image_display.scale_y,
                "heightCut": cfg.image_display.height_cut,
            },
            "excludedApps": cfg.excluded_apps,
            "autoPaste": {
                "enabled": cfg.auto_paste.enabled,
                "keybind": cfg.auto_paste.keybind,
                "buffer": cfg.auto_paste.buffer,
            },
            "enableMouse": cfg.enable_mouse,
            "enableDescription": cfg.enable_description,
            "icons": {
                "pin": cfg.icons.pin,
                "image": cfg.icons.image,
            },
        });
        fs::write(&cfg_path, pretty4(value))
            .map_err(|e| anyhow!("failed to write default config: {e}"))?;
    }

    // Expand the path fields relative to the config dir.
    cfg.history_file = expand_path(&raw_paths["historyFile"], &dir);
    cfg.log_file = expand_path(&raw_paths["logFile"], &dir);
    cfg.theme_file = expand_path(&raw_paths["themeFile"], &dir);
    cfg.temp_dir = expand_path(&raw_paths["tempDir"], &dir);

    CONFIG
        .set(cfg.clone())
        .map_err(|_| anyhow!("config already initialized"))?;

    // Make sure the history file and temp dir exist.
    crate::history::ensure_history_file(&get().history_file)?;
    if !cfg.temp_dir.exists() {
        fs::create_dir_all(&cfg.temp_dir)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::sanitize_icon;

    #[test]
    fn test_sanitize_icon() {
        assert_eq!(sanitize_icon("\u{f08d}"), Some("\u{f08d}".to_string()));
        assert_eq!(sanitize_icon(" 📌 "), Some("📌".to_string()));
        assert_eq!(sanitize_icon(""), None);
        assert_eq!(sanitize_icon("   "), None);
        // Whitespace would break the image title's first-space split.
        assert_eq!(sanitize_icon("a b"), None);
        assert_eq!(sanitize_icon("a\tb"), None);
    }
}
