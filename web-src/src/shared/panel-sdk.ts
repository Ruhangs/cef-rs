export type LayoutMode = 'main_only' | 'split' | 'panel_only'

export interface HostBootstrapConfig {
  baseUrl: string
  wsUrl: string
  token: string
  sdkUrl?: string
}

export interface PageInfo {
  url: string
  title: string
  isLoading: boolean
}

export interface LayoutState {
  mode: LayoutMode
  panelWidth: number
  panelCreated: boolean
}

export interface CompanionState {
  visible: boolean
  expanded: boolean
  alwaysOnTop: boolean
  x: number
  y: number
  width: number
  height: number
}

export interface WebMcpTool {
  name: string
  description: string
  inputSchema: Record<string, any>
  frameId?: string
  source?: string
}

export interface WebMcpProbeStatus {
  enabledByFlag: boolean
  cdpDomainSupported: boolean
  jsApiNamespace: string | null
  userAgent: string
  toolsSource: string
}

export interface HealthResponse {
  ok: boolean
  bridgePort: number
  remoteDebuggingPort: number
  webmcp: WebMcpProbeStatus
  layout: LayoutState
  companion: CompanionState
}

export interface ToolsResponse {
  tools: WebMcpTool[]
  source: string
  webmcp: WebMcpProbeStatus
}

export interface CallToolResponse {
  ok: boolean
  name: string
  elapsedMs: number
  data?: any
  error?: string
}

export type BridgeEvent =
  | { type: 'page_changed'; payload: PageInfo }
  | { type: 'layout_changed'; payload: LayoutState }
  | { type: 'companion_changed'; payload: CompanionState }
  | { type: 'status_changed'; payload: WebMcpProbeStatus }
  | { type: 'tools_changed'; payload: { tools: WebMcpTool[]; source: string } }

declare global {
  interface Window {
    __WEBMCP_HOST__?: HostBootstrapConfig
    __WEBMCP_TOOL_REGISTRY__?: Array<{
      name: string
      description: string
      inputSchema: Record<string, any>
    }>
    __WEBMCP_TOOL_EXECUTORS__?: Record<string, (input?: Record<string, any>) => Promise<any>>
  }
  interface Document {
    modelContext?: {
      registerTool?: (tool: {
        name: string
        description: string
        inputSchema: Record<string, any>
        execute: (input?: Record<string, any>) => Promise<any>
      }) => void
      getTools?: () => WebMcpTool[]
    }
  }
  interface Navigator {
    modelContext?: Document['modelContext']
  }
}

export function waitForHost(timeoutMs = 5000): Promise<HostBootstrapConfig> {
  if (window.__WEBMCP_HOST__) {
    return Promise.resolve(window.__WEBMCP_HOST__)
  }
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      window.removeEventListener('webmcp-host-ready', onReady)
      reject(new Error('window.__WEBMCP_HOST__ not injected within timeout'))
    }, timeoutMs)

    function onReady(e: Event) {
      clearTimeout(timer)
      window.removeEventListener('webmcp-host-ready', onReady)
      const detail = (e as CustomEvent<HostBootstrapConfig>).detail
      resolve(detail || window.__WEBMCP_HOST__!)
    }

    window.addEventListener('webmcp-host-ready', onReady)
  })
}

export class WebMcpBridgeClient {
  readonly baseUrl: string
  readonly wsUrl: string
  readonly token: string
  private ws: WebSocket | null = null
  private listeners = new Set<(event: BridgeEvent) => void>()
  private closed = false

  constructor(config: HostBootstrapConfig) {
    this.baseUrl = config.baseUrl.replace(/\/$/, '')
    this.wsUrl = config.wsUrl
    this.token = config.token
  }

  static async connect(manualConfig?: HostBootstrapConfig): Promise<WebMcpBridgeClient> {
    const cfg = manualConfig ?? (await waitForHost())
    return new WebMcpBridgeClient(cfg)
  }

  private async request<T>(path: string, options: RequestInit = {}): Promise<T> {
    const res = await fetch(`${this.baseUrl}${path}`, {
      ...options,
      headers: {
        'Content-Type': 'application/json',
        Authorization: `Bearer ${this.token}`,
        ...(options.headers || {})
      }
    })
    const text = await res.text()
    let json: any = null
    try {
      json = text ? JSON.parse(text) : null
    } catch {
      json = { raw: text }
    }
    if (!res.ok) {
      throw new Error(json?.error || `HTTP ${res.status}`)
    }
    return json as T
  }

  health() {
    return this.request<HealthResponse>('/api/health')
  }

  getPage() {
    return this.request<PageInfo>('/api/page')
  }

  navigate(url: string) {
    return this.request<{ ok: boolean; url: string }>('/api/page/navigate', {
      method: 'POST',
      body: JSON.stringify({ url })
    })
  }

  pageAction(action: 'reload' | 'back' | 'forward' | 'show' | 'devtools' | 'panel_devtools') {
    return this.request<{ ok: boolean }>('/api/page/action', {
      method: 'POST',
      body: JSON.stringify({ action })
    })
  }

  setLayout(payload: { mode?: LayoutMode; panelWidth?: number }) {
    return this.request<{ ok: boolean }>('/api/layout', {
      method: 'POST',
      body: JSON.stringify(payload)
    })
  }

  getCompanion() {
    return this.request<CompanionState>('/api/companion')
  }

  setCompanion(payload: { visible?: boolean; expanded?: boolean; alwaysOnTop?: boolean }) {
    return this.request<{ ok: boolean }>('/api/companion', {
      method: 'POST',
      body: JSON.stringify(payload)
    })
  }

  moveCompanion(x: number, y: number) {
    const rx = Math.round(x)
    const ry = Math.round(y)
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      this.ws.send(JSON.stringify({ type: 'companion_move', x: rx, y: ry }))
      return
    }
    void this.request('/api/companion/move', {
      method: 'POST',
      body: JSON.stringify({ x: rx, y: ry })
    })
  }

  getTools(refresh = false) {
    return this.request<ToolsResponse>(`/api/webmcp/tools${refresh ? '?refresh=true' : ''}`)
  }

  callTool(name: string, args: Record<string, any> = {}, timeoutMs?: number) {
    return this.request<CallToolResponse>('/api/webmcp/call', {
      method: 'POST',
      body: JSON.stringify({
        name,
        arguments: args,
        ...(timeoutMs ? { timeoutMs } : {})
      })
    })
  }

  subscribe(handler: (event: BridgeEvent) => void): () => void {
    this.listeners.add(handler)
    if (!this.ws) {
      this.openWs()
    }
    return () => {
      this.listeners.delete(handler)
    }
  }

  private openWs() {
    if (this.closed) return
    const sep = this.wsUrl.includes('?') ? '&' : '?'
    const ws = new WebSocket(`${this.wsUrl}${sep}token=${encodeURIComponent(this.token)}`)
    this.ws = ws

    ws.onmessage = (ev) => {
      try {
        const parsed = JSON.parse(String(ev.data)) as BridgeEvent
        for (const fn of this.listeners) {
          fn(parsed)
        }
      } catch (err) {
        console.warn('[WebMcpBridgeClient] invalid ws payload:', err)
      }
    }

    ws.onclose = () => {
      this.ws = null
      if (!this.closed && this.listeners.size > 0) {
        setTimeout(() => this.openWs(), 1200)
      }
    }
  }

  close() {
    this.closed = true
    if (this.ws) {
      this.ws.close()
      this.ws = null
    }
  }
}
