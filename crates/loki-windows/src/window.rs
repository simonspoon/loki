//! Top-level window enumeration via EnumWindows.

use loki_core::{ElementFrame, WindowInfo};
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible,
};

use crate::app;

/// Window id is the HWND value. HWNDs are 32-bit significant on every Windows
/// version, so they round-trip through `u32`.
pub fn hwnd(id: u32) -> HWND {
    HWND(id as usize as *mut _)
}

/// Fetch all top-level windows.
pub fn list_all_windows() -> Vec<WindowInfo> {
    // Without DPI awareness Windows hands back scaled (virtualized) rects.
    static DPI: std::sync::Once = std::sync::Once::new();
    DPI.call_once(|| unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    });

    let mut handles: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(collect),
            LPARAM(&mut handles as *mut Vec<HWND> as isize),
        );
    }

    let mut exe_cache: std::collections::HashMap<u32, Option<String>> = Default::default();
    let mut out = Vec::new();
    for h in handles {
        let Some(mut info) = window_info(h) else {
            continue;
        };
        info.bundle_id = exe_cache
            .entry(info.pid)
            .or_insert_with(|| app::exe_name(info.pid))
            .clone();
        out.push(info);
    }
    out
}

unsafe extern "system" fn collect(h: HWND, lparam: LPARAM) -> BOOL {
    let v = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
    v.push(h);
    BOOL(1)
}

fn window_info(h: HWND) -> Option<WindowInfo> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));

        let len = GetWindowTextLengthW(h);
        let title = if len > 0 {
            let mut buf = vec![0u16; len as usize + 1];
            let n = GetWindowTextW(h, &mut buf);
            String::from_utf16_lossy(&buf[..n.max(0) as usize])
        } else {
            String::new()
        };

        let frame = frame_of(h)?;
        // Skip windows with no size (message-only, IME helpers, etc.)
        if frame.width <= 0.0 && frame.height <= 0.0 {
            return None;
        }

        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            h,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        let is_on_screen = IsWindowVisible(h).as_bool() && cloaked == 0 && !IsIconic(h).as_bool();

        Some(WindowInfo {
            window_id: h.0 as usize as u32,
            pid,
            title,
            bundle_id: None,
            frame,
            is_on_screen,
        })
    }
}

/// Visible frame in screen pixels: the DWM extended bounds (no invisible
/// resize border), falling back to GetWindowRect.
fn frame_of(h: HWND) -> Option<ElementFrame> {
    unsafe {
        let mut r = RECT::default();
        let dwm = DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut RECT as *mut _,
            std::mem::size_of::<RECT>() as u32,
        );
        if dwm.is_err() {
            GetWindowRect(h, &mut r).ok()?;
        }
        Some(ElementFrame {
            x: r.left as f64,
            y: r.top as f64,
            width: (r.right - r.left) as f64,
            height: (r.bottom - r.top) as f64,
        })
    }
}
