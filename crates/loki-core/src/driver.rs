use async_trait::async_trait;

use crate::element::{AXElement, AppInfo, MenuItemState, WindowInfo, WindowRef};
use crate::error::LokiResult;
use crate::query::{ElementQuery, WindowFilter};

/// Platform-agnostic interface for desktop automation.
///
/// Phase 1 implementations: `list_windows`, `find_window`,
/// `has_accessibility_permission`, `request_accessibility_permission`.
// async_trait expands to `#[must_use]` on a boxed Future; clippy 1.99 flags that as double.
#[allow(clippy::double_must_use)]
#[async_trait]
pub trait DesktopDriver: Send + Sync {
    // ── Window discovery ──

    /// List all windows, optionally filtered.
    async fn list_windows(&self, filter: &WindowFilter) -> LokiResult<Vec<WindowInfo>>;

    /// Find the first window matching the filter.
    async fn find_window(&self, filter: &WindowFilter) -> LokiResult<Option<WindowInfo>>;

    // ── App lifecycle ──

    /// Launch an application by bundle ID or path.
    async fn launch_app(&self, target: &str, args: &[String], wait: bool) -> LokiResult<AppInfo>;

    /// Kill an application by bundle ID, name, or PID.
    async fn kill_app(&self, target: &str, force: bool) -> LokiResult<()>;

    /// Get info about a running application.
    async fn app_info(&self, target: &str) -> LokiResult<AppInfo>;

    // ── Accessibility tree ──

    /// Get the full accessibility tree for a window.
    async fn get_tree(&self, window: &WindowRef, max_depth: Option<usize>)
        -> LokiResult<AXElement>;

    /// Find elements matching a query in a window's accessibility tree.
    async fn find_elements(
        &self,
        window: &WindowRef,
        query: &ElementQuery,
    ) -> LokiResult<Vec<AXElement>>;

    // ── Input ──

    /// Click at absolute screen coordinates. If `pid` is Some, activate that app first.
    async fn click(
        &self,
        x: f64,
        y: f64,
        double: bool,
        right: bool,
        pid: Option<i32>,
    ) -> LokiResult<()>;

    /// Drag from one screen point to another with real OS-level mouse events
    /// (press → `steps` intermediate moves → release), pausing `delay_ms`
    /// between each so a controlled component can re-render mid-gesture.
    ///
    /// If `pid` is Some, activate that app first: a raw mouse event does not
    /// activate the target, and an inactive app swallows the drag with no error.
    async fn drag(
        &self,
        from: (f64, f64),
        to: (f64, f64),
        steps: usize,
        delay_ms: u64,
        pid: Option<i32>,
    ) -> LokiResult<()>;

    /// Scroll at absolute screen coordinates with real OS-level wheel events,
    /// delivered as `steps` increments `delay_ms` apart.
    ///
    /// `delta` is `(dx, dy)` in pixels, DOM/khora convention: positive `dy`
    /// scrolls down, positive `dx` scrolls right.
    ///
    /// The wheel event carries its own location, so this reaches a pane that
    /// cannot take focus — the case `key_press("pagedown")` cannot serve, since
    /// a key goes to the focused element and scrolls the document instead.
    ///
    /// If `pid` is Some, activate that app first: a raw wheel event does not
    /// activate the target, and an inactive app swallows it with no error.
    async fn wheel(
        &self,
        at: (f64, f64),
        delta: (i32, i32),
        steps: usize,
        delay_ms: u64,
        pid: Option<i32>,
    ) -> LokiResult<()>;

    /// Click the center of a UI element.
    async fn click_element(
        &self,
        window: &WindowRef,
        query: &ElementQuery,
    ) -> LokiResult<AXElement>;

    /// Type a string of text. If `pid` is Some, target that process directly.
    async fn type_text(&self, text: &str, pid: Option<i32>) -> LokiResult<()>;

    /// Press a key combination (e.g. "cmd+shift+s"). If `pid` is Some, target that process.
    async fn key_press(&self, combo: &str, pid: Option<i32>) -> LokiResult<()>;

    /// Navigate the app's menu bar (identified by `pid`) and press the item named
    /// by `path` (e.g. `["File", "Open File…"]`). Returns the pressed item.
    async fn press_menu(&self, pid: i32, path: &[String]) -> LokiResult<AXElement>;

    /// Read the state of the menu item `path` names, plus its immediate
    /// children — title, mark (checkmark/bullet), enabled, submenu-or-not.
    /// Observes without invoking the item.
    async fn menu_state(&self, pid: i32, path: &[String]) -> LokiResult<MenuItemState>;

    // ── Screenshot ──

    /// Capture a screenshot, returning the PNG bytes.
    async fn screenshot(&self, window_id: Option<u32>, screen: bool) -> LokiResult<Vec<u8>>;

    // ── Wait ──

    /// Wait for an element matching a query to appear.
    async fn wait_for(
        &self,
        window: &WindowRef,
        query: &ElementQuery,
        timeout_ms: u64,
    ) -> LokiResult<AXElement>;

    /// Wait for an element matching a query to disappear.
    async fn wait_gone(
        &self,
        window: &WindowRef,
        query: &ElementQuery,
        timeout_ms: u64,
    ) -> LokiResult<()>;

    /// Wait for a window matching the filter to appear.
    async fn wait_window(&self, filter: &WindowFilter, timeout_ms: u64) -> LokiResult<WindowInfo>;

    /// Wait for a window's title to match a pattern.
    async fn wait_title(
        &self,
        window: &WindowRef,
        pattern: &str,
        timeout_ms: u64,
    ) -> LokiResult<WindowInfo>;

    // ── Permissions ──

    /// Check whether this process has accessibility permission.
    fn has_accessibility_permission(&self) -> bool;

    /// Prompt the user to grant accessibility permission.
    fn request_accessibility_permission(&self) -> bool;
}
