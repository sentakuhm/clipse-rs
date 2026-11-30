//! Theme loading. The JSON layout on disk is compatible with the Go version
//! of clipse: a `custom_theme.json` file whose `useCustom` flag selects the
//! user theme over the built-in defaults.

use std::fs;

use ratatui::style::Color;
use serde::Deserialize;

use crate::config;

/// Resolved theme: every color is already a [`Color`] the TUI can use.
pub struct Theme {
    pub title_fore: Color,
    pub title_back: Color,
    pub title_info: Color,
    pub normal_title: Color,
    pub dimmed_title: Color,
    pub selected_title: Color,
    pub normal_desc: Color,
    pub dimmed_desc: Color,
    pub selected_desc: Color,
    pub status_msg: Color,
    pub pin_indicator: Color,
    pub selected_border: Color,
    pub selected_desc_border: Color,
    pub filtered_match: Color,
    pub filter_prompt: Color,
    pub filter_info: Color,
    pub filter_text: Color,
    pub filter_cursor: Color,
    pub help_key: Color,
    pub help_desc: Color,
    pub page_active_dot: Color,
    pub page_inactive_dot: Color,
    pub divider_dot: Color,
    pub previewed_text: Color,
    pub preview_border: Color,
}

/// Raw on-disk shape: every field optional so missing keys fall back to the
/// defaults (matching the Go version, which decodes into a zeroed struct).
#[derive(Deserialize, Default)]
struct RawTheme {
    #[serde(rename = "useCustom")]
    use_custom: Option<bool>,
    #[serde(rename = "TitleFore")]
    title_fore: Option<String>,
    #[serde(rename = "TitleBack")]
    title_back: Option<String>,
    #[serde(rename = "TitleInfo")]
    title_info: Option<String>,
    #[serde(rename = "NormalTitle")]
    normal_title: Option<String>,
    #[serde(rename = "DimmedTitle")]
    dimmed_title: Option<String>,
    #[serde(rename = "SelectedTitle")]
    selected_title: Option<String>,
    #[serde(rename = "NormalDesc")]
    normal_desc: Option<String>,
    #[serde(rename = "DimmedDesc")]
    dimmed_desc: Option<String>,
    #[serde(rename = "SelectedDesc")]
    selected_desc: Option<String>,
    #[serde(rename = "StatusMsg")]
    status_msg: Option<String>,
    #[serde(rename = "PinIndicatorColor")]
    pin_indicator: Option<String>,
    #[serde(rename = "SelectedBorder")]
    selected_border: Option<String>,
    #[serde(rename = "SelectedDescBorder")]
    selected_desc_border: Option<String>,
    #[serde(rename = "FilteredMatch")]
    filtered_match: Option<String>,
    #[serde(rename = "FilterPrompt")]
    filter_prompt: Option<String>,
    #[serde(rename = "FilterInfo")]
    filter_info: Option<String>,
    #[serde(rename = "FilterText")]
    filter_text: Option<String>,
    #[serde(rename = "FilterCursor")]
    filter_cursor: Option<String>,
    #[serde(rename = "HelpKey")]
    help_key: Option<String>,
    #[serde(rename = "HelpDesc")]
    help_desc: Option<String>,
    #[serde(rename = "PageActiveDot")]
    page_active_dot: Option<String>,
    #[serde(rename = "PageInactiveDot")]
    page_inactive_dot: Option<String>,
    #[serde(rename = "DividerDot")]
    divider_dot: Option<String>,
    #[serde(rename = "PreviewedText")]
    previewed_text: Option<String>,
    #[serde(rename = "PreviewBorder")]
    preview_border: Option<String>,
}

/// Parse a `#rrggbb` (or `#rgb`) color string. Unparseable values map to white.
fn parse_color(s: &str) -> Color {
    let t = s.trim().trim_start_matches('#').trim();
    if t.len() == 6 {
        let r = u8::from_str_radix(&t[0..2], 16).ok();
        let g = u8::from_str_radix(&t[2..4], 16).ok();
        let b = u8::from_str_radix(&t[4..6], 16).ok();
        if let (Some(r), Some(g), Some(b)) = (r, g, b) {
            return Color::Rgb(r, g, b);
        }
    }
    if t.len() == 3 {
        let r = u8::from_str_radix(&t[0..1], 16).ok();
        let g = u8::from_str_radix(&t[1..2], 16).ok();
        let b = u8::from_str_radix(&t[2..3], 16).ok();
        if let (Some(r), Some(g), Some(b)) = (r, g, b) {
            return Color::Rgb(r * 17, g * 17, b * 17);
        }
    }
    Color::White
}

/// The hardcoded defaults used when `useCustom` is false.
fn default_theme() -> Theme {
    Theme {
        title_fore: parse_color("#ffffff"),
        title_back: parse_color("#6F4CBC"),
        title_info: parse_color("#3498db"),
        normal_title: parse_color("#ffffff"),
        dimmed_title: parse_color("#808080"),
        selected_title: parse_color("#FF69B4"),
        normal_desc: parse_color("#808080"),
        dimmed_desc: parse_color("#808080"),
        selected_desc: parse_color("#FF69B4"),
        status_msg: parse_color("#2ecc71"),
        pin_indicator: parse_color("#FFD700"),
        selected_border: parse_color("#3498db"),
        selected_desc_border: parse_color("#3498db"),
        filtered_match: parse_color("#ffffff"),
        filter_prompt: parse_color("#2ecc71"),
        filter_info: parse_color("#3498db"),
        filter_text: parse_color("#ffffff"),
        filter_cursor: parse_color("#FFD700"),
        help_key: parse_color("#999999"),
        help_desc: parse_color("#808080"),
        page_active_dot: parse_color("#3498db"),
        page_inactive_dot: parse_color("#808080"),
        divider_dot: parse_color("#3498db"),
        previewed_text: parse_color("#ffffff"),
        preview_border: parse_color("#3498db"),
    }
}

/// The default theme file contents (4-space pretty, `useCustom: false`).
fn default_theme_json() -> serde_json::Value {
    let mut obj = serde_json::Map::new();
    obj.insert(
        "useCustom".into(),
        serde_json::Value::Bool(false),
    );
    let defaults: [(&str, &str); 25] = [
        ("TitleFore", "#ffffff"),
        ("TitleBack", "#6F4CBC"),
        ("TitleInfo", "#3498db"),
        ("NormalTitle", "#ffffff"),
        ("DimmedTitle", "#808080"),
        ("SelectedTitle", "#FF69B4"),
        ("NormalDesc", "#808080"),
        ("DimmedDesc", "#808080"),
        ("SelectedDesc", "#FF69B4"),
        ("StatusMsg", "#2ecc71"),
        ("PinIndicatorColor", "#FFD700"),
        ("SelectedBorder", "#3498db"),
        ("SelectedDescBorder", "#3498db"),
        ("FilteredMatch", "#ffffff"),
        ("FilterPrompt", "#2ecc71"),
        ("FilterInfo", "#3498db"),
        ("FilterText", "#ffffff"),
        ("FilterCursor", "#FFD700"),
        ("HelpKey", "#999999"),
        ("HelpDesc", "#808080"),
        ("PageActiveDot", "#3498db"),
        ("PageInactiveDot", "#808080"),
        ("DividerDot", "#3498db"),
        ("PreviewedText", "#ffffff"),
        ("PreviewBorder", "#3498db"),
    ];
    for (k, v) in defaults {
        obj.insert(k.to_string(), serde_json::Value::String(v.to_string()));
    }
    serde_json::Value::Object(obj)
}

/// Load the theme from the configured path. Creates a default
/// `custom_theme.json` file when it is missing.
pub fn load() -> Theme {
    let path = &config::get().theme_file;
    if !path.exists() {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(path, config::pretty4(default_theme_json()));
    }

    let data = match fs::read_to_string(path) {
        Ok(d) => d,
        Err(_) => return default_theme(),
    };
    let raw: RawTheme = match serde_json::from_str(&data) {
        Ok(r) => r,
        Err(_) => return default_theme(),
    };
    if !raw.use_custom.unwrap_or(false) {
        return default_theme();
    }

    let d = default_theme();
    let c = |s: Option<&str>, def: Color| s.map(parse_color).unwrap_or(def);
    Theme {
        title_fore: c(raw.title_fore.as_deref(), d.title_fore),
        title_back: c(raw.title_back.as_deref(), d.title_back),
        title_info: c(raw.title_info.as_deref(), d.title_info),
        normal_title: c(raw.normal_title.as_deref(), d.normal_title),
        dimmed_title: c(raw.dimmed_title.as_deref(), d.dimmed_title),
        selected_title: c(raw.selected_title.as_deref(), d.selected_title),
        normal_desc: c(raw.normal_desc.as_deref(), d.normal_desc),
        dimmed_desc: c(raw.dimmed_desc.as_deref(), d.dimmed_desc),
        selected_desc: c(raw.selected_desc.as_deref(), d.selected_desc),
        status_msg: c(raw.status_msg.as_deref(), d.status_msg),
        pin_indicator: c(raw.pin_indicator.as_deref(), d.pin_indicator),
        selected_border: c(raw.selected_border.as_deref(), d.selected_border),
        selected_desc_border: c(raw.selected_desc_border.as_deref(), d.selected_desc_border),
        filtered_match: c(raw.filtered_match.as_deref(), d.filtered_match),
        filter_prompt: c(raw.filter_prompt.as_deref(), d.filter_prompt),
        filter_info: c(raw.filter_info.as_deref(), d.filter_info),
        filter_text: c(raw.filter_text.as_deref(), d.filter_text),
        filter_cursor: c(raw.filter_cursor.as_deref(), d.filter_cursor),
        help_key: c(raw.help_key.as_deref(), d.help_key),
        help_desc: c(raw.help_desc.as_deref(), d.help_desc),
        page_active_dot: c(raw.page_active_dot.as_deref(), d.page_active_dot),
        page_inactive_dot: c(raw.page_inactive_dot.as_deref(), d.page_inactive_dot),
        divider_dot: c(raw.divider_dot.as_deref(), d.divider_dot),
        previewed_text: c(raw.previewed_text.as_deref(), d.previewed_text),
        preview_border: c(raw.preview_border.as_deref(), d.preview_border),
    }
}
