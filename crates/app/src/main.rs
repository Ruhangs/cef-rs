mod bridge_server;
mod cdp_webmcp;
mod cef_app;
mod config;
#[cfg(target_os = "macos")]
mod mac_app;
mod state;
mod window;

use crate::cef_app::WebMcpCefApp;
use crate::config::AppConfig;
use crate::state::AppState;
use cef::args::Args;
use cef::*;
use rand::RngCore;
use std::net::SocketAddr;
use std::ptr;

fn generate_bridge_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    // 1. macOS 必须先加载 CEF Framework 动态库
    #[cfg(target_os = "macos")]
    let _loader = {
        let exe = std::env::current_exe()?;
        let loader = cef::library_loader::LibraryLoader::new(&exe, false);
        anyhow::ensure!(
            loader.load(),
            "Failed to load Chromium Embedded Framework.framework (run inside .app bundle via ./scripts/run-macos.sh)"
        );
        loader
    };

    let _ = cef::api_hash(cef::sys::CEF_API_VERSION_LAST, 0);

    let args = Args::new();
    let main_args = args.as_main_args();

    // 2. Windows（及 Linux）下子进程复用主可执行文件，在此提前分发退出
    #[cfg(not(target_os = "macos"))]
    {
        let exit_code = cef::execute_process(Some(main_args), None, ptr::null_mut());
        if exit_code >= 0 {
            std::process::exit(exit_code);
        }
    }

    // 3. macOS 必须先将共享 NSApplication 注册为实现 CefAppProtocol 的子类
    #[cfg(target_os = "macos")]
    mac_app::register_mac_application();

    // 4. 加载配置并启动后台 tokio 运行时与本地 Bridge 服务（仅监听 127.0.0.1 空闲端口）
    let cfg = AppConfig::load_from_env();
    let token = generate_bridge_token();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("webmcp-bridge")
        .build()?;

    let listener = runtime.block_on(async {
        tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await
    })?;
    let bridge_port = listener.local_addr()?.port();

    let state = AppState::new(cfg.clone(), bridge_port, token);
    let router = bridge_server::build_router(state.clone());

    runtime.spawn(async move {
        if let Err(err) = axum::serve(listener, router).await {
            tracing::error!("Bridge server stopped with error: {err}");
        }
    });

    tracing::info!(
        "WebMCP Browser starting | mode={:?} | lazy_panel={} | bridge=http://127.0.0.1:{} | target={} | panel={}",
        state.config.layout_mode,
        state.config.lazy_panel,
        bridge_port,
        state.resolved_target_url,
        state.resolved_panel_url
    );

    // 5. 初始化 CEF
    let root_cache = state.config.default_root_cache_dir();
    let _ = std::fs::create_dir_all(&root_cache);

    let settings = Settings {
        no_sandbox: 1,
        root_cache_path: CefString::from(root_cache.to_string_lossy().as_ref()),
        remote_debugging_port: state.config.remote_debugging_port as i32,
        ..Default::default()
    };

    let mut cef_app = WebMcpCefApp::new(state.clone(), runtime.handle().clone());
    let init_ok = cef::initialize(
        Some(main_args),
        Some(&settings),
        Some(&mut cef_app),
        ptr::null_mut(),
    );
    anyhow::ensure!(init_ok != 0, "cef::initialize failed");

    // 6. 进入 CEF 主消息循环，窗口销毁后自动退出
    cef::run_message_loop();

    // 7. 清理关闭
    state.cdp.cancel_all("application shutting down");
    cef::shutdown();
    drop(runtime);

    Ok(())
}
