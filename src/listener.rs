//! Clipboard monitoring for Wayland.
//!
//! The watchers are detached `wl-paste --watch` processes — one for `text` and
//! one for `image/png`. On every matching clipboard change wl-clipboard
//! re-runs this binary as `<self> --wl-store`, piping the new content to its
//! stdin. `--wl-store` reads that stdin and stores it (text, or an image saved
//! to the temp dir). No long-lived clipse process is needed beyond the tiny
//! `wl-paste` watchers, which keeps the resident footprint minimal.

use std::fs;
use std::io::Read;

use crate::{clipboard, config, history, logger, procs, utils};

/// Spawn the detached watchers (text + image/png). Kills any existing
/// watcher/pause first.
pub fn start() {
    procs::kill_watchers_and_pauses();
    let selfpath = procs::self_path();
    let text_args = ["--type", "text", "--watch", selfpath.as_str(), "--wl-store"];
    procs::spawn_detached("wl-paste", &text_args);
    let img_args = ["--type", "image/png", "--watch", selfpath.as_str(), "--wl-store"];
    procs::spawn_detached("wl-paste", &img_args);
    logger::info("started wl-paste text and image watchers");
}

/// Detach a shell that sleeps for `secs` then restarts monitoring — the
/// `--pause` restart. (Go's `sleep N && clipse --listen` restart was broken;
/// this does it properly through `sh -c`.)
pub fn restart_after(secs: u64) {
    let selfpath = procs::self_path();
    let script = format!("sleep {secs} && {selfpath} --listen");
    let args = ["-c", script.as_str()];
    procs::spawn_detached("sh", &args);
}

/// The `--wl-store` handler: store the new clipboard content from stdin,
/// skipping sensitive data and excluded source apps.
pub fn store_wl_data() {
    // Skip sensitive clipboard content (e.g. password managers).
    if std::env::var("CLIPBOARD_STATE").map(|v| v == "sensitive").unwrap_or(false) {
        return;
    }

    // Skip content originating from an excluded application. The active
    // window lookup shells out to hyprctl/wlrctl, so skip it entirely when
    // there is nothing to match against.
    let cfg = config::get();
    if !cfg.excluded_apps.is_empty() {
        let active = clipboard::active_window();
        if clipboard::is_app_excluded(&active, &cfg.excluded_apps) {
            logger::info(&format!(
                "skipping clipboard content from excluded app: {active}"
            ));
            return;
        }
    }

    let mut input = Vec::new();
    if let Err(e) = std::io::stdin().read_to_end(&mut input) {
        logger::error(&format!("failed to read stdin: {e}"));
        return;
    }

    // Go's PNG magic check: `input[0] == 0x89 && input[1..4] == "PNG"`.
    // The Wayland watcher only delivers image/png payloads, so the JPEG
    // branch Go has for other platforms cannot fire here.
    if input.len() > 3 && input[0] == 0x89 && &input[1..4] == b"PNG" {
        store_image(&input);
        return;
    }

    let text = String::from_utf8_lossy(&input).to_string();
    if text.is_empty() {
        return;
    }

    match history::add_text(&cfg.history_file, &text) {
        Ok(()) => {}
        Err(e) => logger::error(&format!("failed to store clipboard item: {e}")),
    }
}

/// Save an image payload to the temp dir and record the matching history
/// item — Go's `SaveImage` + `renameImgFile` (Go hardcodes `📷` as the
/// icon; this port takes it from the `icons` config section). The file is
/// `<byteLength>-<timestamp>.png` and the item is titled
/// `<icon> <fileName>`, so re-copying the same image (same payload, same
/// length) dedupes. This port stores the clipboard payload as-is rather
/// than Go's decode-and-re-encode step, which needs no image-decode
/// dependency.
fn store_image(data: &[u8]) {
    let cfg = config::get();
    let recorded = utils::now_string();
    let timestamp = recorded.split('.').nth(1).unwrap_or("0");
    let file_name = format!("{}-{}.png", data.len(), timestamp);
    let file_path = cfg.temp_dir.join(&file_name).to_string_lossy().into_owned();
    if let Err(e) = fs::write(&file_path, data) {
        logger::error(&format!("failed to save image: {e}"));
        return;
    }
    let title = format!("{} {}", cfg.icons.image, file_name);
    if let Err(e) = history::add_image(&cfg.history_file, &title, &file_path) {
        let _ = fs::remove_file(&file_path);
        logger::error(&format!("failed to store image item: {e}"));
    }
}
