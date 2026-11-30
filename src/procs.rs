//! Process management for the background watcher, the pause shell and other
//! TUI instances. Implemented over `/proc/<pid>/cmdline` so we don't need a
//! `procps` crate.

use std::process::Command;

/// Absolute path of the running binary (the equivalent of `os.Executable`).
pub fn self_path() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| "clipse".to_string())
}

fn current_pid() -> i32 {
    std::process::id() as i32
}

/// All PIDs currently visible under `/proc`.
fn all_pids() -> Vec<i32> {
    let mut pids = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if let Ok(pid) = name.parse::<i32>() {
                pids.push(pid);
            }
        }
    }
    pids
}

/// The argument vector of a process, or `None` if it can't be read.
fn cmdline(pid: i32) -> Option<Vec<String>> {
    let data = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let args: Vec<String> = data
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).to_string())
        .collect();
    Some(args)
}

fn kill(pid: i32) {
    // SAFETY: `kill` on a same-user PID; a failure just means the process
    // already exited.
    let _ = unsafe { libc::kill(pid, libc::SIGTERM) };
}

fn cmdline_joined(pid: i32) -> Option<String> {
    cmdline(pid).map(|args| args.join("\0"))
}

/// Kill other TUI instances of this binary (so two TUIs never fight over the
/// history file). Called before the TUI starts.
pub fn kill_tuis() {
    let self_pid = current_pid();
    let self_exe = self_path();
    for pid in all_pids() {
        if pid == self_pid {
            continue;
        }
        let args = match cmdline(pid) {
            Some(a) if !a.is_empty() => a,
            _ => continue,
        };
        // Only our binary.
        if args[0] != self_exe {
            continue;
        }
        // A TUI is launched bare, with `keep`, or with `--enable-real-time`.
        let is_tui = match args.get(1).map(|s| s.as_str()) {
            None | Some("keep") | Some("--enable-real-time") => true,
            _ => false,
        };
        if is_tui {
            crate::logger::info(&format!("killing other TUI pid {pid}"));
            kill(pid);
        }
    }
}

/// Kill any running watcher and any pending pause shell. Called from
/// `--listen` and `--pause` before (re)starting monitoring.
pub fn kill_watchers_and_pauses() {
    let self_pid = current_pid();
    let self_exe = self_path();
    for pid in all_pids() {
        if pid == self_pid {
            continue;
        }
        let joined = match cmdline_joined(pid) {
            Some(j) => j,
            None => continue,
        };
        // The watcher is `wl-paste ... <self> --wl-store`.
        let is_watcher = joined.contains(&self_exe) && joined.contains("--wl-store");
        // The pause shell is `sh -c "sleep N && <self> --listen"`.
        let is_pause = joined.contains(&self_exe)
            && joined.contains("--listen")
            && !joined.contains("--listen-shell");
        if is_watcher || is_pause {
            crate::logger::info(&format!("killing watcher/pause pid {pid}"));
            kill(pid);
        }
    }
}

/// Kill every process related to this binary (the `--kill` flag).
pub fn kill_all() {
    let self_pid = current_pid();
    let self_exe = self_path();
    for pid in all_pids() {
        if pid == self_pid {
            continue;
        }
        let args = match cmdline(pid) {
            Some(a) if !a.is_empty() => a,
            _ => continue,
        };
        let joined = args.join("\0");
        if args[0] == self_exe || joined.contains(&self_exe) {
            crate::logger::info(&format!("killing pid {pid}"));
            kill(pid);
        }
    }
}

/// Is a watcher currently running? (used to gate `--pause`).
pub fn is_listener_running() -> bool {
    let self_pid = current_pid();
    let self_exe = self_path();
    for pid in all_pids() {
        if pid == self_pid {
            continue;
        }
        if let Some(joined) = cmdline_joined(pid) {
            if joined.contains(&self_exe) && joined.contains("--wl-store") {
                return true;
            }
        }
    }
    false
}

/// Spawn `program args...` fully detached: new session, own process group,
/// stdio to `/dev/null`, so it survives the parent exiting.
pub fn spawn_detached(program: &str, args: &[&str]) {
    use std::os::unix::process::CommandExt;

    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());

    // `pre_exec` runs in the child between fork and exec.
    // SAFETY: `pre_exec` runs in the freshly-forked child before exec; the
    // calls only touch the new child's session/process-group.
    unsafe {
        cmd.pre_exec(|| {
            let r = libc::setsid();
            if r == 0 {
                let _ = libc::setpgid(0, 0);
            }
            Ok(())
        });
    }

    if let Err(e) = cmd.spawn() {
        crate::logger::error(&format!("failed to spawn detached {program}: {e}"));
    }
}
