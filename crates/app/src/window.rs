use crate::cdp_webmcp::CdpManager;
use crate::config::LayoutMode;
use crate::state::{AppState, CompanionState, LayoutState, UiCommand};
use cef::sys::cef_event_flags_t;
use cef::*;
use std::cell::RefCell;
use std::rc::Rc as StdRc;
use std::sync::Arc;

const AVATAR_SIZE: i32 = 88;
const EXPANDED_HEIGHT: i32 = 680;
const SCREEN_MARGIN: i32 = 24;

// ---------------------------------------------------------------------------
// CEF UI 线程窗口控制器：独立主窗口 + 默认置顶 2D 头像智能伙伴独立浮窗
// ---------------------------------------------------------------------------

thread_local! {
    static UI_CONTROLLER: RefCell<Option<StdRc<RefCell<WindowController>>>> = const { RefCell::new(None) };
}

struct WindowController {
    state: Arc<AppState>,
    tokio_handle: tokio::runtime::Handle,
    main_window: Option<Window>,
    main_view: Option<BrowserView>,
    main_browser: Option<Browser>,
    companion_window: Option<Window>,
    panel_view: Option<BrowserView>,
    panel_browser: Option<Browser>,
    devtools_registration: Option<Registration>,
    companion_state: CompanionState,
    shutting_down: bool,
}

impl WindowController {
    fn new(state: Arc<AppState>, tokio_handle: tokio::runtime::Handle) -> Self {
        let companion_state = state
            .companion
            .read()
            .expect("companion lock poisoned")
            .clone();
        Self {
            state,
            tokio_handle,
            main_window: None,
            main_view: None,
            main_browser: None,
            companion_window: None,
            panel_view: None,
            panel_browser: None,
            devtools_registration: None,
            companion_state,
            shutting_down: false,
        }
    }
}

fn work_area_for_window(win: Option<&Window>) -> Rect {
    if let Some(w) = win {
        if let Some(disp) = w.display() {
            let wa = disp.work_area();
            if wa.width > 0 && wa.height > 0 {
                return wa;
            }
        }
    }
    if let Some(disp) = display_get_primary() {
        let wa = disp.work_area();
        if wa.width > 0 && wa.height > 0 {
            return wa;
        }
    }
    Rect {
        x: 0,
        y: 0,
        width: 1440,
        height: 900,
    }
}

fn clamp_bounds_to_work_area(bounds: Rect, wa: Rect) -> Rect {
    let width = bounds.width.min((wa.width - 24).max(AVATAR_SIZE));
    let height = bounds.height.min((wa.height - 24).max(AVATAR_SIZE));
    let min_x = wa.x + 8;
    let max_x = (wa.x + wa.width - width - 8).max(min_x);
    let min_y = wa.y + 8;
    let max_y = (wa.y + wa.height - height - 8).max(min_y);
    Rect {
        x: bounds.x.clamp(min_x, max_x),
        y: bounds.y.clamp(min_y, max_y),
        width,
        height,
    }
}

fn compute_initial_companion_bounds(state: &AppState) -> Rect {
    let wa = work_area_for_window(None);
    let comp = state.companion.read().expect("companion lock poisoned").clone();
    let (w, h) = if comp.expanded {
        (state.config.panel_width.clamp(360, 560), EXPANDED_HEIGHT)
    } else {
        (AVATAR_SIZE, AVATAR_SIZE)
    };
    let desired = Rect {
        x: wa.x + wa.width - w - SCREEN_MARGIN,
        y: wa.y + wa.height - h - SCREEN_MARGIN - 12,
        width: w,
        height: h,
    };
    clamp_bounds_to_work_area(desired, wa)
}

/// 创建独立的无边框、默认置顶 2D 头像智能伙伴浮窗。
fn create_companion_window_unlocked(state: Arc<AppState>) {
    let already = with_ui_controller_ret(|ctrl| ctrl.companion_window.is_some()).unwrap_or(false);
    if already {
        return;
    }
    let mut delegate = CompanionWindowDelegate::new(state);
    window_create_top_level(Some(&mut delegate));
}

/// 更新独立伙伴浮窗的可见性、展开/收起（头像 ↔ 对话框）与置顶状态。
/// 重要：所有 CEF C++ 调用均在释放 `RefCell` 借用后执行，避免回调重入。
fn apply_companion_state_unlocked(
    visible: Option<bool>,
    expanded: Option<bool>,
    always_on_top: Option<bool>,
) {
    let snapshot = with_ui_controller_ret(|ctrl| {
        let prev = ctrl.companion_state.clone();
        let next_visible = visible.unwrap_or(prev.visible);
        let next_expanded = expanded.unwrap_or(prev.expanded);
        let next_top = always_on_top.unwrap_or(prev.always_on_top);
        (
            ctrl.state.clone(),
            ctrl.companion_window.clone(),
            ctrl.panel_browser.clone(),
            prev,
            next_visible,
            next_expanded,
            next_top,
        )
    });

    let Some((state, companion_win, panel_browser, prev, next_visible, next_expanded, next_top)) =
        snapshot
    else {
        return;
    };

    let Some(win) = companion_win else {
        if next_visible {
            with_ui_controller(|ctrl| {
                ctrl.companion_state.visible = true;
                ctrl.companion_state.expanded = next_expanded;
                ctrl.companion_state.always_on_top = next_top;
            });
            create_companion_window_unlocked(state);
        }
        return;
    };

    // 1. 置顶状态更新
    win.set_always_on_top(if next_top { 1 } else { 0 });

    // 2. 计算展开/收起后的屏幕坐标（以右下角为锚点向左上展开/向右下收起，并夹紧到屏幕工作区）
    let cur = win.bounds_in_screen();
    let wa = work_area_for_window(Some(&win));
    let expanded_w = state.config.panel_width.clamp(360, 560);
    let expanded_h = EXPANDED_HEIGHT.min((wa.height - 40).max(460));

    let next_bounds = if next_expanded != prev.expanded {
        let anchor_right = cur.x + cur.width;
        let anchor_bottom = cur.y + cur.height;
        let (target_w, target_h) = if next_expanded {
            (expanded_w, expanded_h)
        } else {
            (AVATAR_SIZE, AVATAR_SIZE)
        };
        clamp_bounds_to_work_area(
            Rect {
                x: anchor_right - target_w,
                y: anchor_bottom - target_h,
                width: target_w,
                height: target_h,
            },
            wa,
        )
    } else {
        cur
    };

    if next_expanded != prev.expanded {
        win.set_bounds(Some(&next_bounds));
    }

    // 3. 可见性与后台节流
    if next_visible {
        win.show();
        if let Some(pb) = panel_browser.as_ref() {
            if let Some(host) = pb.host() {
                host.was_hidden(0);
            }
        }
        if next_expanded {
            win.activate();
        }
    } else {
        win.hide();
        if let Some(pb) = panel_browser.as_ref() {
            if let Some(host) = pb.host() {
                host.was_hidden(1);
            }
        }
    }

    let final_bounds = win.bounds_in_screen();
    let updated = CompanionState {
        visible: next_visible,
        expanded: next_expanded,
        always_on_top: next_top,
        x: final_bounds.x,
        y: final_bounds.y,
        width: final_bounds.width,
        height: final_bounds.height,
    };

    with_ui_controller(|ctrl| {
        ctrl.companion_state = updated.clone();
    });
    state.update_companion(updated);

    // 兼容同步 layout 状态字段
    state.update_layout(LayoutState {
        mode: if next_expanded {
            LayoutMode::Split
        } else {
            LayoutMode::MainOnly
        },
        panel_width: expanded_w,
        panel_created: true,
    });
}

fn move_companion_unlocked(x: i32, y: i32) {
    let win = with_ui_controller_ret(|ctrl| ctrl.companion_window.clone()).flatten();
    let Some(win) = win else {
        return;
    };
    let pos = Point { x, y };
    win.set_position(Some(&pos));
    with_ui_controller(|ctrl| {
        ctrl.companion_state.x = x;
        ctrl.companion_state.y = y;
        if let Ok(mut guard) = ctrl.state.companion.write() {
            guard.x = x;
            guard.y = y;
        }
    });
}

/// 确保主窗口处于可见、未最小化且未休眠状态；若独立伙伴浮窗处于置顶态则保持其位于最前层。
fn ensure_main_window_visible_unlocked(activate_main: bool) {
    let snapshot = with_ui_controller_ret(|ctrl| {
        (
            ctrl.main_window.clone(),
            ctrl.main_browser.clone(),
            ctrl.companion_window.clone(),
            ctrl.companion_state.clone(),
        )
    });

    let Some((main_win, main_browser, companion_win, comp_state)) = snapshot else {
        return;
    };

    if let Some(mw) = main_win.as_ref() {
        let was_minimized = mw.is_minimized() != 0;
        if was_minimized {
            mw.restore();
            mw.show();
        }
        if activate_main || was_minimized {
            mw.show();
            mw.bring_to_top();
            if activate_main {
                mw.activate();
            }
        }
    }

    if let Some(mb) = main_browser.as_ref() {
        if let Some(host) = mb.host() {
            host.was_hidden(0);
        }
    }

    // 恢复主窗口后，如伙伴浮窗处于置顶显示状态，确保其依然悬浮于最前
    if comp_state.visible && comp_state.always_on_top {
        if let Some(cw) = companion_win.as_ref() {
            cw.show();
            cw.bring_to_top();
        }
    }
}

fn handle_command_unlocked(cmd: UiCommand) {
    match cmd {
        UiCommand::Navigate(url) => {
            ensure_main_window_visible_unlocked(false);
            let browser = with_ui_controller_ret(|ctrl| ctrl.main_browser.clone()).flatten();
            if let Some(browser) = browser {
                if let Some(frame) = browser.main_frame() {
                    let cef_url = CefString::from(url.as_str());
                    frame.load_url(Some(&cef_url));
                }
            }
        }
        UiCommand::Reload => {
            ensure_main_window_visible_unlocked(false);
            let browser = with_ui_controller_ret(|ctrl| ctrl.main_browser.clone()).flatten();
            if let Some(browser) = browser {
                browser.reload();
            }
        }
        UiCommand::GoBack => {
            ensure_main_window_visible_unlocked(false);
            let browser = with_ui_controller_ret(|ctrl| ctrl.main_browser.clone()).flatten();
            if let Some(browser) = browser {
                if browser.can_go_back() != 0 {
                    browser.go_back();
                }
            }
        }
        UiCommand::GoForward => {
            ensure_main_window_visible_unlocked(false);
            let browser = with_ui_controller_ret(|ctrl| ctrl.main_browser.clone()).flatten();
            if let Some(browser) = browser {
                if browser.can_go_forward() != 0 {
                    browser.go_forward();
                }
            }
        }
        UiCommand::RestoreMainWindow => {
            ensure_main_window_visible_unlocked(true);
        }
        UiCommand::OpenMainDevTools => {
            ensure_main_window_visible_unlocked(false);
            let browser = with_ui_controller_ret(|ctrl| ctrl.main_browser.clone()).flatten();
            if let Some(browser) = browser {
                open_devtools_for(&browser);
            }
        }
        UiCommand::OpenPanelDevTools => {
            let browser = with_ui_controller_ret(|ctrl| ctrl.panel_browser.clone()).flatten();
            if let Some(browser) = browser {
                open_devtools_for(&browser);
            }
        }
        UiCommand::SetLayout { mode } => {
            if let Some(m) = mode {
                match m {
                    LayoutMode::MainOnly => {
                        apply_companion_state_unlocked(Some(true), Some(false), None);
                        ensure_main_window_visible_unlocked(true);
                    }
                    LayoutMode::Split | LayoutMode::PanelOnly => {
                        ensure_main_window_visible_unlocked(false);
                        apply_companion_state_unlocked(Some(true), Some(true), None);
                    }
                }
            }
        }
        UiCommand::ToggleCompanionExpanded => {
            let cur_expanded =
                with_ui_controller_ret(|ctrl| ctrl.companion_state.expanded).unwrap_or(false);
            apply_companion_state_unlocked(Some(true), Some(!cur_expanded), None);
        }
        UiCommand::SetCompanion {
            visible,
            expanded,
            always_on_top,
        } => {
            apply_companion_state_unlocked(visible, expanded, always_on_top);
        }
        UiCommand::MoveCompanion { x, y } => {
            move_companion_unlocked(x, y);
        }
        UiCommand::SendMainCdp { payload } => {
            let browser = with_ui_controller_ret(|ctrl| ctrl.main_browser.clone()).flatten();
            if let Some(browser) = browser {
                if let Some(host) = browser.host() {
                    let ok = host.send_dev_tools_message(Some(&payload));
                    if ok == 0 {
                        tracing::warn!(
                            "send_dev_tools_message returned 0 (browser may be closing)"
                        );
                    }
                }
            }
        }
    }
}

fn open_devtools_for(browser: &Browser) {
    if let Some(host) = browser.host() {
        let window_info = WindowInfo::default();
        let settings = BrowserSettings::default();
        let inspect_at = Point::default();
        host.show_dev_tools(Some(&window_info), None, Some(&settings), Some(&inspect_at));
    }
}

fn with_ui_controller<F: FnOnce(&mut WindowController)>(f: F) {
    let ctrl_rc = UI_CONTROLLER.with(|cell| cell.borrow().clone());
    if let Some(ctrl) = ctrl_rc {
        f(&mut ctrl.borrow_mut());
    }
}

fn with_ui_controller_ret<R, F: FnOnce(&mut WindowController) -> R>(f: F) -> Option<R> {
    let ctrl_rc = UI_CONTROLLER.with(|cell| cell.borrow().clone());
    ctrl_rc.map(|ctrl| f(&mut ctrl.borrow_mut()))
}

wrap_task! {
    struct UiCommandTask {
        cmd: RefCell<Option<UiCommand>>,
    }

    impl Task {
        fn execute(&self) {
            if let Some(cmd) = self.cmd.borrow_mut().take() {
                handle_command_unlocked(cmd);
            }
        }
    }
}

/// 在 `OnContextInitialized` 中调用：初始化 UI 控制器并创建主窗口 + 独立 2D 伙伴浮窗。
pub fn create_main_window(state: Arc<AppState>, tokio_handle: tokio::runtime::Handle) {
    let controller = StdRc::new(RefCell::new(WindowController::new(
        state.clone(),
        tokio_handle,
    )));
    UI_CONTROLLER.with(|cell| {
        *cell.borrow_mut() = Some(controller);
    });

    state.set_ui_dispatcher(Arc::new(|cmd: UiCommand| {
        if currently_on(ThreadId::UI) != 0 {
            handle_command_unlocked(cmd);
        } else {
            let mut task = UiCommandTask::new(RefCell::new(Some(cmd)));
            post_task(ThreadId::UI, Some(&mut task));
        }
    }));

    let mut win_delegate = MainWindowDelegate::new(state);
    window_create_top_level(Some(&mut win_delegate));
}

// ---------------------------------------------------------------------------
// 1. 主窗口委托（无顶部导航栏，100% 完整承载主页面）
// ---------------------------------------------------------------------------

wrap_window_delegate! {
    struct MainWindowDelegate {
        state: Arc<AppState>,
    }

    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            Size {
                width: self.state.config.window_width,
                height: self.state.config.window_height,
            }
        }

        fn minimum_size(&self, _view: Option<&mut View>) -> Size {
            Size {
                width: 640,
                height: 480,
            }
        }
    }

    impl PanelDelegate {}

    impl WindowDelegate {
        fn on_window_created(&self, window: Option<&mut Window>) {
            let Some(window) = window else {
                return;
            };

            let mut main_client = build_main_client(self.state.clone());
            let mut main_view_delegate = MainBrowserViewDelegate::new();
            let browser_settings = BrowserSettings::default();
            let target_url = CefString::from(self.state.resolved_target_url.as_str());

            let Some(main_view) = browser_view_create(
                Some(&mut main_client),
                Some(&target_url),
                Some(&browser_settings),
                None,
                None,
                Some(&mut main_view_delegate),
            ) else {
                tracing::error!("Failed to create main BrowserView");
                return;
            };

            with_ui_controller(|ctrl| {
                ctrl.main_window = Some(window.clone());
                ctrl.main_view = Some(main_view.clone());
            });

            let mut main_as_view = View::from(&main_view);
            window.add_child_view(Some(&mut main_as_view));
            let title = CefString::from(self.state.config.window_title.as_str());
            window.set_title(Some(&title));

            window.center_window(Some(&Size {
                width: self.state.config.window_width,
                height: self.state.config.window_height,
            }));
            window.show();
            main_view.request_focus();

            // 创建独立的默认置顶 2D 头像智能伙伴浮窗
            create_companion_window_unlocked(self.state.clone());
        }

        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            let companion_win = with_ui_controller_ret(|ctrl| {
                ctrl.shutting_down = true;
                ctrl.devtools_registration = None;
                ctrl.main_browser = None;
                ctrl.main_view = None;
                ctrl.main_window = None;
                ctrl.state.cdp.cancel_all("main window destroyed");
                ctrl.companion_window.clone()
            })
            .flatten();

            if let Some(cw) = companion_win {
                if cw.is_closed() == 0 {
                    cw.close();
                }
            }
            quit_message_loop();
        }

        fn can_close(&self, _window: Option<&mut Window>) -> ::std::os::raw::c_int {
            let browsers = with_ui_controller_ret(|ctrl| {
                ctrl.shutting_down = true;
                (ctrl.panel_browser.clone(), ctrl.main_browser.clone())
            });
            let mut allow_close = true;
            if let Some((panel_browser, main_browser)) = browsers {
                if let Some(browser) = panel_browser.as_ref() {
                    if let Some(host) = browser.host() {
                        if host.try_close_browser() == 0 {
                            allow_close = false;
                        }
                    }
                }
                if let Some(browser) = main_browser.as_ref() {
                    if let Some(host) = browser.host() {
                        if host.try_close_browser() == 0 {
                            allow_close = false;
                        }
                    }
                }
            }
            if allow_close { 1 } else { 0 }
        }

        fn with_standard_window_buttons(&self, _window: Option<&mut Window>) -> ::std::os::raw::c_int {
            1
        }

        fn can_resize(&self, _window: Option<&mut Window>) -> ::std::os::raw::c_int {
            1
        }

        fn can_maximize(&self, _window: Option<&mut Window>) -> ::std::os::raw::c_int {
            1
        }

        fn can_minimize(&self, _window: Option<&mut Window>) -> ::std::os::raw::c_int {
            1
        }

        fn window_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::ALLOY
        }
    }
}

// ---------------------------------------------------------------------------
// 2. 独立智能伙伴浮窗委托（无边框、默认置顶、2D 头像 ↔ 对话框原地切换）
// ---------------------------------------------------------------------------

wrap_window_delegate! {
    struct CompanionWindowDelegate {
        state: Arc<AppState>,
    }

    impl ViewDelegate {}

    impl PanelDelegate {}

    impl WindowDelegate {
        fn initial_bounds(&self, _window: Option<&mut Window>) -> Rect {
            compute_initial_companion_bounds(&self.state)
        }

        fn on_window_created(&self, window: Option<&mut Window>) {
            let Some(window) = window else {
                return;
            };

            // 透明底色 + 无边框，让 2D 头像与圆角对话框浮于桌面之上
            window.set_background_color(0x0000_0000);

            let mut panel_client = build_panel_client(self.state.clone());
            let mut panel_delegate = PanelBrowserViewDelegate::new();
            let browser_settings = BrowserSettings {
                background_color: 0x0000_0000,
                ..Default::default()
            };
            let panel_url = CefString::from(self.state.resolved_panel_url.as_str());

            let Some(panel_view) = browser_view_create(
                Some(&mut panel_client),
                Some(&panel_url),
                Some(&browser_settings),
                None,
                None,
                Some(&mut panel_delegate),
            ) else {
                tracing::error!("Failed to create companion panel BrowserView");
                return;
            };

            with_ui_controller(|ctrl| {
                ctrl.companion_window = Some(window.clone());
                ctrl.panel_view = Some(panel_view.clone());
            });

            let mut view = View::from(&panel_view);
            window.add_child_view(Some(&mut view));

            let comp_cfg = self
                .state
                .companion
                .read()
                .expect("companion lock poisoned")
                .clone();

            window.set_always_on_top(if comp_cfg.always_on_top { 1 } else { 0 });

            let init_bounds = compute_initial_companion_bounds(&self.state);
            window.set_bounds(Some(&init_bounds));

            if comp_cfg.visible {
                window.show();
            }

            let actual = window.bounds_in_screen();
            let updated = CompanionState {
                visible: comp_cfg.visible,
                expanded: comp_cfg.expanded,
                always_on_top: comp_cfg.always_on_top,
                x: actual.x,
                y: actual.y,
                width: actual.width,
                height: actual.height,
            };
            with_ui_controller(|ctrl| {
                ctrl.companion_state = updated.clone();
            });
            self.state.update_companion(updated);

            tracing::info!(
                "Created floating 2D AI companion window at ({}, {}) {}x{} always_on_top={}",
                actual.x,
                actual.y,
                actual.width,
                actual.height,
                comp_cfg.always_on_top
            );
        }

        fn on_window_bounds_changed(&self, _window: Option<&mut Window>, new_bounds: Option<&Rect>) {
            let Some(b) = new_bounds else {
                return;
            };
            with_ui_controller(|ctrl| {
                ctrl.companion_state.x = b.x;
                ctrl.companion_state.y = b.y;
                ctrl.companion_state.width = b.width;
                ctrl.companion_state.height = b.height;
                if let Ok(mut guard) = ctrl.state.companion.write() {
                    guard.x = b.x;
                    guard.y = b.y;
                    guard.width = b.width;
                    guard.height = b.height;
                }
            });
        }

        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            with_ui_controller(|ctrl| {
                ctrl.panel_browser = None;
                ctrl.panel_view = None;
                ctrl.companion_window = None;
            });
        }

        fn can_close(&self, window: Option<&mut Window>) -> ::std::os::raw::c_int {
            let shutting_down =
                with_ui_controller_ret(|ctrl| ctrl.shutting_down).unwrap_or(true);
            if !shutting_down {
                // 非主窗口退出时，尝试关闭伙伴浮窗改为隐藏保活，随时可按快捷键唤出
                if let Some(w) = window {
                    w.hide();
                }
                with_ui_controller(|ctrl| {
                    ctrl.companion_state.visible = false;
                    let snapshot = ctrl.companion_state.clone();
                    ctrl.state.update_companion(snapshot);
                });
                return 0;
            }
            if let Some(pb) = with_ui_controller_ret(|c| c.panel_browser.clone()).flatten() {
                if let Some(host) = pb.host() {
                    return host.try_close_browser();
                }
            }
            1
        }

        fn is_frameless(&self, _window: Option<&mut Window>) -> ::std::os::raw::c_int {
            1
        }

        fn accepts_first_mouse(&self, _window: Option<&mut Window>) -> State {
            // macOS 下允许未聚焦浮窗响应第一次点击，避免单击 2D 头像被系统吞掉
            State::ENABLED
        }

        fn with_standard_window_buttons(&self, _window: Option<&mut Window>) -> ::std::os::raw::c_int {
            0
        }

        fn can_resize(&self, _window: Option<&mut Window>) -> ::std::os::raw::c_int {
            0
        }

        fn can_maximize(&self, _window: Option<&mut Window>) -> ::std::os::raw::c_int {
            0
        }

        fn can_minimize(&self, _window: Option<&mut Window>) -> ::std::os::raw::c_int {
            0
        }

        fn window_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::ALLOY
        }
    }
}

// ---------------------------------------------------------------------------
// 3. 弹出窗口（DevTools 等）委托
// ---------------------------------------------------------------------------

wrap_window_delegate! {
    struct PopupWindowDelegate {
        popup_view: BrowserView,
    }

    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            Size {
                width: 1100,
                height: 760,
            }
        }
    }

    impl PanelDelegate {}

    impl WindowDelegate {
        fn on_window_created(&self, window: Option<&mut Window>) {
            let Some(window) = window else {
                return;
            };
            let mut view = View::from(&self.popup_view);
            window.add_child_view(Some(&mut view));
            window.show();
        }

        fn can_close(&self, _window: Option<&mut Window>) -> ::std::os::raw::c_int {
            if let Some(browser) = self.popup_view.browser() {
                if let Some(host) = browser.host() {
                    return host.try_close_browser();
                }
            }
            1
        }

        fn with_standard_window_buttons(&self, _window: Option<&mut Window>) -> ::std::os::raw::c_int {
            1
        }

        fn can_resize(&self, _window: Option<&mut Window>) -> ::std::os::raw::c_int {
            1
        }

        fn can_maximize(&self, _window: Option<&mut Window>) -> ::std::os::raw::c_int {
            1
        }

        fn can_minimize(&self, _window: Option<&mut Window>) -> ::std::os::raw::c_int {
            1
        }

        fn window_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::ALLOY
        }
    }
}

wrap_browser_view_delegate! {
    struct MainBrowserViewDelegate {}

    impl ViewDelegate {}

    impl BrowserViewDelegate {
        fn on_popup_browser_view_created(
            &self,
            _browser_view: Option<&mut BrowserView>,
            popup_browser_view: Option<&mut BrowserView>,
            _is_devtools: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            if let Some(popup) = popup_browser_view {
                let mut delegate = PopupWindowDelegate::new(popup.clone());
                window_create_top_level(Some(&mut delegate));
                return 1;
            }
            0
        }

        fn browser_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::ALLOY
        }
    }
}

wrap_browser_view_delegate! {
    struct PanelBrowserViewDelegate {}

    impl ViewDelegate {}

    impl BrowserViewDelegate {
        fn on_popup_browser_view_created(
            &self,
            _browser_view: Option<&mut BrowserView>,
            popup_browser_view: Option<&mut BrowserView>,
            _is_devtools: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            if let Some(popup) = popup_browser_view {
                let mut delegate = PopupWindowDelegate::new(popup.clone());
                window_create_top_level(Some(&mut delegate));
                return 1;
            }
            0
        }

        fn browser_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::ALLOY
        }
    }
}

// ---------------------------------------------------------------------------
// 主网页 Client（含 DevToolsMessageObserver 驱动 WebMCP）
// ---------------------------------------------------------------------------

wrap_dev_tools_message_observer! {
    struct MainDevToolsObserver {
        state: Arc<AppState>,
    }

    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(
            &self,
            _browser: Option<&mut Browser>,
            message_id: ::std::os::raw::c_int,
            success: ::std::os::raw::c_int,
            result: Option<&[u8]>,
        ) {
            self.state
                .cdp
                .resolve_method_result(message_id, success != 0, result);
        }

        fn on_dev_tools_event(
            &self,
            _browser: Option<&mut Browser>,
            method: Option<&CefString>,
            params: Option<&[u8]>,
        ) {
            if let Some(method) = method {
                let method_str = method.to_string();
                self.state.cdp.handle_event(&self.state, &method_str, params);
            }
        }

        fn on_dev_tools_agent_detached(&self, _browser: Option<&mut Browser>) {
            self.state.cdp.cancel_all("devtools agent detached");
        }
    }
}

wrap_life_span_handler! {
    struct MainLifeSpanHandler {
        state: Arc<AppState>,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else {
                return;
            };
            let browser_cloned = browser.clone();
            let mut observer = MainDevToolsObserver::new(self.state.clone());
            let registration = browser
                .host()
                .and_then(|host| host.add_dev_tools_message_observer(Some(&mut observer)));

            with_ui_controller(|ctrl| {
                ctrl.main_browser = Some(browser_cloned);
                ctrl.devtools_registration = registration;
            });
        }

        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            with_ui_controller(|ctrl| {
                ctrl.devtools_registration = None;
                ctrl.main_browser = None;
            });
        }
    }
}

wrap_display_handler! {
    struct MainDisplayHandler {
        state: Arc<AppState>,
    }

    impl DisplayHandler {
        fn on_address_change(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            if frame.map(|f| f.is_main() != 0).unwrap_or(false) {
                if let Some(url) = url {
                    let u = url.to_string();
                    self.state.update_page(|p| p.url = u);
                }
            }
        }

        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            if let Some(title) = title {
                let t = title.to_string();
                self.state.update_page(|p| p.title = t.clone());
                let win = with_ui_controller_ret(|ctrl| ctrl.main_window.clone()).flatten();
                if let Some(win) = win {
                    let win_title = CefString::from(format!("{} — WebMCP", t).as_str());
                    win.set_title(Some(&win_title));
                }
            }
        }
    }
}

wrap_load_handler! {
    struct MainLoadHandler {
        state: Arc<AppState>,
    }

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            _browser: Option<&mut Browser>,
            is_loading: ::std::os::raw::c_int,
            _can_go_back: ::std::os::raw::c_int,
            _can_go_forward: ::std::os::raw::c_int,
        ) {
            self.state.update_page(|p| p.is_loading = is_loading != 0);
        }

        fn on_load_end(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _http_status_code: ::std::os::raw::c_int,
        ) {
            if !frame.map(|f| f.is_main() != 0).unwrap_or(false) {
                return;
            }
            let state = self.state.clone();
            let handle = with_ui_controller_ret(|ctrl| ctrl.tokio_handle.clone());
            if let Some(handle) = handle {
                handle.spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                    CdpManager::sync_after_navigation(state).await;
                });
            }
        }
    }
}

wrap_keyboard_handler! {
    struct SharedKeyboardHandler {
        state: Arc<AppState>,
    }

    impl KeyboardHandler {
        #[cfg(target_os = "macos")]
        fn on_pre_key_event(
            &self,
            _browser: Option<&mut Browser>,
            event: Option<&KeyEvent>,
            _os_event: *mut u8,
            _is_keyboard_shortcut: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            let Some(ev) = event else {
                return 0;
            };
            if ev.type_ != KeyEventType::RAWKEYDOWN {
                return 0;
            }
            if handle_global_shortcut(&self.state, ev) {
                1
            } else {
                0
            }
        }

        #[cfg(target_os = "windows")]
        fn on_pre_key_event(
            &self,
            _browser: Option<&mut Browser>,
            event: Option<&KeyEvent>,
            _os_event: Option<&mut cef::MSG>,
            _is_keyboard_shortcut: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            let Some(ev) = event else {
                return 0;
            };
            if ev.type_ != KeyEventType::RAWKEYDOWN {
                return 0;
            }
            if handle_global_shortcut(&self.state, ev) {
                1
            } else {
                0
            }
        }
    }
}

fn handle_global_shortcut(state: &AppState, ev: &KeyEvent) -> bool {
    let modifiers = ev.modifiers;
    let shift = (modifiers & (cef_event_flags_t::EVENTFLAG_SHIFT_DOWN.0 as u32)) != 0;
    let alt = (modifiers & (cef_event_flags_t::EVENTFLAG_ALT_DOWN.0 as u32)) != 0;
    #[cfg(target_os = "macos")]
    let primary = (modifiers & (cef_event_flags_t::EVENTFLAG_COMMAND_DOWN.0 as u32)) != 0;
    #[cfg(not(target_os = "macos"))]
    let primary = (modifiers & (cef_event_flags_t::EVENTFLAG_CONTROL_DOWN.0 as u32)) != 0;

    let vk = ev.windows_key_code;

    // F5 或 Cmd/Ctrl + R: 刷新主网页
    if vk == 0x74 || (primary && !shift && !alt && vk == 'R' as i32) {
        state.dispatch_ui(UiCommand::Reload);
        return true;
    }

    // F12 或 Cmd+Opt+I: 打开主网页 DevTools
    if vk == 0x7B || (primary && alt && !shift && vk == 'I' as i32) {
        state.dispatch_ui(UiCommand::OpenMainDevTools);
        return true;
    }

    // Cmd/Ctrl + Shift + I: 打开独立 AI 伙伴浮窗 DevTools
    if primary && shift && !alt && vk == 'I' as i32 {
        state.dispatch_ui(UiCommand::OpenPanelDevTools);
        return true;
    }

    // Cmd/Ctrl + \ 或 Cmd/Ctrl + Shift + A: 展开/收起 AI 伙伴浮窗（2D 头像 ↔ 对话框）
    if (primary && !shift && !alt && vk == 0xDC)
        || (primary && shift && !alt && vk == 'A' as i32)
    {
        state.dispatch_ui(UiCommand::ToggleCompanionExpanded);
        return true;
    }

    // Cmd/Ctrl + 1: 缩回 2D 头像并恢复/聚焦主窗口
    if primary && !shift && !alt && vk == '1' as i32 {
        state.dispatch_ui(UiCommand::SetLayout {
            mode: Some(LayoutMode::MainOnly),
        });
        return true;
    }

    // Cmd/Ctrl + 2: 展开 AI 伙伴对话框并聚焦
    if primary && !shift && !alt && vk == '2' as i32 {
        state.dispatch_ui(UiCommand::SetCompanion {
            visible: Some(true),
            expanded: Some(true),
            always_on_top: None,
        });
        return true;
    }

    false
}

wrap_client! {
    struct MainClient {
        life_span: LifeSpanHandler,
        display: DisplayHandler,
        load: LoadHandler,
        keyboard: KeyboardHandler,
    }

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.life_span.clone())
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(self.display.clone())
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(self.load.clone())
        }

        fn keyboard_handler(&self) -> Option<KeyboardHandler> {
            Some(self.keyboard.clone())
        }
    }
}

fn build_main_client(state: Arc<AppState>) -> Client {
    MainClient::new(
        MainLifeSpanHandler::new(state.clone()),
        MainDisplayHandler::new(state.clone()),
        MainLoadHandler::new(state.clone()),
        SharedKeyboardHandler::new(state),
    )
}

// ---------------------------------------------------------------------------
// 独立 AI 伙伴浮窗 Client（自动注入 window.__WEBMCP_HOST__）
// ---------------------------------------------------------------------------

wrap_life_span_handler! {
    struct PanelLifeSpanHandler {
        state: Arc<AppState>,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else {
                return;
            };
            if let Some(host) = browser.host() {
                let script = self.state.build_panel_bootstrap_script();
                if let Ok(payload) = serde_json::to_vec(&serde_json::json!({
                    "id": 1,
                    "method": "Page.addScriptToEvaluateOnNewDocument",
                    "params": { "source": script }
                })) {
                    host.send_dev_tools_message(Some(&payload));
                }
            }
            let browser_cloned = browser.clone();
            with_ui_controller(|ctrl| {
                ctrl.panel_browser = Some(browser_cloned);
            });
        }

        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            with_ui_controller(|ctrl| {
                ctrl.panel_browser = None;
            });
        }
    }
}

wrap_load_handler! {
    struct PanelLoadHandler {
        state: Arc<AppState>,
    }

    impl LoadHandler {
        fn on_load_end(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _http_status_code: ::std::os::raw::c_int,
        ) {
            if let Some(frame) = frame {
                if frame.is_main() != 0 {
                    let script = self.state.build_panel_bootstrap_script();
                    let code = CefString::from(script.as_str());
                    let url = CefString::from("webmcp://host-bootstrap");
                    frame.execute_java_script(Some(&code), Some(&url), 0);
                }
            }
        }
    }
}

wrap_client! {
    struct PanelClient {
        life_span: LifeSpanHandler,
        load: LoadHandler,
        keyboard: KeyboardHandler,
    }

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.life_span.clone())
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(self.load.clone())
        }

        fn keyboard_handler(&self) -> Option<KeyboardHandler> {
            Some(self.keyboard.clone())
        }
    }
}

fn build_panel_client(state: Arc<AppState>) -> Client {
    PanelClient::new(
        PanelLifeSpanHandler::new(state.clone()),
        PanelLoadHandler::new(state.clone()),
        SharedKeyboardHandler::new(state),
    )
}
