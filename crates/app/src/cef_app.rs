use crate::state::AppState;
use crate::window;
use cef::*;
use std::sync::Arc;

wrap_browser_process_handler! {
    pub struct WebMcpBrowserProcessHandler {
        state: Arc<AppState>,
        tokio_handle: tokio::runtime::Handle,
    }

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            window::create_main_window(self.state.clone(), self.tokio_handle.clone());
        }

        fn on_already_running_app_relaunch(
            &self,
            _command_line: Option<&mut CommandLine>,
            _current_directory: Option<&CefString>,
        ) -> ::std::os::raw::c_int {
            self.state.dispatch_ui(crate::state::UiCommand::RestoreMainWindow);
            1
        }
    }
}

wrap_app! {
    pub struct WebMcpCefApp {
        state: Arc<AppState>,
        tokio_handle: tokio::runtime::Handle,
    }

    impl App {
        fn on_before_command_line_processing(
            &self,
            _process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            let Some(cmd) = command_line else {
                return;
            };

            // 合并注入 enable-features（避免重复添加覆盖既有特性）
            let feat_key = CefString::from("enable-features");
            let existing = if cmd.has_switch(Some(&feat_key)) != 0 {
                let raw = cmd.switch_value(Some(&feat_key));
                Some(CefString::from(&raw).to_string())
            } else {
                None
            };
            let merged = self
                .state
                .config
                .resolved_chromium_features(existing.as_deref());
            if !merged.is_empty() {
                let val = CefString::from(merged.as_str());
                cmd.append_switch_with_value(Some(&feat_key), Some(&val));
            }

            if self.state.config.enable_webmcp {
                let exp_flag = CefString::from("enable-experimental-web-platform-features");
                cmd.append_switch(Some(&exp_flag));

                // 显式开启 Blink RuntimeEnabledFeature: WebMCP（兼容 Chromium 158+）
                let blink_key = CefString::from("enable-blink-features");
                let existing_blink = if cmd.has_switch(Some(&blink_key)) != 0 {
                    let raw = cmd.switch_value(Some(&blink_key));
                    Some(CefString::from(&raw).to_string())
                } else {
                    None
                };
                let blink_val = match existing_blink {
                    Some(prev) if !prev.trim().is_empty() && !prev.split(',').any(|s| s.trim() == "WebMCP") => {
                        format!("{prev},WebMCP")
                    }
                    Some(prev) if !prev.trim().is_empty() => prev,
                    _ => "WebMCP".to_string(),
                };
                let blink_cef = CefString::from(blink_val.as_str());
                cmd.append_switch_with_value(Some(&blink_key), Some(&blink_cef));
            }

            let gpu_flag = CefString::from("ignore-gpu-blocklist");
            cmd.append_switch(Some(&gpu_flag));

            // 防止主窗口最小化或被遮挡时 Chromium 冻结/节流 JS 定时器和渲染，保证后台 WebMCP 工具可正常执行
            for bg_flag in [
                "disable-background-timer-throttling",
                "disable-backgrounding-occluded-windows",
                "disable-renderer-backgrounding",
            ] {
                let sw = CefString::from(bg_flag);
                cmd.append_switch(Some(&sw));
            }

            // macOS 下避免触发 Keychain 弹窗阻塞 MVP 启动
            #[cfg(target_os = "macos")]
            {
                let mock_keychain = CefString::from("use-mock-keychain");
                cmd.append_switch(Some(&mock_keychain));
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(WebMcpBrowserProcessHandler::new(
                self.state.clone(),
                self.tokio_handle.clone(),
            ))
        }
    }
}
