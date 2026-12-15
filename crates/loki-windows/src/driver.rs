use async_trait::async_trait;
use loki_core::element::{AXElement, AppInfo, MenuItemState, WindowInfo, WindowRef};
use loki_core::query::{ElementQuery, WindowFilter};
use loki_core::{DesktopDriver, LokiError, LokiResult};
use tokio::time::{sleep, Duration, Instant};
use tracing::debug;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

use crate::app::{self, Target};
use crate::{input, screenshot, uia, window};

/// Windows desktop driver.
#[derive(Debug)]
pub struct WindowsDriver;

impl Default for WindowsDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowsDriver {
    pub fn new() -> Self {
        // Without DPI awareness Windows hands back scaled (virtualized) rects,
        // cursor coordinates and captures, so every command needs this.
        static DPI: std::sync::Once = std::sync::Once::new();
        DPI.call_once(|| unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        });
        Self
    }
}

/// Activate the target app first when a pid is given (raw input does not).
fn activate(pid: Option<i32>) -> LokiResult<()> {
    match pid {
        Some(p) => input::activate_app(p as u32),
        None => Ok(()),
    }
}

#[async_trait]
impl DesktopDriver for WindowsDriver {
    async fn list_windows(&self, filter: &WindowFilter) -> LokiResult<Vec<WindowInfo>> {
        // Same shared predicate as the macOS driver (see WindowFilter::matches).
        Ok(window::list_all_windows()
            .into_iter()
            .filter(|w| filter.matches(w))
            .collect())
    }

    async fn find_window(&self, filter: &WindowFilter) -> LokiResult<Option<WindowInfo>> {
        Ok(self.list_windows(filter).await?.into_iter().next())
    }

    async fn launch_app(&self, target: &str, args: &[String], wait: bool) -> LokiResult<AppInfo> {
        let app_target = Target::parse(target);
        let spawned = app::launch_app(&app_target, args)?;
        // Prefer the process we just started; it may not be the first match
        // when other instances are already running.
        let lookup = |t: &Target| match spawned {
            Some(pid) => app::get_app_info(&Target::Pid(pid)).or_else(|_| app::get_app_info(t)),
            None => app::get_app_info(t),
        };

        if wait {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut delay = Duration::from_millis(50);
            let max_delay = Duration::from_millis(500);
            loop {
                if let Ok(info) = lookup(&app_target) {
                    return Ok(info);
                }
                if Instant::now() >= deadline {
                    return Err(LokiError::Timeout(10_000));
                }
                sleep(delay).await;
                delay = (delay * 2).min(max_delay);
            }
        } else {
            sleep(Duration::from_millis(200)).await;
            lookup(&app_target)
        }
    }

    async fn kill_app(&self, target: &str, force: bool) -> LokiResult<()> {
        app::kill_app(&Target::parse(target), force)
    }

    async fn app_info(&self, target: &str) -> LokiResult<AppInfo> {
        app::get_app_info(&Target::parse(target))
    }

    async fn get_tree(
        &self,
        window: &WindowRef,
        max_depth: Option<usize>,
    ) -> LokiResult<AXElement> {
        uia::get_tree(window.window_id, max_depth).await
    }

    async fn find_elements(
        &self,
        window: &WindowRef,
        query: &ElementQuery,
    ) -> LokiResult<Vec<AXElement>> {
        uia::find_elements(window.window_id, query).await
    }

    async fn click(
        &self,
        x: f64,
        y: f64,
        double: bool,
        right: bool,
        pid: Option<i32>,
    ) -> LokiResult<()> {
        activate(pid)?;
        if double {
            input::double_click_at(x, y)
        } else if right {
            input::right_click_at(x, y)
        } else {
            input::click_at(x, y)
        }
    }

    async fn drag(
        &self,
        from: (f64, f64),
        to: (f64, f64),
        steps: usize,
        delay_ms: u64,
        pid: Option<i32>,
    ) -> LokiResult<()> {
        activate(pid)?;
        input::drag_from_to(from.0, from.1, to.0, to.1, steps, delay_ms)
    }

    async fn wheel(
        &self,
        at: (f64, f64),
        delta: (i32, i32),
        steps: usize,
        delay_ms: u64,
        pid: Option<i32>,
    ) -> LokiResult<()> {
        activate(pid)?;
        input::scroll_at(at.0, at.1, delta.0, delta.1, steps, delay_ms)
    }

    async fn click_element(
        &self,
        window: &WindowRef,
        query: &ElementQuery,
    ) -> LokiResult<AXElement> {
        uia::click_element(window.window_id, query).await
    }

    async fn type_text(&self, text: &str, pid: Option<i32>) -> LokiResult<()> {
        activate(pid)?;
        input::type_text(text, pid)
    }

    async fn key_press(&self, combo: &str, pid: Option<i32>) -> LokiResult<()> {
        activate(pid)?;
        input::send_key_combo(combo, pid)
    }

    async fn press_menu(&self, pid: i32, path: &[String]) -> LokiResult<AXElement> {
        uia::press_menu(pid as u32, path.to_vec()).await
    }

    async fn menu_state(&self, pid: i32, path: &[String]) -> LokiResult<MenuItemState> {
        uia::menu_state(pid as u32, path.to_vec()).await
    }

    async fn screenshot(&self, window_id: Option<u32>, screen: bool) -> LokiResult<Vec<u8>> {
        match (window_id, screen) {
            (_, true) => screenshot::capture_screen(),
            (Some(id), false) => screenshot::capture_window(id),
            (None, false) => Err(LokiError::ScreenshotFailed(
                "specify --window <ID> or --screen".into(),
            )),
        }
    }

    async fn wait_for(
        &self,
        window: &WindowRef,
        query: &ElementQuery,
        timeout_ms: u64,
    ) -> LokiResult<AXElement> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let mut delay = Duration::from_millis(50);
        let max_delay = Duration::from_millis(500);

        loop {
            if let Ok((elements, _)) =
                uia::find_elements_until(window.window_id, query, Some(deadline.into_std())).await
            {
                if let Some(el) = elements.into_iter().next() {
                    debug!(role = ?query.role, title = ?query.title, "element appeared");
                    return Ok(el);
                }
            }
            if Instant::now() >= deadline {
                return Err(LokiError::Timeout(timeout_ms));
            }
            sleep(delay).await;
            delay = (delay * 2).min(max_delay);
        }
    }

    async fn wait_gone(
        &self,
        window: &WindowRef,
        query: &ElementQuery,
        timeout_ms: u64,
    ) -> LokiResult<()> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let mut delay = Duration::from_millis(50);
        let max_delay = Duration::from_millis(500);

        loop {
            match uia::find_elements_until(window.window_id, query, Some(deadline.into_std())).await
            {
                // A truncated walk may have missed the element: keep polling.
                Ok((elements, false)) if elements.is_empty() => {
                    debug!(role = ?query.role, title = ?query.title, "element gone");
                    return Ok(());
                }
                Err(_) => return Ok(()), // element tree not accessible = gone
                _ => {}
            }
            if Instant::now() >= deadline {
                return Err(LokiError::Timeout(timeout_ms));
            }
            sleep(delay).await;
            delay = (delay * 2).min(max_delay);
        }
    }

    async fn wait_window(&self, filter: &WindowFilter, timeout_ms: u64) -> LokiResult<WindowInfo> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let mut delay = Duration::from_millis(50);
        let max_delay = Duration::from_millis(500);

        loop {
            if let Some(win) = self.find_window(filter).await? {
                debug!(window_id = win.window_id, "window appeared");
                return Ok(win);
            }
            if Instant::now() >= deadline {
                return Err(LokiError::Timeout(timeout_ms));
            }
            sleep(delay).await;
            delay = (delay * 2).min(max_delay);
        }
    }

    async fn wait_title(
        &self,
        window: &WindowRef,
        pattern: &str,
        timeout_ms: u64,
    ) -> LokiResult<WindowInfo> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let mut delay = Duration::from_millis(50);
        let max_delay = Duration::from_millis(500);
        let pattern = loki_core::query::auto_wrap_pattern(pattern);

        loop {
            if let Some(info) = window::list_all_windows()
                .into_iter()
                .find(|w| w.window_id == window.window_id)
            {
                if loki_core::query::glob_matches(&pattern, &info.title) {
                    debug!(pattern, title = %info.title, "title matched");
                    return Ok(info);
                }
            }
            if Instant::now() >= deadline {
                return Err(LokiError::Timeout(timeout_ms));
            }
            sleep(delay).await;
            delay = (delay * 2).min(max_delay);
        }
    }

    fn has_accessibility_permission(&self) -> bool {
        true
    }

    fn request_accessibility_permission(&self) -> bool {
        true
    }
}
