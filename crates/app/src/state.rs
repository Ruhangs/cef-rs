use crate::cdp_webmcp::CdpManager;
use crate::config::{AppConfig, LayoutMode};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, RwLock};
use tokio::sync::broadcast;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageInfo {
    pub url: String,
    pub title: String,
    pub is_loading: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutState {
    pub mode: LayoutMode,
    pub panel_width: i32,
    pub panel_created: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebMcpTool {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub input_schema: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_id: Option<String>,
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WebMcpProbeStatus {
    pub enabled_by_flag: bool,
    pub cdp_domain_supported: bool,
    pub js_api_namespace: Option<String>,
    pub user_agent: String,
    pub tools_source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionState {
    pub visible: bool,
    pub expanded: bool,
    pub always_on_top: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Default for CompanionState {
    fn default() -> Self {
        Self {
            visible: true,
            expanded: false,
            always_on_top: true,
            x: 0,
            y: 0,
            width: 88,
            height: 88,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum BridgeEvent {
    PageChanged(PageInfo),
    ToolsChanged {
        tools: Vec<WebMcpTool>,
        source: String,
    },
    LayoutChanged(LayoutState),
    CompanionChanged(CompanionState),
    StatusChanged(WebMcpProbeStatus),
}

#[derive(Debug, Clone)]
pub enum UiCommand {
    Navigate(String),
    Reload,
    GoBack,
    GoForward,
    RestoreMainWindow,
    OpenMainDevTools,
    OpenPanelDevTools,
    SetLayout {
        mode: Option<LayoutMode>,
    },
    SetCompanion {
        visible: Option<bool>,
        expanded: Option<bool>,
        always_on_top: Option<bool>,
    },
    ToggleCompanionExpanded,
    MoveCompanion {
        x: i32,
        y: i32,
    },
    SendMainCdp {
        payload: Vec<u8>,
    },
}

pub type UiDispatcher = Arc<dyn Fn(UiCommand) + Send + Sync>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DemoTodo {
    pub id: u64,
    pub title: String,
    pub priority: String,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DemoReportJob {
    pub job_id: String,
    pub status: String,
    pub progress: u8,
    pub stage: String,
    pub summary: Option<serde_json::Value>,
}

pub struct DemoBackendStore {
    pub next_todo_id: u64,
    pub todos: Vec<DemoTodo>,
    pub jobs: std::collections::HashMap<String, DemoReportJob>,
}

impl Default for DemoBackendStore {
    fn default() -> Self {
        Self {
            next_todo_id: 3,
            todos: vec![
                DemoTodo {
                    id: 1,
                    title: "验证 Chromium 158 原生 WebMCP 能力".to_string(),
                    priority: "high".to_string(),
                    done: false,
                },
                DemoTodo {
                    id: 2,
                    title: "体验真实异步接口 + 虚拟光标分步点击".to_string(),
                    priority: "medium".to_string(),
                    done: false,
                },
            ],
            jobs: std::collections::HashMap::new(),
        }
    }
}

pub struct AppState {
    pub config: AppConfig,
    pub bridge_port: u16,
    pub bridge_token: String,
    pub resolved_target_url: String,
    pub resolved_panel_url: String,
    pub page: RwLock<PageInfo>,
    pub layout: RwLock<LayoutState>,
    pub companion: RwLock<CompanionState>,
    pub tools: RwLock<Vec<WebMcpTool>>,
    pub webmcp_status: RwLock<WebMcpProbeStatus>,
    pub demo_store: RwLock<DemoBackendStore>,
    pub events_tx: broadcast::Sender<BridgeEvent>,
    pub cdp: Arc<CdpManager>,
    ui_dispatcher: RwLock<Option<UiDispatcher>>,
}

impl AppState {
    pub fn new(config: AppConfig, bridge_port: u16, bridge_token: String) -> Arc<Self> {
        let base_url = format!("http://127.0.0.1:{bridge_port}");
        let resolved_target_url = config
            .target_url
            .clone()
            .unwrap_or_else(|| format!("{base_url}/demo/index.html"));
        let resolved_panel_url = config
            .panel_url
            .clone()
            .unwrap_or_else(|| format!("{base_url}/panel/index.html"));

        let initial_page = PageInfo {
            url: resolved_target_url.clone(),
            title: config.window_title.clone(),
            is_loading: true,
        };
        let initial_layout = LayoutState {
            mode: config.layout_mode,
            panel_width: config.panel_width,
            panel_created: config.layout_mode != LayoutMode::MainOnly || !config.lazy_panel,
        };
        let initial_status = WebMcpProbeStatus {
            enabled_by_flag: config.enable_webmcp,
            cdp_domain_supported: false,
            js_api_namespace: None,
            user_agent: String::new(),
            tools_source: "pending".to_string(),
        };

        let initial_companion = CompanionState {
            visible: true,
            // 若显式传 --layout=split 或 panel-only，默认直接展开伙伴对话窗；默认 main-only 下以 2D 头像形态悬浮
            expanded: config.layout_mode != LayoutMode::MainOnly,
            always_on_top: true,
            x: 0,
            y: 0,
            width: if config.layout_mode != LayoutMode::MainOnly {
                config.panel_width
            } else {
                88
            },
            height: if config.layout_mode != LayoutMode::MainOnly {
                680
            } else {
                88
            },
        };

        let (events_tx, _) = broadcast::channel(128);
        let cdp = Arc::new(CdpManager::new());

        Arc::new(Self {
            config,
            bridge_port,
            bridge_token,
            resolved_target_url,
            resolved_panel_url,
            page: RwLock::new(initial_page),
            layout: RwLock::new(initial_layout),
            companion: RwLock::new(initial_companion),
            tools: RwLock::new(Vec::new()),
            webmcp_status: RwLock::new(initial_status),
            demo_store: RwLock::new(DemoBackendStore::default()),
            events_tx,
            cdp,
            ui_dispatcher: RwLock::new(None),
        })
    }

    pub fn bridge_base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.bridge_port)
    }

    pub fn bridge_ws_url(&self) -> String {
        format!("ws://127.0.0.1:{}/api/events", self.bridge_port)
    }

    pub fn set_ui_dispatcher(&self, dispatcher: UiDispatcher) {
        if let Ok(mut guard) = self.ui_dispatcher.write() {
            *guard = Some(dispatcher);
        }
    }

    pub fn dispatch_ui(&self, cmd: UiCommand) -> bool {
        if let Ok(guard) = self.ui_dispatcher.read() {
            if let Some(dispatcher) = guard.as_ref() {
                dispatcher(cmd);
                return true;
            }
        }
        false
    }

    pub fn update_page<F: FnOnce(&mut PageInfo)>(&self, updater: F) {
        let snapshot = {
            let mut guard = self.page.write().expect("page lock poisoned");
            updater(&mut guard);
            guard.clone()
        };
        let _ = self.events_tx.send(BridgeEvent::PageChanged(snapshot));
    }

    pub fn update_layout(&self, layout: LayoutState) {
        {
            let mut guard = self.layout.write().expect("layout lock poisoned");
            *guard = layout.clone();
        }
        let _ = self.events_tx.send(BridgeEvent::LayoutChanged(layout));
    }

    pub fn update_companion(&self, companion: CompanionState) {
        {
            let mut guard = self.companion.write().expect("companion lock poisoned");
            *guard = companion.clone();
        }
        let _ = self.events_tx.send(BridgeEvent::CompanionChanged(companion));
    }

    pub fn set_tools(&self, tools: Vec<WebMcpTool>, source: String) {
        {
            let mut guard = self.tools.write().expect("tools lock poisoned");
            *guard = tools.clone();
        }
        {
            let mut st = self.webmcp_status.write().expect("status lock poisoned");
            st.tools_source = source.clone();
        }
        let _ = self
            .events_tx
            .send(BridgeEvent::ToolsChanged { tools, source });
    }

    pub fn update_webmcp_status<F: FnOnce(&mut WebMcpProbeStatus)>(&self, updater: F) {
        let snapshot = {
            let mut guard = self.webmcp_status.write().expect("status lock poisoned");
            updater(&mut guard);
            guard.clone()
        };
        let _ = self.events_tx.send(BridgeEvent::StatusChanged(snapshot));
    }

    /// 构造注入到 AI 面板的 `window.__WEBMCP_HOST__` 初始化脚本。
    pub fn build_panel_bootstrap_script(&self) -> String {
        let host_json = serde_json::json!({
            "baseUrl": self.bridge_base_url(),
            "wsUrl": self.bridge_ws_url(),
            "token": self.bridge_token,
            "sdkUrl": format!("{}/sdk/panel-sdk.js", self.bridge_base_url()),
        });
        format!(
            r#"(function() {{
  try {{
    var cfg = Object.freeze({host_json});
    Object.defineProperty(window, '__WEBMCP_HOST__', {{
      value: cfg,
      writable: false,
      configurable: true
    }});
    window.dispatchEvent(new CustomEvent('webmcp-host-ready', {{ detail: cfg }}));
  }} catch (e) {{
    console.error('[WebMCP Host] bootstrap failed:', e);
  }}
}})();"#,
        )
    }
}
