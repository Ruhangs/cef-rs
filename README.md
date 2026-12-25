# WebMCP Browser Shell (Rust + CEF 158)

一个独立的跨平台（**macOS + Windows**）Rust + CEF 桌面端浏览器壳 MVP，内置 **Chromium 158** 与原生 **WebMCP** 实验特性支持：

- **无顶部原生导航栏**：主窗口 100% 完整视野承载任意目标网页（默认加载 Vue 3 + Element Plus 演示页）。
- **独立 2D 头像智能伙伴浮窗**：
  - 独立于主窗口的无边框置顶浮窗（`Always on Top` 默认开启），启动时以 `88 × 88` 2D 动画头像悬浮于桌面右下角；
  - 支持按住头像/顶部栏 60fps 自由拖动到屏幕任意位置或副屏；
  - 单击头像（或按 `Cmd/Ctrl + \`）向左上角智能展开为 `420 × 680` 对话与工具面板，收起时原位缩回头像，对话与状态 100% 保活。
- **主界面与 AI 面板双 Web 化（Vue 3 + TypeScript + Element Plus）**：
  - 两者均可随时通过 `--url` / `--panel-url` 替换为本地 Vite 开发服或任意外部 Web URL；
  - 主界面内置可复用的 `<AiCursorOverlay />` 虚拟光标引擎（平滑移动、真实展开 Element Plus 下拉框、逐字输入、点击涟漪、高亮聚焦框）；
  - AI 面板内置分步执行引擎（**自动分步** / **逐步确认** / **步间间隔**）与 OpenAI 兼容多轮工具调用对话。
- **原生 Chromium 158 CDP WebMCP 闭环 + 真实异步接口**：
  - Rust 宿主通过 CEF 内置 `SendDevToolsMessage` / `DevToolsMessageObserver` 直连主界面，完整支持 `WebMCP.enable` → `WebMCP.toolsAdded` → `WebMCP.invokeTool({ frameId, toolName, input })` → `WebMCP.toolResponded` 异步协议；
  - 本地 `127.0.0.1` HTTP + WebSocket Bridge（256-bit 随机 Bearer Token + 精确 Origin CORS）并内置 `/demo-api/*` 异步业务接口与多阶段报告轮询任务。

---

## 目录结构

```text
├── Cargo.toml                  # Rust Workspace (CEF 158.1.1)
├── config.example.json         # 可选配置文件模板
├── crates/
│   ├── app/                    # 主宿主进程（双顶层窗口 + CDP WebMCP + axum Bridge）
│   ├── helper/                 # macOS .app Helper 子进程入口
│   └── bundler/                # 跨平台 CEF 打包器（macOS .app / Windows 目录）
├── web-src/                    # Vue 3 + TypeScript + Vite + Element Plus 双入口前端
│   ├── src/demo-site/          # 默认主界面（含 WebMCP 工具注册与虚拟光标模拟点击）
│   ├── src/ai-panel/           # 独立 2D 头像与悬浮对话框 AI 面板
│   ├── src/components/         # AiCursorOverlay.vue & CompanionAvatar.vue
│   └── src/shared/             # panel-sdk.ts / useAiCursor.ts / useStepExecutor.ts
└── scripts/
    ├── run-macos.sh            # macOS 一键构建、组装 .app 并启动
    └── run-windows.ps1         # Windows 一键构建、组装并启动
```

---

## 快速开始

### 前置依赖
- Rust 工具链（`cargo`）
- `cmake` 与 `ninja`（编译 `libcef_dll_wrapper`）
- Node.js + `pnpm`（构建 `web-src/` 前端）

### macOS（Apple Silicon / Intel）

```bash
chmod +x scripts/run-macos.sh

# 一键安装前端依赖、构建 Vue 页面、编译 Rust、组装 .app 并启动
./scripts/run-macos.sh

# 仅编译打包不启动
./scripts/run-macos.sh --build-only

# 前端 Vue 3 + Element Plus 热更新开发模式（终端 1 跑 Vite，终端 2 启动壳）
# cd web-src && pnpm dev
./scripts/run-macos.sh --url=http://localhost:5173/demo-site/ --panel-url=http://localhost:5173/ai-panel/

# 同时开放外部 CDP 端口供 chrome-devtools-mcp 调试
./scripts/run-macos.sh --cdp-port=9222
```

### Windows（x64 / ARM64）

```powershell
# 首次运行前安装前端依赖：cd web-src; pnpm install
.\scripts\run-windows.ps1

# 指定外部 AI 面板与目标网页
.\scripts\run-windows.ps1 --url=https://example.com --panel-url=http://localhost:5173
```

---

## 快捷键

| 快捷键 | 动作 |
|---|---|
| `Cmd/Ctrl + \` 或 `Cmd/Ctrl + Shift + A` | 在 **2D 头像球** 与 **展开悬浮对话框** 间切换 |
| `Cmd/Ctrl + 1` | 缩回 2D 头像并恢复/聚焦主窗口 |
| `Cmd/Ctrl + 2` | 展开并聚焦 AI 伙伴浮窗 |
| `F5` / `Cmd + R` | 刷新主界面 |
| `F12` / `Cmd + Opt + I` | 打开主界面 DevTools（可查看 WebMCP 面板） |
| `Cmd/Ctrl + Shift + I` | 打开 AI 伙伴浮窗 DevTools |

---

## 外部页面替换 AI 面板接入方式

通过 `--panel-url=http://localhost:5173` 或任意外部 HTTPS URL 替换 AI 面板时，宿主会在页面文档执行前自动注入只读对象 `window.__WEBMCP_HOST__`（同时派发 `webmcp-host-ready` 事件）：

```js
const host = window.__WEBMCP_HOST__;
const res = await fetch(`${host.baseUrl}/api/webmcp/tools?refresh=true`, {
  headers: { Authorization: `Bearer ${host.token}` },
});
const { tools } = await res.json();
```

或直接引用宿主提供的轻量 SDK（`host.sdkUrl` / `web-src/public/sdk/panel-sdk.js`）。
