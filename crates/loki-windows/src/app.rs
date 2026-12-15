//! Process lifecycle: launch, kill, info, foreground pid.
//!
//! Windows has no bundle ids. An app target is one of:
//! - a PID (all digits),
//! - a path to an executable (contains `\`, `/` or `:`), matched against each
//!   process's full image path,
//! - an executable name, with or without `.exe` (`notepad`, `notepad.exe`),
//!   matched case-insensitively against the process image name.
//!
//! `AppInfo.bundle_id` / `WindowInfo.bundle_id` carry the executable file name
//! (`notepad.exe`), so `--bundle-id notepad.exe` filters windows.

use std::path::Path;
use std::process::{Command, Stdio};

use loki_core::{AppInfo, LokiError, LokiResult};
use tracing::{debug, warn};
use windows::core::PWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetHandleInformation, SetHandleInformation, HANDLE, HANDLE_FLAGS,
    HANDLE_FLAG_INHERIT, LPARAM, WPARAM,
};
use windows::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
};

use crate::window;

/// How a CLI app string is interpreted.
#[derive(Debug, Clone)]
pub enum Target {
    Pid(u32),
    Path(String),
    Name(String),
}

impl Target {
    pub fn parse(s: &str) -> Self {
        if let Ok(pid) = s.parse::<u32>() {
            Target::Pid(pid)
        } else if s.contains(['\\', '/', ':']) {
            Target::Path(s.to_string())
        } else {
            Target::Name(s.to_string())
        }
    }
}

struct ProcEntry {
    pid: u32,
    exe: String,
}

fn list_processes() -> Vec<ProcEntry> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                out.push(ProcEntry {
                    pid: entry.th32ProcessID,
                    exe: String::from_utf16_lossy(&entry.szExeFile[..len]),
                });
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// Full image path of a process, if it is readable by us.
pub fn image_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let r =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Executable file name of a process (`notepad.exe`).
pub fn exe_name(pid: u32) -> Option<String> {
    list_processes()
        .into_iter()
        .find(|p| p.pid == pid)
        .map(|p| p.exe)
}

fn norm_path(p: &str) -> String {
    p.replace('/', "\\").to_ascii_lowercase()
}

fn stem(exe: &str) -> String {
    let lower = exe.to_ascii_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_string()
}

/// Resolve a target to the PIDs of running processes (ascending).
pub fn resolve_pids(target: &Target) -> Vec<u32> {
    let procs = list_processes();
    let mut pids: Vec<u32> = match target {
        Target::Pid(pid) => procs
            .iter()
            .filter(|p| p.pid == *pid)
            .map(|p| p.pid)
            .collect(),
        Target::Name(name) => {
            let want = stem(name);
            procs
                .iter()
                .filter(|p| stem(&p.exe) == want)
                .map(|p| p.pid)
                .collect()
        }
        Target::Path(path) => {
            let want = norm_path(path);
            let want_exe = Path::new(path)
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_default();
            procs
                .iter()
                .filter(|p| stem(&p.exe) == stem(&want_exe))
                .filter(|p| image_path(p.pid).is_some_and(|ip| norm_path(&ip) == want))
                .map(|p| p.pid)
                .collect()
        }
    };
    pids.sort_unstable();
    pids
}

/// Start an application, returning the spawned process id.
pub fn launch_app(target: &Target, args: &[String]) -> LokiResult<Option<u32>> {
    let raw = match target {
        Target::Pid(_) => {
            return Err(LokiError::LaunchFailed(
                "cannot launch by PID — use an executable name or path".into(),
            ));
        }
        Target::Path(s) | Target::Name(s) => s,
    };
    debug!(?target, "launching app");

    // The child must not inherit our stdio handles, or a caller redirecting
    // loki's output (`> out.txt`) stays locked for as long as the app runs.
    // Rust spawns with bInheritHandles=TRUE, so null stdio is not enough:
    // clear the inherit flag on our own std handles for the duration.
    let saved = std_handles_set_inheritable(false);
    let result = spawn_detached(raw, args);
    std_handles_restore(saved);
    result
}

fn spawn_detached(raw: &str, args: &[String]) -> LokiResult<Option<u32>> {
    match Command::new(raw)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => Ok(Some(child.id())),
        Err(first) => {
            // Not directly executable (App Paths alias, document, URI, UWP
            // alias): let the shell resolve it.
            let status = Command::new("cmd")
                .args(["/C", "start", ""])
                .arg(raw)
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            match status {
                Ok(s) if s.success() => Ok(None),
                _ => Err(LokiError::LaunchFailed(format!("{raw}: {first}"))),
            }
        }
    }
}

/// Set or clear the inherit flag on stdin/stdout/stderr; returns each handle
/// with its previous flag so `std_handles_restore` can put it back.
fn std_handles_set_inheritable(on: bool) -> Vec<(HANDLE, u32)> {
    let mut saved = Vec::new();
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        unsafe {
            let Ok(h) = GetStdHandle(which) else { continue };
            let mut flags = 0u32;
            if h.is_invalid() || GetHandleInformation(h, &mut flags).is_err() {
                continue;
            }
            let want = if on {
                HANDLE_FLAG_INHERIT
            } else {
                HANDLE_FLAGS(0)
            };
            if SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, want).is_ok() {
                saved.push((h, flags & HANDLE_FLAG_INHERIT.0));
            }
        }
    }
    saved
}

fn std_handles_restore(saved: Vec<(HANDLE, u32)>) {
    for (h, flag) in saved {
        unsafe {
            let _ = SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(flag));
        }
    }
}

/// Kill an app. Graceful (default) posts WM_CLOSE to the process's windows —
/// the analogue of SIGTERM — and terminates only windowless processes; `force`
/// calls TerminateProcess on every match.
pub fn kill_app(target: &Target, force: bool) -> LokiResult<()> {
    let pids = resolve_pids(target);
    if pids.is_empty() {
        return Err(LokiError::AppNotFound(format!("{target:?}")));
    }

    for pid in pids {
        if !force {
            let wins: Vec<_> = window::list_all_windows()
                .into_iter()
                .filter(|w| w.pid == pid)
                .collect();
            if !wins.is_empty() {
                debug!(pid, "posting WM_CLOSE");
                for w in wins {
                    unsafe {
                        let _ = PostMessageW(
                            Some(window::hwnd(w.window_id)),
                            WM_CLOSE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
                continue;
            }
        }
        debug!(pid, "terminating process");
        if let Err(e) = terminate(pid) {
            warn!(pid, error = %e, "terminate failed");
        }
    }
    Ok(())
}

fn terminate(pid: u32) -> windows::core::Result<()> {
    unsafe {
        let h: HANDLE = OpenProcess(PROCESS_TERMINATE, false, pid)?;
        let r = TerminateProcess(h, 1);
        let _ = CloseHandle(h);
        r
    }
}

/// Info about a running application.
pub fn get_app_info(target: &Target) -> LokiResult<AppInfo> {
    let pids = resolve_pids(target);
    let pid = *pids
        .first()
        .ok_or_else(|| LokiError::AppNotFound(format!("{target:?}")))?;

    let exe = exe_name(pid);
    let name = exe
        .as_deref()
        .map(stem_keep_case)
        .unwrap_or_else(|| format!("pid:{pid}"));

    Ok(AppInfo {
        pid,
        bundle_id: exe,
        name,
        is_active: frontmost_pid() == Some(pid),
    })
}

fn stem_keep_case(exe: &str) -> String {
    match exe.len().checked_sub(4) {
        Some(i) if exe.is_char_boundary(i) && exe[i..].eq_ignore_ascii_case(".exe") => {
            exe[..i].to_string()
        }
        _ => exe.to_string(),
    }
}

/// Get the PID of the foreground application, if any.
pub fn frontmost_pid() -> Option<u32> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
}
