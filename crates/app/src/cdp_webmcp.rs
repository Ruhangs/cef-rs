use crate::state::{AppState, UiCommand, WebMcpTool};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;

/// 管理主网页的 CDP 请求/响应配对与 Chromium 原生 WebMCP 工具发现/异步调用。
pub struct CdpManager {
    next_id: AtomicI32,
    pending: Mutex<HashMap<i32, oneshot::Sender<Result<Value, String>>>>,
    /// `WebMCP.invokeTool` 返回 `invocationId`，结果通过 `WebMCP.toolResponded` 事件回传。
    pending_invocations: Mutex<HashMap<String, oneshot::Sender<Result<Value, String>>>>,
    /// 防止极快工具在 `invokeTool` 响应返回前就发出 `toolResponded` 事件导致竞态丢失。
    early_invocations: Mutex<HashMap<String, Result<Value, String>>>,
}

impl Default for CdpManager {
    fn default() -> Self {
        Self::new()
    }
}

impl CdpManager {
    pub fn new() -> Self {
        Self {
            next_id: AtomicI32::new(1),
            pending: Mutex::new(HashMap::new()),
            pending_invocations: Mutex::new(HashMap::new()),
            early_invocations: Mutex::new(HashMap::new()),
        }
    }

    /// 供 `DevToolsMessageObserver::on_dev_tools_method_result` 回调调用。
    pub fn resolve_method_result(&self, message_id: i32, success: bool, raw_result: Option<&[u8]>) {
        let sender = self
            .pending
            .lock()
            .expect("cdp pending lock poisoned")
            .remove(&message_id);
        let Some(tx) = sender else {
            return;
        };

        let parsed: Value = raw_result
            .and_then(|bytes| serde_json::from_slice(bytes).ok())
            .unwrap_or(Value::Null);

        if success {
            let _ = tx.send(Ok(parsed));
        } else {
            let err_msg = parsed
                .get("data")
                .or_else(|| parsed.get("message"))
                .and_then(|m| m.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| parsed.to_string());
            let _ = tx.send(Err(err_msg));
        }
    }

    /// 当浏览器关闭或 DevTools Agent 断开时取消所有挂起请求，防止任务永久阻塞。
    pub fn cancel_all(&self, reason: &str) {
        {
            let mut guard = self.pending.lock().expect("cdp pending lock poisoned");
            for (_, tx) in guard.drain() {
                let _ = tx.send(Err(reason.to_string()));
            }
        }
        {
            let mut guard = self
                .pending_invocations
                .lock()
                .expect("cdp invocation lock poisoned");
            for (_, tx) in guard.drain() {
                let _ = tx.send(Err(reason.to_string()));
            }
        }
        self.early_invocations
            .lock()
            .expect("cdp early invocation lock poisoned")
            .clear();
    }

    /// 构造并发送一条 CDP JSON 请求，异步等待响应或超时。
    pub async fn send_method(
        &self,
        state: &AppState,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        {
            let mut guard = self.pending.lock().expect("cdp pending lock poisoned");
            guard.insert(id, tx);
        }

        let payload = serde_json::to_vec(&json!({
            "id": id,
            "method": method,
            "params": params,
        }))
        .map_err(|e| format!("failed to serialize CDP request: {e}"))?;

        if !state.dispatch_ui(UiCommand::SendMainCdp { payload }) {
            self.pending
                .lock()
                .expect("cdp pending lock poisoned")
                .remove(&id);
            return Err("main browser UI dispatcher is not ready".to_string());
        }

        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err("CDP response channel closed".to_string()),
            Err(_) => {
                self.pending
                    .lock()
                    .expect("cdp pending lock poisoned")
                    .remove(&id);
                Err(format!("CDP method '{method}' timed out"))
            }
        }
    }

    /// 处理主网页推送过来的 CDP Event（`WebMCP.toolsAdded` / `toolsRemoved` / `toolResponded`）。
    pub fn handle_event(&self, state: &AppState, method: &str, raw_params: Option<&[u8]>) {
        if !method.starts_with("WebMCP.") {
            return;
        }
        let params: Value = raw_params
            .and_then(|bytes| serde_json::from_slice(bytes).ok())
            .unwrap_or(Value::Null);

        tracing::debug!("Received CDP event {method}: {params}");

        match method {
            "WebMCP.toolsAdded" | "WebMCP.toolsUpdated" => {
                let incoming = parse_tools_array(&params, "cdp");
                if !incoming.is_empty() {
                    let mut current = state.tools.read().expect("tools lock poisoned").clone();
                    for tool in incoming {
                        if let Some(existing) = current.iter_mut().find(|t| t.name == tool.name) {
                            *existing = tool;
                        } else {
                            current.push(tool);
                        }
                    }
                    state.set_tools(current, "cdp".to_string());
                }
            }
            "WebMCP.toolsRemoved" => {
                let names_to_remove: Vec<String> = params
                    .get("tools")
                    .or_else(|| params.get("toolNames"))
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|item| {
                                item.as_str()
                                    .or_else(|| item.get("name").and_then(|n| n.as_str()))
                                    .map(|s| s.to_string())
                            })
                            .collect()
                    })
                    .unwrap_or_default();

                if !names_to_remove.is_empty() {
                    let mut current = state.tools.read().expect("tools lock poisoned").clone();
                    current.retain(|t| !names_to_remove.contains(&t.name));
                    state.set_tools(current, "cdp".to_string());
                }
            }
            "WebMCP.toolResponded" => {
                let Some(inv_id) = params.get("invocationId").and_then(|v| v.as_str()) else {
                    return;
                };
                let status = params
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Unknown");
                let result = if status == "Completed" {
                    Ok(json!({
                        "source": "cdp",
                        "invocationId": inv_id,
                        "status": status,
                        "output": params.get("output").cloned().unwrap_or(Value::Null),
                    }))
                } else {
                    let msg = params
                        .get("errorText")
                        .or_else(|| params.get("error"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| format!("WebMCP tool failed with status={status}: {params}"));
                    Err(msg)
                };

                let waiter = self
                    .pending_invocations
                    .lock()
                    .expect("cdp invocation lock poisoned")
                    .remove(inv_id);
                if let Some(tx) = waiter {
                    let _ = tx.send(result);
                } else {
                    self.early_invocations
                        .lock()
                        .expect("cdp early invocation lock poisoned")
                        .insert(inv_id.to_string(), result);
                }
            }
            _ => {}
        }
    }

    /// 主网页加载完成后触发：重置旧工具缓存、开启 CDP `WebMCP` 域并探测运行环境与工具列表。
    pub async fn sync_after_navigation(state: Arc<AppState>) {
        // 清理上一个页面的工具列表，避免跨导航残留
        state.set_tools(Vec::new(), "pending".to_string());

        let cdp_res = state
            .cdp
            .send_method(&state, "WebMCP.enable", json!({}), Duration::from_secs(2))
            .await;

        let cdp_supported = cdp_res.is_ok();
        if let Ok(val) = cdp_res {
            let tools = parse_tools_array(&val, "cdp");
            if !tools.is_empty() {
                state.set_tools(tools, "cdp".to_string());
            }
        }

        // 等待一帧让 WebMCP.toolsAdded 事件到达，再补充探测 JS 环境信息
        tokio::time::sleep(Duration::from_millis(80)).await;
        let _ = state.cdp.probe_and_refresh_tools(&state, cdp_supported).await;
    }

    /// 探测当前主网页的 WebMCP API 可用性并刷新工具清单（优先使用原生 CDP 发现结果）。
    pub async fn probe_and_refresh_tools(
        &self,
        state: &AppState,
        cdp_supported_hint: bool,
    ) -> Result<(Vec<WebMcpTool>, String), String> {
        let probe_expr = r#"(function() {
  var mc = (typeof document !== 'undefined' && document.modelContext)
    ? document.modelContext
    : ((typeof navigator !== 'undefined' && navigator.modelContext) ? navigator.modelContext : null);
  var ns = (typeof document !== 'undefined' && document.modelContext)
    ? 'document.modelContext'
    : ((typeof navigator !== 'undefined' && navigator.modelContext) ? 'navigator.modelContext' : null);

  var tools = [];
  var source = 'none';
  try {
    if (mc && typeof mc.getTools === 'function') {
      var raw = mc.getTools();
      if (Array.isArray(raw)) {
        tools = raw.map(function(t) {
          return {
            name: String(t.name || ''),
            description: String(t.description || ''),
            inputSchema: t.inputSchema || { type: 'object', properties: {} }
          };
        });
        source = ns || 'modelContext';
      }
    }
  } catch (e) {}

  if (tools.length === 0 && window.__WEBMCP_TOOL_REGISTRY__ && Array.isArray(window.__WEBMCP_TOOL_REGISTRY__)) {
    tools = window.__WEBMCP_TOOL_REGISTRY__.map(function(t) {
      return {
        name: String(t.name || ''),
        description: String(t.description || ''),
        inputSchema: t.inputSchema || { type: 'object', properties: {} }
      };
    });
    source = ns ? (ns + '+registry') : 'page_registry';
  }

  return {
    userAgent: navigator.userAgent || '',
    jsApiNamespace: ns,
    tools: tools,
    source: source
  };
})()"#;

        let eval = self
            .send_method(
                state,
                "Runtime.evaluate",
                json!({
                    "expression": probe_expr,
                    "returnByValue": true,
                    "awaitPromise": false
                }),
                Duration::from_secs(3),
            )
            .await?;

        let value = extract_runtime_eval_value(&eval);
        let user_agent = value
            .get("userAgent")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let js_ns = value
            .get("jsApiNamespace")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let js_source = value
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("none")
            .to_string();

        state.update_webmcp_status(|st| {
            st.cdp_domain_supported = st.cdp_domain_supported || cdp_supported_hint;
            st.js_api_namespace = js_ns.clone();
            if !user_agent.is_empty() {
                st.user_agent = user_agent;
            }
        });

        let current_cdp_tools = state.tools.read().expect("tools lock poisoned").clone();
        if !current_cdp_tools.is_empty() && current_cdp_tools.iter().all(|t| t.source == "cdp") {
            return Ok((current_cdp_tools, "cdp".to_string()));
        }

        let discovered = parse_tools_array(&value, &js_source);
        state.set_tools(discovered.clone(), js_source.clone());
        Ok((discovered, js_source))
    }

    /// 执行主网页中注册的 WebMCP 工具：
    /// 优先通过 Chromium 原生 CDP `WebMCP.invokeTool({ frameId, toolName, input })` + `WebMCP.toolResponded` 完成调用；
    /// 支持自定义超时（适配异步后端接口与长耗时操作），缺省由调用方传入 30s。
    pub async fn call_tool(
        &self,
        state: &AppState,
        name: &str,
        arguments: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        let input_obj = match arguments {
            Value::Object(_) => arguments,
            Value::Null => json!({}),
            other => json!({ "value": other }),
        };

        let frame_id = {
            let tools = state.tools.read().expect("tools lock poisoned");
            tools
                .iter()
                .find(|t| t.name == name)
                .and_then(|t| t.frame_id.clone())
                .or_else(|| tools.iter().find_map(|t| t.frame_id.clone()))
        };

        let cdp_supported = state
            .webmcp_status
            .read()
            .expect("status lock poisoned")
            .cdp_domain_supported;

        if cdp_supported {
            if let Some(frame_id) = frame_id {
                let invoke_res = self
                    .send_method(
                        state,
                        "WebMCP.invokeTool",
                        json!({
                            "frameId": frame_id,
                            "toolName": name,
                            "input": input_obj,
                        }),
                        Duration::from_secs(5),
                    )
                    .await?;

                if let Some(inv_id) = invoke_res.get("invocationId").and_then(|v| v.as_str()) {
                    return self.await_invocation(inv_id, timeout).await;
                }
                return Ok(json!({
                    "source": "cdp",
                    "output": invoke_res,
                }));
            }
        }

        // 降级兼容路径：在非原生 CDP 场景下通过页面执行器调用
        let name_json = serde_json::to_string(name).map_err(|e| e.to_string())?;
        let args_json = serde_json::to_string(&input_obj).map_err(|e| e.to_string())?;
        let expr = format!(
            r#"(async function() {{
  var toolName = {name_json};
  var toolArgs = {args_json};
  if (window.__WEBMCP_TOOL_EXECUTORS__ && typeof window.__WEBMCP_TOOL_EXECUTORS__[toolName] === 'function') {{
    var regRes = await window.__WEBMCP_TOOL_EXECUTORS__[toolName](toolArgs);
    return {{ source: 'page_executor', output: regRes }};
  }}
  throw new Error('Tool not found or WebMCP CDP unavailable: ' + toolName);
}})()"#
        );

        let eval = self
            .send_method(
                state,
                "Runtime.evaluate",
                json!({
                    "expression": expr,
                    "returnByValue": true,
                    "awaitPromise": true
                }),
                timeout,
            )
            .await?;

        if let Some(exc) = eval.get("exceptionDetails") {
            let msg = exc
                .pointer("/exception/description")
                .or_else(|| exc.get("text"))
                .and_then(|v| v.as_str())
                .unwrap_or("JavaScript execution exception");
            return Err(msg.to_string());
        }

        Ok(extract_runtime_eval_value(&eval))
    }

    async fn await_invocation(&self, inv_id: &str, timeout: Duration) -> Result<Value, String> {
        // 先检查是否已提前到达，避免 `invokeTool` 响应与 `toolResponded` 事件之间的竞态
        let rx = {
            let mut early = self
                .early_invocations
                .lock()
                .expect("cdp early invocation lock poisoned");
            if let Some(res) = early.remove(inv_id) {
                return res;
            }
            let (tx, rx) = oneshot::channel();
            self.pending_invocations
                .lock()
                .expect("cdp invocation lock poisoned")
                .insert(inv_id.to_string(), tx);
            rx
        };

        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err("WebMCP invocation channel closed".to_string()),
            Err(_) => {
                self.pending_invocations
                    .lock()
                    .expect("cdp invocation lock poisoned")
                    .remove(inv_id);
                Err(format!("WebMCP tool invocation '{inv_id}' timed out"))
            }
        }
    }
}

fn extract_runtime_eval_value(eval_response: &Value) -> Value {
    eval_response
        .pointer("/result/value")
        .cloned()
        .unwrap_or(Value::Null)
}

fn parse_tools_array(container: &Value, source: &str) -> Vec<WebMcpTool> {
    let list = container
        .get("tools")
        .and_then(|v| v.as_array())
        .or_else(|| container.as_array());
    let Some(items) = list else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let name = item.get("name")?.as_str()?.trim();
            if name.is_empty() {
                return None;
            }
            let description = item
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let input_schema = item
                .get("inputSchema")
                .or_else(|| item.get("input_schema"))
                .cloned()
                .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
            let frame_id = item
                .get("frameId")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            Some(WebMcpTool {
                name: name.to_string(),
                description,
                input_schema,
                frame_id,
                source: source.to_string(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;

    #[tokio::test]
    async fn cdp_send_and_resolve_roundtrip() {
        let state = AppState::new(AppConfig::default(), 18080, "test-token".into());
        let state_clone = state.clone();

        state.set_ui_dispatcher(Arc::new(move |cmd| {
            if let UiCommand::SendMainCdp { payload } = cmd {
                let req: Value = serde_json::from_slice(&payload).unwrap();
                let id = req["id"].as_i64().unwrap() as i32;
                let resp = serde_json::to_vec(&json!({ "ok": true, "echo": req["method"] })).unwrap();
                state_clone.cdp.resolve_method_result(id, true, Some(&resp));
            }
        }));

        let res = state
            .cdp
            .send_method(&state, "WebMCP.enable", json!({}), Duration::from_secs(1))
            .await
            .expect("should resolve");
        assert_eq!(res["ok"], json!(true));
        assert_eq!(res["echo"], json!("WebMCP.enable"));
    }

    #[tokio::test]
    async fn cdp_handles_tools_added_and_removed_events() {
        let state = AppState::new(AppConfig::default(), 18080, "test-token".into());
        let added = serde_json::to_vec(&json!({
            "tools": [
                { "name": "add_todo", "description": "Add a task", "frameId": "FRAME_1", "inputSchema": { "type": "object" } },
                { "name": "set_theme", "description": "Switch theme", "frameId": "FRAME_1" }
            ]
        }))
        .unwrap();

        state
            .cdp
            .handle_event(&state, "WebMCP.toolsAdded", Some(&added));
        let tools = state.tools.read().unwrap().clone();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0].frame_id.as_deref(), Some("FRAME_1"));

        let removed = serde_json::to_vec(&json!({ "tools": ["add_todo"] })).unwrap();
        state
            .cdp
            .handle_event(&state, "WebMCP.toolsRemoved", Some(&removed));
        let remaining = state.tools.read().unwrap().clone();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].name, "set_theme");
    }

    #[tokio::test]
    async fn cdp_invoke_tool_correlates_async_tool_responded_event() {
        let state = AppState::new(AppConfig::default(), 18080, "test-token".into());
        state.update_webmcp_status(|s| s.cdp_domain_supported = true);
        let added = serde_json::to_vec(&json!({
            "tools": [
                { "name": "add_todo", "description": "Add", "frameId": "FRAME_42" }
            ]
        }))
        .unwrap();
        state
            .cdp
            .handle_event(&state, "WebMCP.toolsAdded", Some(&added));

        let state_clone = state.clone();
        state.set_ui_dispatcher(Arc::new(move |cmd| {
            if let UiCommand::SendMainCdp { payload } = cmd {
                let req: Value = serde_json::from_slice(&payload).unwrap();
                assert_eq!(req["method"], json!("WebMCP.invokeTool"));
                assert_eq!(req["params"]["frameId"], json!("FRAME_42"));
                assert_eq!(req["params"]["toolName"], json!("add_todo"));
                let id = req["id"].as_i64().unwrap() as i32;
                let inv_reply = serde_json::to_vec(&json!({ "invocationId": "INV-99" })).unwrap();
                state_clone
                    .cdp
                    .resolve_method_result(id, true, Some(&inv_reply));

                let event_payload = serde_json::to_vec(&json!({
                    "invocationId": "INV-99",
                    "status": "Completed",
                    "output": { "added": true }
                }))
                .unwrap();
                state_clone.cdp.handle_event(
                    &state_clone,
                    "WebMCP.toolResponded",
                    Some(&event_payload),
                );
            }
        }));

        let res = state
            .cdp
            .call_tool(
                &state,
                "add_todo",
                json!({ "title": "hello" }),
                Duration::from_secs(5),
            )
            .await
            .expect("native invokeTool should succeed");
        assert_eq!(res["source"], json!("cdp"));
        assert_eq!(res["status"], json!("Completed"));
        assert_eq!(res["output"]["added"], json!(true));
    }
}
