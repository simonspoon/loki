//! UI Automation backend: accessibility tree, element lookup, activation, menus.
//!
//! Role naming: UIA control types are mapped onto the macOS-style `AX*` role
//! names so loki-core's query code (`--role button`, `is_actionable`, ...) works
//! unchanged. The original UIA control type name is kept in `subrole`
//! (e.g. role `AXTextArea`, subrole `Document`).
//!
//! Every UIA call runs on a tokio blocking thread that has joined the COM MTA;
//! all COM objects are created and dropped inside one blocking closure, so
//! nothing COM-typed crosses an `.await`.

#![allow(non_upper_case_globals)] // UIA_*Id constants are used as match patterns

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use loki_core::element::{AXElement, ElementFrame, MenuItemState};
use loki_core::query::{pick_click_target, search_tree, ClickTarget, ElementQuery};
use loki_core::{LokiError, LokiResult};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::UI::Accessibility::*;

use crate::window;

type El = IUIAutomationElement;

/// Recursion cap for an unbounded (`max_depth: None`) tree walk.
const MAX_DEPTH: usize = 64;

/// Shared by one whole tree walk: total node count and an optional deadline.
struct Budget {
    nodes: std::cell::Cell<usize>,
    deadline: Option<Instant>,
    /// Set when the node cap, the implicit depth cap or the deadline stopped a
    /// descent, i.e. the tree is partial and absence of an element proves nothing.
    truncated: std::cell::Cell<bool>,
}

impl Budget {
    fn new(deadline: Option<Instant>) -> Self {
        Self {
            nodes: std::cell::Cell::new(0),
            deadline,
            truncated: std::cell::Cell::new(false),
        }
    }

    fn exhausted(&self) -> bool {
        let out =
            self.nodes.get() >= MAX_NODES || self.deadline.is_some_and(|d| Instant::now() >= d);
        if out {
            self.truncated.set(true);
        }
        out
    }
}

/// Safety valve on any one traversal so a pathological tree cannot hang us.
const MAX_NODES: usize = 20_000;

thread_local! {
    // Join the COM MTA once per blocking-pool thread. Never uninitialised: the
    // thread is reused and tokio tears it down with the process.
    static COM: () = unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    };
}

async fn run_blocking<T, F>(f: F) -> LokiResult<T>
where
    T: Send + 'static,
    F: FnOnce(&Uia) -> LokiResult<T> + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        COM.with(|_| ());
        let uia = Uia::new()?;
        f(&uia)
    })
    .await
    .map_err(|e| LokiError::Platform(format!("UI Automation worker failed: {e}")))?
}

fn uia_err(what: &str, e: windows::core::Error) -> LokiError {
    LokiError::Platform(format!("UI Automation {what}: {e}"))
}

struct Uia {
    uia: IUIAutomation,
    walker: IUIAutomationTreeWalker,
}

impl Uia {
    fn new() -> LokiResult<Self> {
        unsafe {
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| uia_err("init", e))?;
            let walker = uia
                .ControlViewWalker()
                .map_err(|e| uia_err("tree walker", e))?;
            Ok(Self { uia, walker })
        }
    }

    fn window_element(&self, window_id: u32) -> LokiResult<El> {
        unsafe { self.uia.ElementFromHandle(window::hwnd(window_id)) }.map_err(|e| {
            LokiError::WindowNotFound(format!(
                "window {window_id} has no UI Automation element: {e}"
            ))
        })
    }

    fn children(&self, el: &El) -> Vec<El> {
        let mut out = Vec::new();
        unsafe {
            let mut next = self.walker.GetFirstChildElement(el).ok();
            while let Some(c) = next {
                next = self.walker.GetNextSiblingElement(&c).ok();
                out.push(c);
                if out.len() >= MAX_NODES {
                    break;
                }
            }
        }
        out
    }

    /// Breadth-first search below `root` (not including it), shallowest first.
    fn find_bfs(&self, root: &El, max_depth: usize, pred: &dyn Fn(&El) -> bool) -> Option<El> {
        let mut queue: VecDeque<(El, usize)> = VecDeque::new();
        queue.push_back((root.clone(), 0));
        let mut seen = 0;
        while let Some((el, d)) = queue.pop_front() {
            if d >= max_depth {
                continue;
            }
            for c in self.children(&el) {
                if pred(&c) {
                    return Some(c);
                }
                seen += 1;
                if seen > MAX_NODES {
                    return None;
                }
                queue.push_back((c, d + 1));
            }
        }
        None
    }

    /// All elements below `root` (excluding it) up to `max_depth` matching `pred`.
    fn collect(&self, root: &El, max_depth: usize, pred: &dyn Fn(&El) -> bool) -> Vec<El> {
        let mut out = Vec::new();
        let mut queue: VecDeque<(El, usize)> = VecDeque::new();
        queue.push_back((root.clone(), 0));
        let mut seen = 0;
        while let Some((el, d)) = queue.pop_front() {
            if d >= max_depth {
                continue;
            }
            for c in self.children(&el) {
                if pred(&c) {
                    out.push(c.clone());
                }
                seen += 1;
                if seen > MAX_NODES {
                    return out;
                }
                queue.push_back((c, d + 1));
            }
        }
        out
    }

    fn walk(
        &self,
        el: &El,
        max_depth: Option<usize>,
        depth: usize,
        path: Vec<usize>,
        budget: &Budget,
    ) -> AXElement {
        budget.nodes.set(budget.nodes.get() + 1);
        let mut node = read_element(el, path.clone());
        if max_depth.is_some_and(|d| depth >= d) {
            return node;
        }
        if depth >= MAX_DEPTH {
            budget.truncated.set(true);
            return node;
        }
        if budget.exhausted() {
            return node;
        }
        for (i, c) in self.children(el).iter().enumerate() {
            if budget.exhausted() {
                break;
            }
            let mut p = path.clone();
            p.push(i);
            node.children
                .push(self.walk(c, max_depth, depth + 1, p, budget));
        }
        node
    }

    /// Re-resolve a child-index path (as produced by `walk`) to a live element.
    fn follow(&self, root: &El, path: &[usize]) -> Option<El> {
        let mut cur = root.clone();
        for &i in path {
            cur = self.children(&cur).into_iter().nth(i)?;
        }
        Some(cur)
    }
}

// ── Element reading ──

fn control_type(el: &El) -> i32 {
    unsafe { el.CurrentControlType() }.map(|c| c.0).unwrap_or(0)
}

fn non_empty(s: windows::core::Result<windows::core::BSTR>) -> Option<String> {
    let s = String::from_utf16_lossy(&s.ok()?);
    (!s.is_empty()).then_some(s)
}

/// UIA control type -> (AX-style role, UIA control type name).
fn role_of(ct: i32) -> (&'static str, &'static str) {
    match UIA_CONTROLTYPE_ID(ct) {
        UIA_ButtonControlTypeId => ("AXButton", "Button"),
        UIA_CalendarControlTypeId => ("AXGroup", "Calendar"),
        UIA_CheckBoxControlTypeId => ("AXCheckBox", "CheckBox"),
        UIA_ComboBoxControlTypeId => ("AXComboBox", "ComboBox"),
        UIA_EditControlTypeId => ("AXTextField", "Edit"),
        UIA_HyperlinkControlTypeId => ("AXLink", "Hyperlink"),
        UIA_ImageControlTypeId => ("AXImage", "Image"),
        UIA_ListItemControlTypeId => ("AXRow", "ListItem"),
        UIA_ListControlTypeId => ("AXList", "List"),
        UIA_MenuControlTypeId => ("AXMenu", "Menu"),
        UIA_MenuBarControlTypeId => ("AXMenuBar", "MenuBar"),
        UIA_MenuItemControlTypeId => ("AXMenuItem", "MenuItem"),
        UIA_ProgressBarControlTypeId => ("AXProgressIndicator", "ProgressBar"),
        UIA_RadioButtonControlTypeId => ("AXRadioButton", "RadioButton"),
        UIA_ScrollBarControlTypeId => ("AXScrollBar", "ScrollBar"),
        UIA_SliderControlTypeId => ("AXSlider", "Slider"),
        UIA_SpinnerControlTypeId => ("AXIncrementor", "Spinner"),
        UIA_StatusBarControlTypeId => ("AXStatusBar", "StatusBar"),
        UIA_TabControlTypeId => ("AXTabGroup", "Tab"),
        UIA_TabItemControlTypeId => ("AXTabItem", "TabItem"),
        UIA_TextControlTypeId => ("AXStaticText", "Text"),
        UIA_ToolBarControlTypeId => ("AXToolbar", "ToolBar"),
        UIA_ToolTipControlTypeId => ("AXHelpTag", "ToolTip"),
        UIA_TreeControlTypeId => ("AXOutline", "Tree"),
        UIA_TreeItemControlTypeId => ("AXRow", "TreeItem"),
        UIA_GroupControlTypeId => ("AXGroup", "Group"),
        UIA_ThumbControlTypeId => ("AXHandle", "Thumb"),
        UIA_DataGridControlTypeId => ("AXTable", "DataGrid"),
        UIA_DataItemControlTypeId => ("AXRow", "DataItem"),
        UIA_DocumentControlTypeId => ("AXTextArea", "Document"),
        UIA_SplitButtonControlTypeId => ("AXMenuButton", "SplitButton"),
        UIA_WindowControlTypeId => ("AXWindow", "Window"),
        UIA_PaneControlTypeId => ("AXGroup", "Pane"),
        UIA_HeaderControlTypeId => ("AXGroup", "Header"),
        UIA_HeaderItemControlTypeId => ("AXColumn", "HeaderItem"),
        UIA_TableControlTypeId => ("AXTable", "Table"),
        UIA_TitleBarControlTypeId => ("AXTitleBar", "TitleBar"),
        UIA_SeparatorControlTypeId => ("AXSplitter", "Separator"),
        UIA_AppBarControlTypeId => ("AXToolbar", "AppBar"),
        UIA_SemanticZoomControlTypeId => ("AXGroup", "SemanticZoom"),
        UIA_CustomControlTypeId => ("AXUnknown", "Custom"),
        _ => ("AXUnknown", "Unknown"),
    }
}

fn read_value(el: &El, ct: i32) -> Option<String> {
    let ct = UIA_CONTROLTYPE_ID(ct);
    unsafe {
        if matches!(ct, UIA_CheckBoxControlTypeId | UIA_RadioButtonControlTypeId) {
            // Same convention as macOS AXValue on checkboxes: "1" / "0" / "2".
            if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
            {
                return p.CurrentToggleState().ok().map(|s| s.0.to_string());
            }
        }
        if matches!(
            ct,
            UIA_EditControlTypeId
                | UIA_DocumentControlTypeId
                | UIA_ComboBoxControlTypeId
                | UIA_SpinnerControlTypeId
                | UIA_SliderControlTypeId
                | UIA_ListItemControlTypeId
                | UIA_TextControlTypeId
        ) {
            if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
                return non_empty(p.CurrentValue());
            }
        }
    }
    None
}

fn read_element(el: &El, path: Vec<usize>) -> AXElement {
    unsafe {
        let ct = control_type(el);
        let (role, subrole) = role_of(ct);
        let frame = el.CurrentBoundingRectangle().ok().and_then(|r| {
            // Empty / off-screen elements report an all-zero or inverted rect.
            let (w, h) = ((r.right - r.left) as f64, (r.bottom - r.top) as f64);
            (w > 0.0 || h > 0.0).then_some(ElementFrame {
                x: r.left as f64,
                y: r.top as f64,
                width: w,
                height: h,
            })
        });
        AXElement {
            role: role.to_string(),
            subrole: Some(subrole.to_string()),
            title: non_empty(el.CurrentName()),
            value: read_value(el, ct),
            description: non_empty(el.CurrentHelpText()),
            identifier: non_empty(el.CurrentAutomationId()),
            frame,
            enabled: el.CurrentIsEnabled().map(|b| b.as_bool()).unwrap_or(false),
            focused: el
                .CurrentHasKeyboardFocus()
                .map(|b| b.as_bool())
                .unwrap_or(false),
            path,
            children: Vec::new(),
        }
    }
}

// ── Tree / find / click ──

pub async fn get_tree(window_id: u32, max_depth: Option<usize>) -> LokiResult<AXElement> {
    get_tree_until(window_id, max_depth, None).await
}

/// Like `get_tree`, but stops descending once `deadline` passes (the partial
/// tree is returned).
pub async fn get_tree_until(
    window_id: u32,
    max_depth: Option<usize>,
    deadline: Option<Instant>,
) -> LokiResult<AXElement> {
    Ok(get_tree_flagged(window_id, max_depth, deadline).await?.0)
}

/// `get_tree_until` plus whether the walk was cut short by a cap or the deadline.
async fn get_tree_flagged(
    window_id: u32,
    max_depth: Option<usize>,
    deadline: Option<Instant>,
) -> LokiResult<(AXElement, bool)> {
    run_blocking(move |u| {
        let root = u.window_element(window_id)?;
        let budget = Budget::new(deadline);
        let tree = u.walk(&root, max_depth, 0, vec![], &budget);
        Ok((tree, budget.truncated.get()))
    })
    .await
}

pub async fn find_elements(window_id: u32, query: &ElementQuery) -> LokiResult<Vec<AXElement>> {
    Ok(find_elements_until(window_id, query, None).await?.0)
}

/// Matches plus a flag that is true when the walk was truncated (node cap,
/// depth cap or deadline), so an empty result is not proof of absence.
pub async fn find_elements_until(
    window_id: u32,
    query: &ElementQuery,
    deadline: Option<Instant>,
) -> LokiResult<(Vec<AXElement>, bool)> {
    let (tree, truncated) = get_tree_flagged(window_id, query.max_depth, deadline).await?;
    Ok((search_tree(&tree, query), truncated))
}

/// Activate an element without synthesising mouse input: Invoke, Toggle,
/// SelectionItem, ExpandCollapse, LegacyIAccessible default action, then focus
/// for text inputs. Real coordinate clicks need the input subtask.
fn activate(el: &El) -> LokiResult<&'static str> {
    unsafe {
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
            if p.Invoke().is_ok() {
                return Ok("Invoke");
            }
        }
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
            if p.Toggle().is_ok() {
                return Ok("Toggle");
            }
        }
        if let Ok(p) =
            el.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
        {
            if p.Select().is_ok() {
                return Ok("SelectionItem");
            }
        }
        if let Ok(p) = el
            .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
        {
            let state = p.CurrentExpandCollapseState().ok();
            let r = if state == Some(ExpandCollapseState_Expanded) {
                p.Collapse()
            } else {
                p.Expand()
            };
            if r.is_ok() {
                return Ok("ExpandCollapse");
            }
        }
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
            UIA_LegacyIAccessiblePatternId,
        ) {
            if p.DoDefaultAction().is_ok() {
                return Ok("DoDefaultAction");
            }
        }
        if matches!(
            UIA_CONTROLTYPE_ID(control_type(el)),
            UIA_EditControlTypeId | UIA_DocumentControlTypeId | UIA_ComboBoxControlTypeId
        ) && el.SetFocus().is_ok()
        {
            return Ok("SetFocus");
        }
    }
    Err(LokiError::InputError(
        "element exposes no UI Automation action (Invoke, Toggle, SelectionItem, \
         ExpandCollapse, default action); coordinate clicks are not available for this element"
            .into(),
    ))
}

pub async fn click_element(window_id: u32, query: &ElementQuery) -> LokiResult<AXElement> {
    let query = query.clone();
    run_blocking(move |u| {
        let root = u.window_element(window_id)?;
        let budget = Budget::new(None);
        let tree = u.walk(&root, query.max_depth, 0, vec![], &budget);
        let matches = search_tree(&tree, &query);
        let target = match pick_click_target(&matches) {
            ClickTarget::One(el) => el.clone(),
            ClickTarget::None => {
                let note = if budget.truncated.get() {
                    " (the tree walk was truncated by the node or depth cap)"
                } else {
                    ""
                };
                return Err(LokiError::ElementNotFound(format!(
                    "no element matching query in window {window_id}{note}"
                )));
            }
            ClickTarget::Ambiguous(c) => {
                let listed: Vec<AXElement> = c.into_iter().cloned().collect();
                return Err(LokiError::AmbiguousMatch(format!(
                    "{} clickable elements match in window {window_id} — narrow with --role, \
                     --title or --id, or pin --label with a glob:\n{}",
                    listed.len(),
                    loki_core::output::format_elements(
                        &listed,
                        loki_core::output::OutputFormat::Text
                    )
                )));
            }
        };
        let live = u.follow(&root, &target.path).ok_or_else(|| {
            LokiError::ElementNotFound("matched element vanished before it could be clicked".into())
        })?;
        let how = activate(&live)?;
        tracing::debug!(role = %target.role, title = ?target.title, how, "activated element");
        Ok(target)
    })
    .await
}

// ── Menus ──

/// Case-insensitive, accelerator (`&`) / trailing ellipsis / shortcut-text insensitive.
fn norm_menu(s: &str) -> String {
    let s = s.split('\t').next().unwrap_or(s);
    s.replace('&', "")
        .trim()
        .trim_end_matches('…')
        .trim_end_matches("...")
        .trim()
        .to_lowercase()
}

fn menu_name(el: &El) -> String {
    non_empty(unsafe { el.CurrentName() }).unwrap_or_default()
}

fn is_menu_item(el: &El) -> bool {
    control_type(el) == UIA_MenuItemControlTypeId.0
}

fn pick_menu(cands: &[El], seg: &str) -> Option<El> {
    let want = norm_menu(seg);
    cands
        .iter()
        .find(|c| norm_menu(&menu_name(c)) == want)
        .or_else(|| {
            cands
                .iter()
                .find(|c| norm_menu(&menu_name(c)).contains(&want))
        })
        .cloned()
}

fn has_submenu(el: &El) -> bool {
    unsafe {
        el.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
            .ok()
            .and_then(|p| p.CurrentExpandCollapseState().ok())
            .is_some_and(|s| s != ExpandCollapseState_LeafNode)
    }
}

fn expand(el: &El) -> LokiResult<()> {
    unsafe {
        if let Ok(p) = el
            .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
        {
            if p.Expand().is_ok() {
                return Ok(());
            }
        }
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
            if p.Invoke().is_ok() {
                return Ok(());
            }
        }
    }
    Err(LokiError::InputError(format!(
        "menu '{}' cannot be expanded through UI Automation",
        menu_name(el)
    )))
}

fn collapse(el: &El) {
    unsafe {
        if let Ok(p) = el
            .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
        {
            let _ = p.Collapse();
        }
    }
}

fn mark_of(el: &El) -> Option<String> {
    unsafe {
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
            if p.CurrentToggleState().ok() == Some(ToggleState_On) {
                return Some("✓".into());
            }
        }
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
            UIA_LegacyIAccessiblePatternId,
        ) {
            // STATE_SYSTEM_CHECKED
            if p.CurrentState().ok().is_some_and(|s| s & 0x10 != 0) {
                return Some("✓".into());
            }
        }
    }
    None
}

impl Uia {
    fn menu_bar(&self, pid: u32) -> LokiResult<El> {
        for w in window::list_all_windows()
            .into_iter()
            .filter(|w| w.pid == pid)
        {
            if let Ok(root) = self.window_element(w.window_id) {
                if let Some(bar) =
                    self.find_bfs(&root, 8, &|e| control_type(e) == UIA_MenuBarControlTypeId.0)
                {
                    return Ok(bar);
                }
            }
        }
        Err(LokiError::ElementNotFound(format!(
            "no menu bar found for pid {pid} (the app may draw its own menus)"
        )))
    }

    /// Menu items living in the app's popup windows (top-level children of the
    /// desktop owned by `pid`) — where XAML / modern flyouts put expanded menus.
    fn popup_items(&self, pid: u32) -> Vec<El> {
        let Ok(desktop) = (unsafe { self.uia.GetRootElement() }) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for top in self.children(&desktop) {
            if unsafe { top.CurrentProcessId() }.ok() == Some(pid as i32) {
                out.extend(self.collect(&top, 6, &is_menu_item));
            }
        }
        out
    }

    /// Walk `path` through the menus, expanding every level but the last.
    /// Returns the final item and the items left expanded.
    fn resolve_menu(&self, pid: u32, path: &[String]) -> LokiResult<(El, Vec<El>)> {
        if path.is_empty() {
            return Err(LokiError::ElementNotFound("empty menu path".into()));
        }
        let bar = self.menu_bar(pid)?;
        let mut opened: Vec<El> = Vec::new();
        let mut cur: Option<El> = None;
        // Popup items visible before the last expansion, to tell new ones apart.
        let mut before: Vec<String> = Vec::new();
        for (i, seg) in path.iter().enumerate() {
            let item = if i == 0 {
                pick_menu(&self.collect(&bar, 1, &is_menu_item), seg)
            } else {
                let prev = cur.as_ref().unwrap();
                let deadline = Instant::now() + Duration::from_millis(1500);
                loop {
                    let mut cands = self.collect(prev, 3, &is_menu_item);
                    if cands.is_empty() {
                        cands = self
                            .popup_items(pid)
                            .into_iter()
                            .filter(|c| !before.contains(&menu_name(c)))
                            .collect();
                    }
                    if let Some(f) = pick_menu(&cands, seg) {
                        break Some(f);
                    }
                    if Instant::now() >= deadline {
                        break None;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            };
            let Some(item) = item else {
                for o in opened.iter().rev() {
                    collapse(o);
                }
                return Err(LokiError::ElementNotFound(format!(
                    "menu item '{seg}' not found (path: {})",
                    path.join(" > ")
                )));
            };
            if i + 1 < path.len() {
                before = self.popup_items(pid).iter().map(menu_name).collect();
                if let Err(e) = expand(&item) {
                    for o in opened.iter().rev() {
                        collapse(o);
                    }
                    return Err(e);
                }
                opened.push(item.clone());
            }
            cur = Some(item);
        }
        Ok((cur.unwrap(), opened))
    }
}

pub async fn press_menu(pid: u32, path: Vec<String>) -> LokiResult<AXElement> {
    run_blocking(move |u| {
        let (item, opened) = u.resolve_menu(pid, &path)?;
        let node = read_element(&item, vec![]);
        match activate(&item) {
            Ok(_) => Ok(node),
            Err(e) => {
                for o in opened.iter().rev() {
                    collapse(o);
                }
                Err(e)
            }
        }
    })
    .await
}

fn menu_state_of(el: &El) -> MenuItemState {
    let mark = mark_of(el);
    MenuItemState {
        title: menu_name(el),
        marked: mark.is_some(),
        mark,
        enabled: unsafe { el.CurrentIsEnabled() }
            .map(|b| b.as_bool())
            .unwrap_or(false),
        has_submenu: has_submenu(el),
        children: Vec::new(),
    }
}

pub async fn menu_state(pid: u32, path: Vec<String>) -> LokiResult<MenuItemState> {
    run_blocking(move |u| {
        let (item, mut opened) = u.resolve_menu(pid, &path)?;
        let mut state = menu_state_of(&item);
        if state.has_submenu {
            let before: Vec<String> = u.popup_items(pid).iter().map(menu_name).collect();
            if expand(&item).is_ok() {
                opened.push(item.clone());
                let deadline = Instant::now() + Duration::from_millis(1500);
                loop {
                    let mut kids = u.collect(&item, 3, &is_menu_item);
                    if kids.is_empty() {
                        kids = u
                            .popup_items(pid)
                            .into_iter()
                            .filter(|c| !before.contains(&menu_name(c)))
                            .collect();
                    }
                    if !kids.is_empty() || Instant::now() >= deadline {
                        state.children = kids.iter().map(menu_state_of).collect();
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
        // Observe only: leave the menus closed.
        for o in opened.iter().rev() {
            collapse(o);
        }
        Ok(state)
    })
    .await
}
