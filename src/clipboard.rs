//! Wayland clipboard operations via the `wl-clipboard` tools. No in-process
//! clipboard library is linked — we shell out to `wl-copy` / `wl-paste`, which
//! keeps the binary small and the resident memory low.

use std::path::PathBuf;
use std::process::Command;

use anyhow::{anyhow, bail, Result};

/// Put `text` on the clipboard: `wl-copy --` (text fed on stdin).
pub fn copy_text(text: &str) -> Result<()> {
    let mut child = Command::new("wl-copy")
        .arg("--")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| anyhow!("failed to run wl-copy: {e}"))?;

    use std::io::Write;
    if let Some(stdin) = child.stdin.as_mut() {
        stdin.write_all(text.as_bytes())?;
    }
    let status = child.wait().map_err(|e| anyhow!("wl-copy failed: {e}"))?;
    if !status.success() {
        bail!("wl-copy exited with {status}");
    }
    Ok(())
}

/// Put an image file on the clipboard: `wl-copy -t image/png < <path>`.
pub fn copy_image(path: &std::path::Path) -> Result<()> {
    let out = Command::new("wl-copy")
        .args(["-t", "image/png"])
        .stdin(std::fs::File::open(path).map_err(|e| anyhow!("failed to open image: {e}"))?)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    match out {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => bail!("wl-copy exited with {}", o.status),
        Err(e) => Err(anyhow!("failed to run wl-copy: {e}")),
    }
}

/// Read the current clipboard text: `wl-paste`.
pub fn paste_text() -> Result<String> {
    let output = Command::new("wl-paste")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output()
        .map_err(|e| anyhow!("failed to run wl-paste: {e}"))?;
    if !output.status.success() {
        bail!("wl-paste exited with {}", output.status);
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Fail with a helpful message when the wl-clipboard tools are missing.
/// Kept for parity with the Go API; this port checks on first use instead.
#[allow(dead_code)]
pub fn check_dependencies() -> Result<()> {
    for bin in ["wl-copy", "wl-paste"] {
        if which_bin(bin).is_none() {
            bail!(
                "could not find `{bin}` on PATH. Install the wl-clipboard \
                 package (https://github.com/bugaevc/wl-clipboard)."
            );
        }
    }
    Ok(())
}

/// Name of the currently focused window, for the excluded-apps check.
/// Tries `wlrctl` (wlroots compositors) then `hyprctl` (Hyprland), mirroring
/// the Go version.
pub fn active_window() -> String {
    if let Some(t) = try_wlrctl() {
        return t;
    }
    if let Some(t) = try_hyprctl() {
        return t;
    }
    crate::logger::warn(
        "failed to get active window on Wayland: no suitable tool found (hyprctl, wlrctl)",
    );
    String::new()
}

fn try_wlrctl() -> Option<String> {
    let output = exec_output("wlrctl", &["toplevel", "list", "state:focused"])?;
    for line in output.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if let Some(first) = fields.first() {
            return Some(first.trim_end_matches(':').to_string());
        }
    }
    None
}

fn try_hyprctl() -> Option<String> {
    let output = exec_output("hyprctl", &["activewindow", "-j"])?;
    if output.is_empty() {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(&output).ok()?;
    let class = value
        .get("class")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if !class.is_empty() {
        return Some(class);
    }
    Some(
        value
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
    )
}

/// Case-insensitive substring match against the excluded-app list (Go parity).
pub fn is_app_excluded(app_name: &str, excluded: &[String]) -> bool {
    if app_name.is_empty() {
        return false;
    }
    let app_lower = app_name.to_lowercase();
    for ex in excluded {
        let ex_lower = ex.to_lowercase();
        if !ex_lower.is_empty() && app_lower.contains(&ex_lower) {
            return true;
        }
    }
    false
}

/// Run `name args...` capturing trimmed stdout; `None` if the tool is missing
/// or exits non-zero.
fn exec_output(name: &str, args: &[&str]) -> Option<String> {
    if which_bin(name).is_none() {
        return None;
    }
    let output = Command::new(name).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Locate an executable on `PATH` without a `which` dependency.
fn which_bin(name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path_env = std::env::var("PATH").unwrap_or_default();
    for dir in path_env.split(':') {
        if dir.is_empty() {
            continue;
        }
        let candidate = PathBuf::from(dir).join(name);
        if candidate.is_file() {
            if let Ok(meta) = candidate.metadata() {
                if meta.permissions().mode() & 0o111 != 0 {
                    return Some(candidate);
                }
            }
        }
    }
    None
}
