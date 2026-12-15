//! Screen and window capture to PNG via GDI.
//!
//! A window is rendered with `PrintWindow(PW_RENDERFULLCONTENT)`, which also
//! captures DirectComposition/GPU-drawn content and windows that are covered;
//! the full screen is a `BitBlt` of the whole virtual desktop (all monitors).

use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};
use loki_core::{LokiError, LokiResult};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    GetWindowDC, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT,
    DIB_RGB_COLORS, HDC, SRCCOPY,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, GetWindowRect, IsIconic, IsWindow, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

use crate::window;

const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);

fn fail(msg: impl Into<String>) -> LokiError {
    LokiError::ScreenshotFailed(msg.into())
}

pub fn capture_window(window_id: u32) -> LokiResult<Vec<u8>> {
    let h = window::hwnd(window_id);
    unsafe {
        if !IsWindow(Some(h)).as_bool() {
            return Err(fail(format!("window {window_id} does not exist")));
        }
        if IsIconic(h).as_bool() {
            return Err(fail(format!("window {window_id} is minimized")));
        }
        let mut r = RECT::default();
        GetWindowRect(h, &mut r).map_err(|e| fail(format!("GetWindowRect failed: {e}")))?;
        let (w, ht) = (r.right - r.left, r.bottom - r.top);
        let src = GetWindowDC(Some(h));
        let result = capture(src, w, ht, |mem| {
            if PrintWindow(h, mem, PW_RENDERFULLCONTENT).as_bool() {
                Ok(())
            } else {
                // Fall back to copying whatever is on screen for the window.
                BitBlt(mem, 0, 0, w, ht, Some(src), 0, 0, SRCCOPY)
                    .map_err(|e| fail(format!("PrintWindow and BitBlt both failed: {e}")))
            }
        });
        ReleaseDC(Some(h), src);
        result
    }
}

pub fn capture_screen() -> LokiResult<Vec<u8>> {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        let src = GetDC(None);
        let result = capture(src, w, h, |mem| {
            BitBlt(mem, 0, 0, w, h, Some(src), x, y, SRCCOPY | CAPTUREBLT)
                .map_err(|e| fail(format!("BitBlt failed: {e}")))
        });
        ReleaseDC(None, src);
        result
    }
}

/// Run `paint` against a memory DC of `w`x`h`, then read the pixels out as PNG.
unsafe fn capture(
    src: HDC,
    w: i32,
    h: i32,
    paint: impl FnOnce(HDC) -> LokiResult<()>,
) -> LokiResult<Vec<u8>> {
    unsafe {
        if w <= 0 || h <= 0 {
            return Err(fail(format!("empty capture area {w}x{h}")));
        }
        let mem = CreateCompatibleDC(Some(src));
        let bmp = CreateCompatibleBitmap(src, w, h);
        let old = SelectObject(mem, bmp.into());
        let painted = paint(mem);

        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w as usize) * (h as usize) * 4];
        let lines = GetDIBits(
            mem,
            bmp,
            0,
            h as u32,
            Some(px.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );

        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);

        painted?;
        if lines == 0 {
            return Err(fail("GetDIBits returned no scanlines"));
        }
        // BGRA -> RGB (GDI leaves alpha undefined).
        let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
        for p in px.as_chunks::<4>().0 {
            rgb.extend_from_slice(&[p[2], p[1], p[0]]);
        }
        let mut png = Vec::new();
        PngEncoder::new(&mut png)
            .write_image(&rgb, w as u32, h as u32, ExtendedColorType::Rgb8)
            .map_err(|e| fail(format!("PNG encoding failed: {e}")))?;
        Ok(png)
    }
}
