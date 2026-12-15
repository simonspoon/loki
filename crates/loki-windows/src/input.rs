//! Synthetic input through `SendInput`.
//!
//! Coordinates are screen pixels in the same DPI-aware space `windows`/`tree`
//! report (the process is per-monitor DPI aware, see `window.rs`).
//!
//! Modifier mapping: macOS `cmd`/`command` becomes **Ctrl** so that scripts
//! such as `key cmd+s` do the platform-equivalent thing; `super`, `win` and
//! `windows` press the Windows key; `alt`/`option`/`opt` is Alt.

use std::mem::size_of;
use std::thread;
use std::time::Duration;

use loki_core::{LokiError, LokiResult};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, VkKeyScanW, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
    KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
    MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT, MOUSE_EVENT_FLAGS, VIRTUAL_KEY, VK_BACK,
    VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_HOME, VK_INSERT, VK_LEFT, VK_LWIN,
    VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, SetCursorPos,
    SetForegroundWindow, ShowWindow, SW_RESTORE,
};

use crate::window;

pub const DEFAULT_DRAG_STEPS: usize = 10;
pub const DEFAULT_DRAG_DELAY_MS: u64 = 16;
pub const DEFAULT_WHEEL_STEPS: usize = 1;
pub const DEFAULT_WHEEL_DELAY_MS: u64 = 16;

const CLICK_DELAY: Duration = Duration::from_millis(15);
/// Wheel units per CSS-ish pixel: one notch (120) is ~40 px of scrolling.
const WHEEL_UNITS_PER_PX: i32 = 3;

fn send(inputs: &[INPUT]) -> LokiResult<()> {
    if inputs.is_empty() {
        return Ok(());
    }
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        return Err(LokiError::InputError(format!(
            "SendInput injected {sent} of {} events (blocked by a higher-integrity window?)",
            inputs.len()
        )));
    }
    Ok(())
}

fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn key(vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn unicode_unit(unit: u16, up: bool) -> INPUT {
    let mut flags = KEYEVENTF_UNICODE;
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn move_cursor(x: f64, y: f64) -> LokiResult<()> {
    unsafe { SetCursorPos(x.round() as i32, y.round() as i32) }
        .map_err(|e| LokiError::InputError(format!("SetCursorPos failed: {e}")))
}

/// Bring the best top-level window of `pid` to the foreground (restoring it if
/// minimized). A raw mouse event does not activate its target. Prefers a
/// visible, titled window over hidden/cloaked/tool ones.
pub fn activate_app(pid: u32) -> LokiResult<()> {
    let wins: Vec<_> = window::list_all_windows()
        .into_iter()
        .filter(|w| w.pid == pid)
        .collect();
    let win = wins
        .iter()
        .find(|w| w.is_on_screen && !w.title.is_empty())
        .or_else(|| wins.iter().find(|w| w.is_on_screen))
        .or_else(|| wins.iter().find(|w| !w.title.is_empty()))
        .or(wins.first())
        .ok_or_else(|| LokiError::InputError(format!("no window found for pid {pid}")))?;
    let h = window::hwnd(win.window_id);
    let in_app = || unsafe {
        let fg = GetForegroundWindow();
        let mut fg_pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut fg_pid));
        fg == h || fg_pid == pid
    };
    unsafe {
        if in_app() {
            return Ok(());
        }
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
        if !in_app() {
            // Foreground lock: borrow the foreground thread's input state.
            let fg_thread = GetWindowThreadProcessId(GetForegroundWindow(), None);
            let me = GetCurrentThreadId();
            let attached = fg_thread != 0
                && fg_thread != me
                && AttachThreadInput(me, fg_thread, true).as_bool();
            let _ = BringWindowToTop(h);
            let _ = SetForegroundWindow(h);
            if attached {
                let _ = AttachThreadInput(me, fg_thread, false);
            }
        }
    }
    thread::sleep(Duration::from_millis(100));
    if in_app() {
        Ok(())
    } else {
        Err(LokiError::InputError(format!(
            "could not bring a window of pid {pid} to the foreground"
        )))
    }
}

pub fn click_at(x: f64, y: f64) -> LokiResult<()> {
    press_at(x, y, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 1)
}

pub fn double_click_at(x: f64, y: f64) -> LokiResult<()> {
    press_at(x, y, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 2)
}

pub fn right_click_at(x: f64, y: f64) -> LokiResult<()> {
    press_at(x, y, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 1)
}

fn press_at(
    x: f64,
    y: f64,
    down: MOUSE_EVENT_FLAGS,
    up: MOUSE_EVENT_FLAGS,
    times: usize,
) -> LokiResult<()> {
    move_cursor(x, y)?;
    for _ in 0..times {
        send(&[mouse(down, 0)])?;
        thread::sleep(CLICK_DELAY);
        send(&[mouse(up, 0)])?;
        thread::sleep(CLICK_DELAY);
    }
    Ok(())
}

fn drag_path(x1: f64, y1: f64, x2: f64, y2: f64, steps: usize) -> Vec<(f64, f64)> {
    let steps = steps.max(1);
    (1..=steps)
        .map(|i| {
            let t = i as f64 / steps as f64;
            (x1 + (x2 - x1) * t, y1 + (y2 - y1) * t)
        })
        .collect()
}

pub fn drag_from_to(
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    steps: usize,
    delay_ms: u64,
) -> LokiResult<()> {
    let delay = Duration::from_millis(delay_ms);
    move_cursor(x1, y1)?;
    thread::sleep(delay);
    send(&[mouse(MOUSEEVENTF_LEFTDOWN, 0)])?;
    thread::sleep(delay);
    // Always release the button, even if a move failed.
    let moved = drag_path(x1, y1, x2, y2, steps)
        .into_iter()
        .try_for_each(|(x, y)| {
            move_cursor(x, y)?;
            thread::sleep(delay);
            Ok(())
        });
    let up = send(&[mouse(MOUSEEVENTF_LEFTUP, 0)]);
    moved.and(up)
}

fn scroll_increments(delta: i32, steps: usize) -> Vec<i32> {
    let steps = steps.max(1);
    let sign = if delta < 0 { -1 } else { 1 };
    let magnitude = delta.unsigned_abs();
    let base = magnitude / steps as u32;
    let remainder = magnitude % steps as u32;
    (0..steps)
        .map(|i| {
            let extra = u32::from((i as u32) < remainder);
            sign * (base + extra) as i32
        })
        .collect()
}

/// Positive `dy` scrolls down and positive `dx` right (DOM convention). Windows
/// reports wheel-up as positive, so the vertical axis is negated.
pub fn scroll_at(x: f64, y: f64, dx: i32, dy: i32, steps: usize, delay_ms: u64) -> LokiResult<()> {
    let delay = Duration::from_millis(delay_ms);
    move_cursor(x, y)?;
    thread::sleep(delay);
    for (sx, sy) in scroll_increments(dx, steps)
        .into_iter()
        .zip(scroll_increments(dy, steps))
    {
        let mut batch = Vec::new();
        if sy != 0 {
            batch.push(mouse(MOUSEEVENTF_WHEEL, -sy * WHEEL_UNITS_PER_PX));
        }
        if sx != 0 {
            batch.push(mouse(MOUSEEVENTF_HWHEEL, sx * WHEEL_UNITS_PER_PX));
        }
        send(&batch)?;
        thread::sleep(delay);
    }
    Ok(())
}

/// Type text as UTF-16 code units with `KEYEVENTF_UNICODE`; `\r\n`, `\n` and a
/// lone `\r` each press Enter once and `\t` presses Tab.
pub fn type_text(text: &str, _pid: Option<i32>) -> LokiResult<()> {
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        let vk = match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                Some(VK_RETURN)
            }
            '\n' => Some(VK_RETURN),
            '\t' => Some(VK_TAB),
            _ => None,
        };
        if let Some(vk) = vk {
            send(&[key(vk, KEYBD_EVENT_FLAGS(0)), key(vk, KEYEVENTF_KEYUP)])?;
            continue;
        }
        let mut buf = [0u16; 2];
        let mut batch = Vec::new();
        for &unit in ch.encode_utf16(&mut buf).iter() {
            batch.push(unicode_unit(unit, false));
            batch.push(unicode_unit(unit, true));
        }
        send(&batch)?;
    }
    Ok(())
}

fn is_extended(vk: VIRTUAL_KEY) -> bool {
    [
        VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_INSERT,
        VK_DELETE, VK_LWIN,
    ]
    .contains(&vk)
}

fn key_flags(vk: VIRTUAL_KEY, up: bool) -> KEYBD_EVENT_FLAGS {
    let mut f = KEYBD_EVENT_FLAGS(0);
    if is_extended(vk) {
        f |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        f |= KEYEVENTF_KEYUP;
    }
    f
}

pub fn send_key_combo(combo: &str, _pid: Option<i32>) -> LokiResult<()> {
    let (vk, mut modifiers) = parse_combo(combo)?;
    // A bare shifted character (`?`, `A`) needs Shift held.
    if vk.0 & SHIFT_NEEDED != 0 && !modifiers.contains(&VK_SHIFT) {
        modifiers.push(VK_SHIFT);
    }
    let vk = VIRTUAL_KEY(vk.0 & 0xff);
    let mut inputs = Vec::new();
    for &m in &modifiers {
        inputs.push(key(m, key_flags(m, false)));
    }
    inputs.push(key(vk, key_flags(vk, false)));
    inputs.push(key(vk, key_flags(vk, true)));
    for &m in modifiers.iter().rev() {
        inputs.push(key(m, key_flags(m, true)));
    }
    send(&inputs)
}

fn parse_combo(combo: &str) -> LokiResult<(VIRTUAL_KEY, Vec<VIRTUAL_KEY>)> {
    if combo.is_empty() {
        return Err(LokiError::InputError("empty key combo".into()));
    }
    let mut modifiers = Vec::new();
    let mut key_part = None;
    for part in combo.split('+') {
        let lower = part.trim().to_lowercase();
        match lower.as_str() {
            "cmd" | "command" | "ctrl" | "control" => modifiers.push(VK_CONTROL),
            "super" | "win" | "windows" => modifiers.push(VK_LWIN),
            "shift" => modifiers.push(VK_SHIFT),
            "alt" | "option" | "opt" => modifiers.push(VK_MENU),
            _ => {
                if key_part.is_some() {
                    return Err(LokiError::InputError(format!(
                        "multiple non-modifier keys in combo: {combo}"
                    )));
                }
                key_part = Some(lower);
            }
        }
    }
    let name = key_part
        .ok_or_else(|| LokiError::InputError(format!("no key specified in combo: {combo}")))?;
    Ok((resolve_key(&name)?, modifiers))
}

/// Flag bit on a resolved character key: it needs Shift (VkKeyScanW bit 8).
const SHIFT_NEEDED: u16 = 0x100;

fn resolve_key(name: &str) -> LokiResult<VIRTUAL_KEY> {
    let named = match name {
        "return" | "enter" => Some(VK_RETURN),
        "tab" => Some(VK_TAB),
        "space" => Some(VK_SPACE),
        "delete" | "backspace" => Some(VK_BACK),
        "forwarddelete" | "del" => Some(VK_DELETE),
        "escape" | "esc" => Some(VK_ESCAPE),
        "up" => Some(VK_UP),
        "down" => Some(VK_DOWN),
        "left" => Some(VK_LEFT),
        "right" => Some(VK_RIGHT),
        "home" => Some(VK_HOME),
        "end" => Some(VK_END),
        "pageup" => Some(VK_PRIOR),
        "pagedown" => Some(VK_NEXT),
        "insert" => Some(VK_INSERT),
        _ => None,
    };
    if let Some(vk) = named {
        return Ok(vk);
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        if (1..=24).contains(&n) {
            return Ok(VIRTUAL_KEY(VK_F1.0 + n - 1));
        }
    }
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        let scan = unsafe { VkKeyScanW(c as u16) };
        if scan != -1 {
            let shift = if scan & 0x100 != 0 { SHIFT_NEEDED } else { 0 };
            return Ok(VIRTUAL_KEY((scan & 0xff) as u16 | shift));
        }
    }
    Err(LokiError::InputError(format!("unknown key: {name}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_increments_sum_to_delta() {
        assert_eq!(scroll_increments(300, 7).iter().sum::<i32>(), 300);
        assert_eq!(scroll_increments(-300, 1), vec![-300]);
    }

    #[test]
    fn drag_path_reaches_destination() {
        let p = drag_path(0.0, 0.0, 100.0, 50.0, 10);
        assert_eq!(p.len(), 10);
        assert_eq!(*p.last().unwrap(), (100.0, 50.0));
    }
}
