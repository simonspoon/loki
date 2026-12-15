use async_trait::async_trait;
use loki_core::element::{AXElement, AppInfo, MenuItemState, WindowInfo, WindowRef};
use loki_core::query::{ElementQuery, WindowFilter};
use loki_core::{DesktopDriver, LokiError, LokiResult};

/// Windows desktop driver. Every method is a stub until its subtask lands.
#[derive(Debug, Default)]
pub struct WindowsDriver;

impl WindowsDriver {
    pub fn new() -> Self {
        Self
    }
}

fn unimplemented_on_windows<T>(what: &str) -> LokiResult<T> {
    Err(LokiError::Platform(format!(
        "{what} is not implemented on Windows yet"
    )))
}

#[async_trait]
impl DesktopDriver for WindowsDriver {
    async fn list_windows(&self, _filter: &WindowFilter) -> LokiResult<Vec<WindowInfo>> {
        unimplemented_on_windows("list_windows")
    }

    async fn find_window(&self, _filter: &WindowFilter) -> LokiResult<Option<WindowInfo>> {
        unimplemented_on_windows("find_window")
    }

    async fn launch_app(
        &self,
        _target: &str,
        _args: &[String],
        _wait: bool,
    ) -> LokiResult<AppInfo> {
        unimplemented_on_windows("launch_app")
    }

    async fn kill_app(&self, _target: &str, _force: bool) -> LokiResult<()> {
        unimplemented_on_windows("kill_app")
    }

    async fn app_info(&self, _target: &str) -> LokiResult<AppInfo> {
        unimplemented_on_windows("app_info")
    }

    async fn get_tree(
        &self,
        _window: &WindowRef,
        _max_depth: Option<usize>,
    ) -> LokiResult<AXElement> {
        unimplemented_on_windows("get_tree")
    }

    async fn find_elements(
        &self,
        _window: &WindowRef,
        _query: &ElementQuery,
    ) -> LokiResult<Vec<AXElement>> {
        unimplemented_on_windows("find_elements")
    }

    async fn click(
        &self,
        _x: f64,
        _y: f64,
        _double: bool,
        _right: bool,
        _pid: Option<i32>,
    ) -> LokiResult<()> {
        unimplemented_on_windows("click")
    }

    async fn drag(
        &self,
        _from: (f64, f64),
        _to: (f64, f64),
        _steps: usize,
        _delay_ms: u64,
        _pid: Option<i32>,
    ) -> LokiResult<()> {
        unimplemented_on_windows("drag")
    }

    async fn wheel(
        &self,
        _at: (f64, f64),
        _delta: (i32, i32),
        _steps: usize,
        _delay_ms: u64,
        _pid: Option<i32>,
    ) -> LokiResult<()> {
        unimplemented_on_windows("wheel")
    }

    async fn click_element(
        &self,
        _window: &WindowRef,
        _query: &ElementQuery,
    ) -> LokiResult<AXElement> {
        unimplemented_on_windows("click_element")
    }

    async fn type_text(&self, _text: &str, _pid: Option<i32>) -> LokiResult<()> {
        unimplemented_on_windows("type_text")
    }

    async fn key_press(&self, _combo: &str, _pid: Option<i32>) -> LokiResult<()> {
        unimplemented_on_windows("key_press")
    }

    async fn press_menu(&self, _pid: i32, _path: &[String]) -> LokiResult<AXElement> {
        unimplemented_on_windows("press_menu")
    }

    async fn menu_state(&self, _pid: i32, _path: &[String]) -> LokiResult<MenuItemState> {
        unimplemented_on_windows("menu_state")
    }

    async fn screenshot(&self, _window_id: Option<u32>, _screen: bool) -> LokiResult<Vec<u8>> {
        unimplemented_on_windows("screenshot")
    }

    async fn wait_for(
        &self,
        _window: &WindowRef,
        _query: &ElementQuery,
        _timeout_ms: u64,
    ) -> LokiResult<AXElement> {
        unimplemented_on_windows("wait_for")
    }

    async fn wait_gone(
        &self,
        _window: &WindowRef,
        _query: &ElementQuery,
        _timeout_ms: u64,
    ) -> LokiResult<()> {
        unimplemented_on_windows("wait_gone")
    }

    async fn wait_window(
        &self,
        _filter: &WindowFilter,
        _timeout_ms: u64,
    ) -> LokiResult<WindowInfo> {
        unimplemented_on_windows("wait_window")
    }

    async fn wait_title(
        &self,
        _window: &WindowRef,
        _pattern: &str,
        _timeout_ms: u64,
    ) -> LokiResult<WindowInfo> {
        unimplemented_on_windows("wait_title")
    }

    fn has_accessibility_permission(&self) -> bool {
        true
    }

    fn request_accessibility_permission(&self) -> bool {
        true
    }
}
