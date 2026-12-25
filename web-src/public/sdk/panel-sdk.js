/**
 * WebMCP Browser Host SDK (零依赖 ESM)
 * 既可供内置默认 AI 面板使用，也可直接被任意外部 React / Vue / Next.js 页面引入。
 */

export function waitForHost(timeoutMs = 5000) {
  if (window.__WEBMCP_HOST__) {
    return Promise.resolve(window.__WEBMCP_HOST__);
  }
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      window.removeEventListener('webmcp-host-ready', onReady);
      reject(new Error('window.__WEBMCP_HOST__ not injected within timeout'));
    }, timeoutMs);

    function onReady(e) {
      clearTimeout(timer);
      window.removeEventListener('webmcp-host-ready', onReady);
      resolve(e.detail || window.__WEBMCP_HOST__);
    }
    window.addEventListener('webmcp-host-ready', onReady);
  });
}

export class WebMcpBridgeClient {
  constructor(config) {
    this.baseUrl = config.baseUrl.replace(/\/$/, '');
    this.wsUrl = config.wsUrl;
    this.token = config.token;
    this._ws = null;
    this._listeners = new Set();
    this._closed = false;
  }

  static async connect(manualConfig = null) {
    const cfg = manualConfig || (await waitForHost());
    return new WebMcpBridgeClient(cfg);
  }

  async _request(path, options = {}) {
    const res = await fetch(`${this.baseUrl}${path}`, {
      ...options,
      headers: {
        'Content-Type': 'application/json',
        Authorization: `Bearer ${this.token}`,
        ...(options.headers || {}),
      },
    });
    const text = await res.text();
    let json = null;
    try {
      json = text ? JSON.parse(text) : null;
    } catch {
      json = { raw: text };
    }
    if (!res.ok) {
      throw new Error(json?.error || `HTTP ${res.status}`);
    }
    return json;
  }

  health() {
    return this._request('/api/health');
  }

  getPage() {
    return this._request('/api/page');
  }

  navigate(url) {
    return this._request('/api/page/navigate', {
      method: 'POST',
      body: JSON.stringify({ url }),
    });
  }

  pageAction(action) {
    return this._request('/api/page/action', {
      method: 'POST',
      body: JSON.stringify({ action }),
    });
  }

  getLayout() {
    return this._request('/api/layout');
  }

  setLayout({ mode, panelWidth } = {}) {
    return this._request('/api/layout', {
      method: 'POST',
      body: JSON.stringify({ mode, panelWidth }),
    });
  }

  getTools(refresh = false) {
    return this._request(`/api/webmcp/tools${refresh ? '?refresh=true' : ''}`);
  }

  callTool(name, args = {}) {
    return this._request('/api/webmcp/call', {
      method: 'POST',
      body: JSON.stringify({ name, arguments: args }),
    });
  }

  subscribe(handler) {
    this._listeners.add(handler);
    if (!this._ws) {
      this._openWs();
    }
    return () => {
      this._listeners.delete(handler);
    };
  }

  _openWs() {
    if (this._closed) return;
    const sep = this.wsUrl.includes('?') ? '&' : '?';
    const ws = new WebSocket(`${this.wsUrl}${sep}token=${encodeURIComponent(this.token)}`);
    this._ws = ws;

    ws.onmessage = (ev) => {
      try {
        const parsed = JSON.parse(ev.data);
        for (const fn of this._listeners) {
          fn(parsed);
        }
      } catch (err) {
        console.warn('[WebMcpBridgeClient] invalid ws payload:', err);
      }
    };

    ws.onclose = () => {
      this._ws = null;
      if (!this._closed && this._listeners.size > 0) {
        setTimeout(() => this._openWs(), 1200);
      }
    };
  }

  close() {
    this._closed = true;
    if (this._ws) {
      this._ws.close();
      this._ws = null;
    }
  }
}
