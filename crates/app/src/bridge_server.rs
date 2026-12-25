use crate::config::LayoutMode;
use crate::state::{AppState, BridgeEvent, DemoReportJob, DemoTodo, UiCommand};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path as AxumPath, Query, Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use tower_http::cors::{AllowOrigin, CorsLayer};
use url::Url;

pub fn build_router(state: Arc<AppState>) -> Router {
    let allowed_origins = collect_allowed_origins(&state);
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(allowed_origins))
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE]);

    let api_routes = Router::new()
        .route("/health", get(handle_health))
        .route("/page", get(handle_get_page))
        .route("/page/navigate", post(handle_navigate))
        .route("/page/action", post(handle_page_action))
        .route("/layout", get(handle_get_layout).post(handle_set_layout))
        .route("/companion", get(handle_get_companion).post(handle_set_companion))
        .route("/companion/move", post(handle_move_companion))
        .route("/webmcp/tools", get(handle_get_tools))
        .route("/webmcp/call", post(handle_call_tool))
        .route("/events", get(handle_ws_events))
        .layer(middleware::from_fn_with_state(state.clone(), require_token));

    let demo_api_routes = Router::new()
        .route("/todos", get(demo_list_todos).post(demo_create_todo))
        .route("/todos/{id}/toggle", post(demo_toggle_todo))
        .route("/reports", post(demo_start_report))
        .route("/reports/{job_id}", get(demo_get_report));

    Router::new()
        .nest("/api", api_routes)
        .nest("/demo-api", demo_api_routes)
        .route("/demo", get(serve_demo_index))
        .route("/demo/", get(serve_demo_index))
        .route("/demo/{*path}", get(serve_demo_file))
        .route("/panel", get(serve_panel_index))
        .route("/panel/", get(serve_panel_index))
        .route("/panel/{*path}", get(serve_panel_file))
        .route("/sdk/{*path}", get(serve_sdk_file))
        .route("/assets/{*path}", get(serve_assets_file))
        .layer(cors)
        .with_state(state)
}

fn collect_allowed_origins(state: &AppState) -> Vec<HeaderValue> {
    let mut origins = vec![
        format!("http://127.0.0.1:{}", state.bridge_port),
        format!("http://localhost:{}", state.bridge_port),
    ];

    // 当 AI 面板或主页面替换为外部/本地开发 URL 时，将其 origin 精确加入白名单
    for candidate in [&state.resolved_panel_url, &state.resolved_target_url] {
        if let Ok(parsed) = Url::parse(candidate) {
            let origin = parsed.origin().ascii_serialization();
            if origin != "null" && !origins.contains(&origin) {
                origins.push(origin);
            }
        }
    }

    origins
        .into_iter()
        .filter_map(|o| HeaderValue::from_str(&o).ok())
        .collect()
}

async fn require_token(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    if req.method() == Method::OPTIONS {
        return next.run(req).await;
    }

    let expected = state.bridge_token.as_str();
    let header_ok = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|token| token == expected)
        .unwrap_or(false);

    let query_ok = req
        .uri()
        .query()
        .map(|q| {
            url::form_urlencoded::parse(q.as_bytes())
                .any(|(k, v)| k == "token" && v == expected)
        })
        .unwrap_or(false);

    if header_ok || query_ok {
        next.run(req).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid or missing bridge token" })),
        )
            .into_response()
    }
}

async fn handle_health(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let status = state
        .webmcp_status
        .read()
        .expect("status lock poisoned")
        .clone();
    let layout = state.layout.read().expect("layout lock poisoned").clone();
    let companion = state
        .companion
        .read()
        .expect("companion lock poisoned")
        .clone();
    Json(json!({
        "ok": true,
        "bridgePort": state.bridge_port,
        "remoteDebuggingPort": state.config.remote_debugging_port,
        "webmcp": status,
        "layout": layout,
        "companion": companion,
    }))
}

async fn handle_get_page(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let page = state.page.read().expect("page lock poisoned").clone();
    Json(page)
}

#[derive(Deserialize)]
struct NavigateRequest {
    url: String,
}

async fn handle_navigate(
    State(state): State<Arc<AppState>>,
    Json(body): Json<NavigateRequest>,
) -> impl IntoResponse {
    let trimmed = body.url.trim();
    if trimmed.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "url must not be empty" })),
        )
            .into_response();
    }
    let normalized = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    state.dispatch_ui(UiCommand::Navigate(normalized.clone()));
    Json(json!({ "ok": true, "url": normalized })).into_response()
}

#[derive(Deserialize)]
struct PageActionRequest {
    action: String,
}

async fn handle_page_action(
    State(state): State<Arc<AppState>>,
    Json(body): Json<PageActionRequest>,
) -> impl IntoResponse {
    let cmd = match body.action.as_str() {
        "reload" => UiCommand::Reload,
        "back" => UiCommand::GoBack,
        "forward" => UiCommand::GoForward,
        "show" => UiCommand::RestoreMainWindow,
        "devtools" => UiCommand::OpenMainDevTools,
        "panel_devtools" => UiCommand::OpenPanelDevTools,
        other => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("unsupported action: {other}") })),
            )
                .into_response();
        }
    };
    state.dispatch_ui(cmd);
    Json(json!({ "ok": true })).into_response()
}

async fn handle_get_layout(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let layout = state.layout.read().expect("layout lock poisoned").clone();
    Json(layout)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetLayoutRequest {
    mode: Option<LayoutMode>,
}

async fn handle_set_layout(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SetLayoutRequest>,
) -> impl IntoResponse {
    state.dispatch_ui(UiCommand::SetLayout { mode: body.mode });
    Json(json!({ "ok": true }))
}

async fn handle_get_companion(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let companion = state
        .companion
        .read()
        .expect("companion lock poisoned")
        .clone();
    Json(companion)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetCompanionRequest {
    visible: Option<bool>,
    expanded: Option<bool>,
    always_on_top: Option<bool>,
}

async fn handle_set_companion(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SetCompanionRequest>,
) -> impl IntoResponse {
    state.dispatch_ui(UiCommand::SetCompanion {
        visible: body.visible,
        expanded: body.expanded,
        always_on_top: body.always_on_top,
    });
    Json(json!({ "ok": true }))
}

#[derive(Deserialize)]
struct MoveCompanionRequest {
    x: i32,
    y: i32,
}

async fn handle_move_companion(
    State(state): State<Arc<AppState>>,
    Json(body): Json<MoveCompanionRequest>,
) -> impl IntoResponse {
    state.dispatch_ui(UiCommand::MoveCompanion {
        x: body.x,
        y: body.y,
    });
    Json(json!({ "ok": true }))
}

#[derive(Deserialize, Default)]
struct ToolsQuery {
    refresh: Option<bool>,
}

async fn handle_get_tools(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ToolsQuery>,
) -> impl IntoResponse {
    if query.refresh.unwrap_or(false) {
        let _ = state.cdp.probe_and_refresh_tools(&state, false).await;
    }
    let tools = state.tools.read().expect("tools lock poisoned").clone();
    let status = state
        .webmcp_status
        .read()
        .expect("status lock poisoned")
        .clone();
    Json(json!({
        "tools": tools,
        "source": status.tools_source,
        "webmcp": status,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CallToolRequest {
    name: String,
    #[serde(default)]
    arguments: Value,
    /// 可选单次工具调用超时（毫秒，默认 30000ms，上限 180000ms），适配真实异步接口与长任务。
    timeout_ms: Option<u64>,
}

async fn handle_call_tool(
    State(state): State<Arc<AppState>>,
    Json(body): Json<CallToolRequest>,
) -> impl IntoResponse {
    let started = std::time::Instant::now();
    let timeout_ms = body.timeout_ms.unwrap_or(30_000).clamp(1_000, 180_000);
    let timeout = std::time::Duration::from_millis(timeout_ms);

    // 调用 WebMCP 工具前自动恢复被最小化的主窗口，确保渲染与虚拟光标交互正常可见
    state.dispatch_ui(UiCommand::RestoreMainWindow);

    match state
        .cdp
        .call_tool(&state, &body.name, body.arguments, timeout)
        .await
    {
        Ok(result) => Json(json!({
            "ok": true,
            "name": body.name,
            "elapsedMs": started.elapsed().as_millis(),
            "data": result,
        }))
        .into_response(),
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({
                "ok": false,
                "name": body.name,
                "elapsedMs": started.elapsed().as_millis(),
                "error": err,
            })),
        )
            .into_response(),
    }
}

// ---------------------------------------------------------------------------
// 真实异步 Demo 业务接口（/demo-api/*）：演示前端 WebMCP 工具调用服务端异步 API
// ---------------------------------------------------------------------------

async fn demo_list_todos(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    tokio::time::sleep(std::time::Duration::from_millis(180)).await;
    let todos = state
        .demo_store
        .read()
        .expect("demo_store lock poisoned")
        .todos
        .clone();
    Json(json!({
        "ok": true,
        "todos": todos,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateDemoTodoRequest {
    title: String,
    #[serde(default = "default_priority")]
    priority: String,
    #[serde(default)]
    simulate_error: bool,
}

fn default_priority() -> String {
    "medium".to_string()
}

async fn demo_create_todo(
    State(state): State<Arc<AppState>>,
    Json(body): Json<CreateDemoTodoRequest>,
) -> impl IntoResponse {
    let started = std::time::Instant::now();
    // 模拟真实后端异步落库耗时
    tokio::time::sleep(std::time::Duration::from_millis(550)).await;

    if body.simulate_error {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "ok": false,
                "error": "模拟后端保存失败（请重试）",
                "serverLatencyMs": started.elapsed().as_millis(),
            })),
        )
            .into_response();
    }

    let title = body.title.trim();
    if title.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "title 不能为空" })),
        )
            .into_response();
    }

    let priority = match body.priority.as_str() {
        "high" | "medium" | "low" => body.priority.clone(),
        _ => "medium".to_string(),
    };

    let item = {
        let mut store = state.demo_store.write().expect("demo_store lock poisoned");
        let id = store.next_todo_id;
        store.next_todo_id += 1;
        let item = DemoTodo {
            id,
            title: title.to_string(),
            priority,
            done: false,
        };
        store.todos.push(item.clone());
        item
    };

    Json(json!({
        "ok": true,
        "item": item,
        "serverLatencyMs": started.elapsed().as_millis(),
    }))
    .into_response()
}

async fn demo_toggle_todo(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<u64>,
) -> impl IntoResponse {
    let started = std::time::Instant::now();
    tokio::time::sleep(std::time::Duration::from_millis(380)).await;

    let updated = {
        let mut store = state.demo_store.write().expect("demo_store lock poisoned");
        store.todos.iter_mut().find(|t| t.id == id).map(|item| {
            item.done = !item.done;
            item.clone()
        })
    };

    match updated {
        Some(item) => Json(json!({
            "ok": true,
            "item": item,
            "serverLatencyMs": started.elapsed().as_millis(),
        }))
        .into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": format!("待办 #{id} 不存在") })),
        )
            .into_response(),
    }
}

async fn demo_start_report(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let job_id = format!(
        "rep-{:08x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(1)
    );

    let initial = DemoReportJob {
        job_id: job_id.clone(),
        status: "running".to_string(),
        progress: 10,
        stage: "正在拉取服务端任务快照...".to_string(),
        summary: None,
    };

    {
        let mut store = state.demo_store.write().expect("demo_store lock poisoned");
        store.jobs.insert(job_id.clone(), initial.clone());
    }

    // 后台异步推进多阶段进度，模拟真实异步长任务（约 1.8s 完成）
    let bg_state = state.clone();
    let bg_job_id = job_id.clone();
    tokio::spawn(async move {
        let stages = [
            (35u8, "正在统计优先级分布..."),
            (70u8, "正在计算完成率与阻塞项..."),
        ];
        for (progress, stage) in stages {
            tokio::time::sleep(std::time::Duration::from_millis(550)).await;
            if let Ok(mut store) = bg_state.demo_store.write() {
                if let Some(job) = store.jobs.get_mut(&bg_job_id) {
                    job.progress = progress;
                    job.stage = stage.to_string();
                }
            }
        }

        tokio::time::sleep(std::time::Duration::from_millis(550)).await;
        if let Ok(mut store) = bg_state.demo_store.write() {
            let total = store.todos.len();
            let completed = store.todos.iter().filter(|t| t.done).count();
            let high_priority = store.todos.iter().filter(|t| t.priority == "high").count();
            let pending = total.saturating_sub(completed);
            let completion_rate = if total == 0 {
                0
            } else {
                (completed * 100) / total
            };
            let summary = json!({
                "total": total,
                "completed": completed,
                "pending": pending,
                "highPriority": high_priority,
                "completionRate": format!("{completion_rate}%"),
            });
            if let Some(job) = store.jobs.get_mut(&bg_job_id) {
                job.status = "completed".to_string();
                job.progress = 100;
                job.stage = "报告生成完成".to_string();
                job.summary = Some(summary);
            }
        }
    });

    Json(json!({
        "ok": true,
        "job": initial,
    }))
}

async fn demo_get_report(
    State(state): State<Arc<AppState>>,
    AxumPath(job_id): AxumPath<String>,
) -> impl IntoResponse {
    let job = state
        .demo_store
        .read()
        .expect("demo_store lock poisoned")
        .jobs
        .get(&job_id)
        .cloned();

    match job {
        Some(j) => Json(json!({ "ok": true, "job": j })).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": format!("任务 {job_id} 不存在") })),
        )
            .into_response(),
    }
}

async fn handle_ws_events(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| run_ws_loop(socket, state))
}

async fn run_ws_loop(mut socket: WebSocket, state: Arc<AppState>) {
    // 刚连接时先发送当前快照（page / layout / tools / status）
    let initial_events = vec![
        BridgeEvent::PageChanged(state.page.read().expect("page lock poisoned").clone()),
        BridgeEvent::LayoutChanged(state.layout.read().expect("layout lock poisoned").clone()),
        BridgeEvent::CompanionChanged(
            state
                .companion
                .read()
                .expect("companion lock poisoned")
                .clone(),
        ),
        BridgeEvent::StatusChanged(
            state
                .webmcp_status
                .read()
                .expect("status lock poisoned")
                .clone(),
        ),
        BridgeEvent::ToolsChanged {
            tools: state.tools.read().expect("tools lock poisoned").clone(),
            source: state
                .webmcp_status
                .read()
                .expect("status lock poisoned")
                .tools_source
                .clone(),
        },
    ];
    for evt in initial_events {
        if let Ok(text) = serde_json::to_string(&evt) {
            if socket.send(Message::Text(text.into())).await.is_err() {
                return;
            }
        }
    }

    let mut rx = state.events_tx.subscribe();
    loop {
        tokio::select! {
            recv = rx.recv() => {
                match recv {
                    Ok(evt) => {
                        if let Ok(text) = serde_json::to_string(&evt) {
                            if socket.send(Message::Text(text.into())).await.is_err() {
                                break;
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(Message::Ping(p))) => {
                        let _ = socket.send(Message::Pong(p)).await;
                    }
                    Some(Ok(Message::Text(text))) => {
                        // 高频 60fps 拖动浮窗直接走 WS 上行，零 HTTP 握手延迟
                        if let Ok(val) = serde_json::from_str::<Value>(&text) {
                            if val.get("type").and_then(|v| v.as_str()) == Some("companion_move") {
                                if let (Some(x), Some(y)) = (
                                    val.get("x").and_then(|v| v.as_i64()),
                                    val.get("y").and_then(|v| v.as_i64()),
                                ) {
                                    state.dispatch_ui(UiCommand::MoveCompanion {
                                        x: x as i32,
                                        y: y as i32,
                                    });
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

async fn serve_demo_index(State(state): State<Arc<AppState>>) -> Response {
    serve_static_under(&state.config.web_dir.join("demo-site"), "index.html").await
}

async fn serve_demo_file(
    State(state): State<Arc<AppState>>,
    AxumPath(path): AxumPath<String>,
) -> Response {
    serve_static_under(&state.config.web_dir.join("demo-site"), &path).await
}

async fn serve_panel_index(State(state): State<Arc<AppState>>) -> Response {
    serve_static_under(&state.config.web_dir.join("ai-panel"), "index.html").await
}

async fn serve_panel_file(
    State(state): State<Arc<AppState>>,
    AxumPath(path): AxumPath<String>,
) -> Response {
    serve_static_under(&state.config.web_dir.join("ai-panel"), &path).await
}

async fn serve_sdk_file(
    State(state): State<Arc<AppState>>,
    AxumPath(path): AxumPath<String>,
) -> Response {
    serve_static_under(&state.config.web_dir.join("sdk"), &path).await
}

async fn serve_assets_file(
    State(state): State<Arc<AppState>>,
    AxumPath(path): AxumPath<String>,
) -> Response {
    serve_static_under(&state.config.web_dir.join("assets"), &path).await
}

async fn serve_static_under(root: &Path, rel: &str) -> Response {
    let clean = sanitize_relative_path(rel);
    let Some(clean_rel) = clean else {
        return (StatusCode::BAD_REQUEST, "invalid path").into_response();
    };
    let full_path = root.join(clean_rel);
    match tokio::fs::read(&full_path).await {
        Ok(bytes) => {
            let mime = mime_guess::from_path(&full_path).first_or_octet_stream();
            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, mime.as_ref().to_string())],
                bytes,
            )
                .into_response()
        }
        Err(_) => (
            StatusCode::NOT_FOUND,
            format!("asset not found: {}", full_path.display()),
        )
            .into_response(),
    }
}

fn sanitize_relative_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim_start_matches('/');
    let rel = if trimmed.is_empty() {
        Path::new("index.html")
    } else {
        Path::new(trimmed)
    };
    let mut out = PathBuf::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use axum::body::Body;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[tokio::test]
    async fn api_rejects_missing_token_and_accepts_valid_bearer() {
        let state = AppState::new(AppConfig::default(), 18080, "secret-token".into());
        let app = build_router(state);

        // 无 token 应返回 401
        let unauth_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauth_res.status(), StatusCode::UNAUTHORIZED);

        // 正确 Bearer Token 应返回 200
        let auth_res = app
            .oneshot(
                Request::builder()
                    .uri("/api/health")
                    .header(header::AUTHORIZATION, "Bearer secret-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(auth_res.status(), StatusCode::OK);
        let bytes = auth_res.into_body().collect().await.unwrap().to_bytes();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["ok"], json!(true));
        assert_eq!(body["layout"]["mode"], json!("main_only"));
    }

    #[tokio::test]
    async fn cors_allows_configured_external_panel_origin_only() {
        let mut cfg = AppConfig::default();
        cfg.panel_url = Some("http://localhost:5173/panel".into());
        let state = AppState::new(cfg, 18080, "secret-token".into());
        let app = build_router(state);

        let allowed = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/page")
                    .header(header::ORIGIN, "http://localhost:5173")
                    .header(header::AUTHORIZATION, "Bearer secret-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            allowed
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .and_then(|v| v.to_str().ok()),
            Some("http://localhost:5173")
        );

        let blocked = app
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/page")
                    .header(header::ORIGIN, "https://evil.example.com")
                    .header(header::AUTHORIZATION, "Bearer secret-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(blocked
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none());
    }

    #[tokio::test]
    async fn demo_api_supports_async_todo_crud_and_report_job() {
        let state = AppState::new(AppConfig::default(), 18080, "secret-token".into());
        let app = build_router(state);

        // 1. 创建新待办
        let create_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/demo-api/todos")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"title":"后端异步待办","priority":"high"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(create_res.status(), StatusCode::OK);
        let create_json: Value =
            serde_json::from_slice(&create_res.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        let created_id = create_json["item"]["id"].as_u64().unwrap();
        assert_eq!(create_json["item"]["priority"], json!("high"));

        // 2. 切换完成状态
        let toggle_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/demo-api/todos/{created_id}/toggle"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(toggle_res.status(), StatusCode::OK);
        let toggle_json: Value =
            serde_json::from_slice(&toggle_res.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(toggle_json["item"]["done"], json!(true));

        // 3. 发起异步报告任务并查询进度
        let start_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/demo-api/reports")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(start_res.status(), StatusCode::OK);
        let start_json: Value =
            serde_json::from_slice(&start_res.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        let job_id = start_json["job"]["jobId"].as_str().unwrap();

        let query_res = app
            .oneshot(
                Request::builder()
                    .uri(format!("/demo-api/reports/{job_id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(query_res.status(), StatusCode::OK);
    }
}
