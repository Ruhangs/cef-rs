use clap::{Parser, ValueEnum};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 窗口布局模式：支持全屏主界面（默认）、水平双栏与全屏 AI 面板三种热切换模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum, Default)]
#[serde(rename_all = "snake_case")]
pub enum LayoutMode {
    /// 选项卡 1：主界面全屏（默认启动模式）
    #[default]
    MainOnly,
    /// 水平双栏：左侧主界面 + 右侧 AI 面板
    Split,
    /// 选项卡 2：AI 面板全屏
    PanelOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileConfig {
    pub target_url: Option<String>,
    pub panel_url: Option<String>,
    pub window_title: Option<String>,
    pub window_width: Option<i32>,
    pub window_height: Option<i32>,
    pub layout_mode: Option<LayoutMode>,
    pub panel_width: Option<i32>,
    pub lazy_panel: Option<bool>,
    pub enable_web_mcp: Option<bool>,
    pub remote_debugging_port: Option<u16>,
    pub extra_chromium_features: Option<Vec<String>>,
    pub web_dir: Option<PathBuf>,
}

#[derive(Debug, Parser)]
#[command(name = "webmcp-browser", about = "Cross-platform Rust + CEF WebMCP Browser Shell")]
struct CliArgs {
    /// 指定主界面 URL（支持本地 Vite 或任意外部网站；缺省加载内置 WebMCP Demo 页）
    #[arg(long = "url")]
    target_url: Option<String>,

    /// 指定右侧/选项卡 2 的 AI 面板 URL（支持本地 Vite 或任意外部页面；缺省加载内置面板）
    #[arg(long = "panel-url")]
    panel_url: Option<String>,

    /// 窗口标题
    #[arg(long = "title")]
    window_title: Option<String>,

    /// 初始布局模式：main-only（默认） / split / panel-only
    #[arg(long = "layout", value_enum)]
    layout_mode: Option<LayoutMode>,

    /// Split 模式右侧面板宽度（px）
    #[arg(long = "panel-width")]
    panel_width: Option<i32>,

    /// 窗口初始宽度
    #[arg(long = "width")]
    window_width: Option<i32>,

    /// 窗口初始高度
    #[arg(long = "height")]
    window_height: Option<i32>,

    /// 禁用 AI 面板懒加载（启动时即创建第二个 BrowserView）
    #[arg(long = "no-lazy-panel")]
    no_lazy_panel: bool,

    /// 关闭 Chromium WebMCP 实验特性开关
    #[arg(long = "disable-webmcp")]
    disable_webmcp: bool,

    /// 可选对外开放的 CDP 远程调试端口（0 表示关闭，如 9222 可供 chrome-devtools-mcp 接入）
    #[arg(long = "cdp-port")]
    remote_debugging_port: Option<u16>,

    /// 指定配置文件路径（JSON）
    #[arg(long = "config")]
    config_path: Option<PathBuf>,

    /// 指定静态前端目录（含 demo-site / ai-panel / sdk）
    #[arg(long = "web-dir")]
    web_dir: Option<PathBuf>,

    /// 指定独立用户数据目录（支持多开隔离，缺省使用平台默认目录）
    #[arg(long = "user-data-dir")]
    user_data_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub target_url: Option<String>,
    pub panel_url: Option<String>,
    pub window_title: String,
    pub window_width: i32,
    pub window_height: i32,
    pub layout_mode: LayoutMode,
    pub panel_width: i32,
    pub lazy_panel: bool,
    pub enable_webmcp: bool,
    pub remote_debugging_port: u16,
    pub extra_chromium_features: Vec<String>,
    pub web_dir: PathBuf,
    pub user_data_dir: Option<PathBuf>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            target_url: None,
            panel_url: None,
            window_title: "WebMCP Browser".to_string(),
            window_width: 1440,
            window_height: 900,
            layout_mode: LayoutMode::MainOnly,
            panel_width: 420,
            lazy_panel: true,
            enable_webmcp: true,
            remote_debugging_port: 0,
            extra_chromium_features: Vec::new(),
            web_dir: resolve_default_web_dir(),
            user_data_dir: None,
        }
    }
}

impl AppConfig {
    /// 从当前进程命令行与可选配置文件加载应用配置。
    /// 自动过滤 macOS `-psn_*` 及未知 Chromium 内部参数，避免影响 CLI 解析。
    pub fn load_from_env() -> Self {
        let raw_args: Vec<String> = std::env::args().collect();
        Self::load_from_args(&raw_args)
    }

    pub fn load_from_args(raw_args: &[String]) -> Self {
        let filtered = filter_known_cli_args(raw_args);
        let cli = CliArgs::try_parse_from(filtered).unwrap_or_else(|err| {
            tracing::warn!("CLI parse warning (falling back to defaults): {err}");
            CliArgs::parse_from(["webmcp-browser"])
        });

        let mut cfg = Self::default();

        // 1. 若指定或同目录存在 config.json，先加载文件配置
        let config_file = cli.config_path.clone().or_else(discover_default_config_file);
        if let Some(path) = config_file {
            if let Ok(content) = std::fs::read_to_string(&path) {
                match serde_json::from_str::<FileConfig>(&content) {
                    Ok(fc) => cfg.apply_file_config(fc),
                    Err(e) => tracing::warn!("Failed to parse config {}: {e}", path.display()),
                }
            }
        }

        // 2. CLI 参数覆盖文件配置
        if let Some(v) = cli.target_url {
            cfg.target_url = Some(v);
        }
        if let Some(v) = cli.panel_url {
            cfg.panel_url = Some(v);
        }
        if let Some(v) = cli.window_title {
            cfg.window_title = v;
        }
        if let Some(v) = cli.layout_mode {
            cfg.layout_mode = v;
        }
        if let Some(v) = cli.panel_width {
            cfg.panel_width = v.clamp(240, 1200);
        }
        if let Some(v) = cli.window_width {
            cfg.window_width = v.max(640);
        }
        if let Some(v) = cli.window_height {
            cfg.window_height = v.max(480);
        }
        if cli.no_lazy_panel {
            cfg.lazy_panel = false;
        }
        if cli.disable_webmcp {
            cfg.enable_webmcp = false;
        }
        if let Some(v) = cli.remote_debugging_port {
            cfg.remote_debugging_port = v;
        }
        if let Some(v) = cli.web_dir {
            cfg.web_dir = v;
        }
        if let Some(v) = cli.user_data_dir {
            cfg.user_data_dir = Some(v);
        }

        cfg
    }

    fn apply_file_config(&mut self, fc: FileConfig) {
        if fc.target_url.is_some() {
            self.target_url = fc.target_url;
        }
        if fc.panel_url.is_some() {
            self.panel_url = fc.panel_url;
        }
        if let Some(v) = fc.window_title {
            self.window_title = v;
        }
        if let Some(v) = fc.window_width {
            self.window_width = v.max(640);
        }
        if let Some(v) = fc.window_height {
            self.window_height = v.max(480);
        }
        if let Some(v) = fc.layout_mode {
            self.layout_mode = v;
        }
        if let Some(v) = fc.panel_width {
            self.panel_width = v.clamp(240, 1200);
        }
        if let Some(v) = fc.lazy_panel {
            self.lazy_panel = v;
        }
        if let Some(v) = fc.enable_web_mcp {
            self.enable_webmcp = v;
        }
        if let Some(v) = fc.remote_debugging_port {
            self.remote_debugging_port = v;
        }
        if let Some(v) = fc.extra_chromium_features {
            self.extra_chromium_features = v;
        }
        if let Some(v) = fc.web_dir {
            self.web_dir = v;
        }
    }

    /// 计算最终的 Chromium `enable-features` 列表（去重合并）。
    pub fn resolved_chromium_features(&self, existing: Option<&str>) -> String {
        let mut features: Vec<String> = Vec::new();
        let mut push_unique = |item: &str| {
            let trimmed = item.trim();
            if !trimmed.is_empty() && !features.iter().any(|f| f == trimmed) {
                features.push(trimmed.to_string());
            }
        };

        if let Some(raw) = existing {
            for part in raw.split(',') {
                push_unique(part);
            }
        }

        if self.enable_webmcp {
            // 覆盖 Chromium 146–158+ 的 WebMCP 与 DevTools WebMCP 面板特性开关
            push_unique("WebMCP");
            push_unique("WebMCPTesting");
            push_unique("DevToolsWebMCPSupport");
        }

        for extra in &self.extra_chromium_features {
            push_unique(extra);
        }

        features.join(",")
    }

    /// 构造默认的用户数据缓存目录（macOS 与 Windows 各自遵循平台规范）。
    pub fn default_root_cache_dir(&self) -> PathBuf {
        if let Some(custom) = &self.user_data_dir {
            return custom.clone();
        }
        #[cfg(target_os = "macos")]
        {
            if let Ok(home) = std::env::var("HOME") {
                return PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("WebMCPBrowser")
                    .join("UserData");
            }
        }
        #[cfg(target_os = "windows")]
        {
            if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
                return PathBuf::from(local_app_data)
                    .join("WebMCPBrowser")
                    .join("UserData");
            }
        }
        std::env::temp_dir().join("WebMCPBrowser").join("UserData")
    }
}

/// 仅提取本应用声明的参数，忽略 CEF / Chromium 内部参数与 macOS `-psn_*`。
fn filter_known_cli_args(raw: &[String]) -> Vec<String> {
    const VALUE_FLAGS: &[&str] = &[
        "--url",
        "--panel-url",
        "--title",
        "--layout",
        "--panel-width",
        "--width",
        "--height",
        "--cdp-port",
        "--config",
        "--web-dir",
        "--user-data-dir",
    ];
    const BOOL_FLAGS: &[&str] = &["--no-lazy-panel", "--disable-webmcp"];

    let mut out = Vec::new();
    if let Some(first) = raw.first() {
        out.push(first.clone());
    } else {
        out.push("webmcp-browser".to_string());
        return out;
    }

    let mut i = 1;
    while i < raw.len() {
        let arg = &raw[i];
        if BOOL_FLAGS.contains(&arg.as_str()) {
            out.push(arg.clone());
            i += 1;
            continue;
        }
        if let Some((flag, _val)) = arg.split_once('=') {
            if VALUE_FLAGS.contains(&flag) {
                out.push(arg.clone());
            }
            i += 1;
            continue;
        }
        if VALUE_FLAGS.contains(&arg.as_str()) {
            out.push(arg.clone());
            if i + 1 < raw.len() {
                out.push(raw[i + 1].clone());
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    out
}

fn discover_default_config_file() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let beside_exe = dir.join("config.json");
            if beside_exe.exists() {
                return Some(beside_exe);
            }
            // macOS .app/Contents/MacOS -> .app/Contents/Resources/config.json
            let mac_res = dir.join("../Resources/config.json");
            if mac_res.exists() {
                return Some(mac_res);
            }
        }
    }
    let cwd = Path::new("config.json");
    if cwd.exists() {
        return Some(cwd.to_path_buf());
    }
    None
}

fn resolve_default_web_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidates = [
                dir.join("web"),
                dir.join("../Resources/web"),
                dir.join("../../web"),
                dir.join("../../../web"),
            ];
            for candidate in candidates {
                if candidate.join("ai-panel").exists() {
                    return candidate.canonicalize().unwrap_or(candidate);
                }
            }
        }
    }
    PathBuf::from("web")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_layout_is_main_only_with_lazy_panel() {
        let cfg = AppConfig::load_from_args(&["webmcp-browser".to_string()]);
        assert_eq!(cfg.layout_mode, LayoutMode::MainOnly);
        assert!(cfg.lazy_panel);
        assert!(cfg.enable_webmcp);
        assert_eq!(cfg.window_width, 1440);
        assert_eq!(cfg.window_height, 900);
        assert_eq!(cfg.panel_width, 420);
    }

    #[test]
    fn cli_ignores_macos_psn_and_chromium_flags() {
        let args = vec![
            "webmcp-browser".into(),
            "-psn_0_12345".into(),
            "--type=renderer".into(),
            "--url=https://example.com".into(),
            "--panel-url".into(),
            "http://localhost:5173".into(),
            "--layout".into(),
            "split".into(),
            "--panel-width=500".into(),
            "--cdp-port=9222".into(),
            "--no-lazy-panel".into(),
        ];
        let cfg = AppConfig::load_from_args(&args);
        assert_eq!(cfg.target_url.as_deref(), Some("https://example.com"));
        assert_eq!(cfg.panel_url.as_deref(), Some("http://localhost:5173"));
        assert_eq!(cfg.layout_mode, LayoutMode::Split);
        assert_eq!(cfg.panel_width, 500);
        assert_eq!(cfg.remote_debugging_port, 9222);
        assert!(!cfg.lazy_panel);
    }

    #[test]
    fn chromium_features_merge_and_deduplicate() {
        let mut cfg = AppConfig::default();
        cfg.extra_chromium_features = vec!["SharedArrayBuffer".into(), "WebMCP".into()];
        let merged = cfg.resolved_chromium_features(Some("SharedArrayBuffer,CustomFeat"));
        assert_eq!(
            merged,
            "SharedArrayBuffer,CustomFeat,WebMCP,WebMCPTesting,DevToolsWebMCPSupport"
        );
    }
}
