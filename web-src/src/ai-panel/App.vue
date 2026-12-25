<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref, shallowRef } from 'vue'
import {
  ArrowLeft,
  CaretRight,
  Close,
  Minus,
  Monitor,
  Paperclip,
  Promotion,
  Refresh,
  Setting,
  VideoPlay
} from '@element-plus/icons-vue'
import CompanionAvatar from '../components/CompanionAvatar.vue'
import {
  type CompanionState,
  type WebMcpProbeStatus,
  type WebMcpTool,
  WebMcpBridgeClient
} from '../shared/panel-sdk'
import { type StepStatus, useStepExecutor } from '../shared/useStepExecutor'

interface ChatBubble {
  id: number
  role: 'user' | 'assistant' | 'tool' | 'system'
  content: string
}

const bridgeRef = shallowRef<WebMcpBridgeClient | null>(null)
const connected = ref<'pending' | 'ok' | 'err'>('pending')
const activeTab = ref<'tools' | 'chat'>('tools')

const pageTitle = ref('等待连接宿主...')
const urlInput = ref('')
const webmcpStatus = ref<WebMcpProbeStatus | null>(null)

const companion = reactive<CompanionState>({
  visible: true,
  expanded: false,
  alwaysOnTop: true,
  x: 0,
  y: 0,
  width: 88,
  height: 88
})

const tools = ref<WebMcpTool[]>([])
const toolsSource = ref('-')
const toolArgsMap = reactive<Record<string, string>>({})
const toolResultMap = reactive<Record<string, { ok: boolean; text: string } | undefined>>({})
const runningToolName = ref<string | null>(null)

const {
  execMode,
  stepDelayMs,
  runState,
  executeSteps,
  decide,
  continueAllAuto,
  abort,
  closePanel
} = useStepExecutor(() => bridgeRef.value)

const isBusy = computed(() => runState.running || runningToolName.value !== null || chatSending.value)

// ---------------------------------------------------------------------------
// 无边框浮窗丝滑拖动（区分「点击头像展开」与「按住拖动移动位置」）
// ---------------------------------------------------------------------------
let dragActive = false
let dragMoved = false
let dragStartScreenX = 0
let dragStartScreenY = 0
let dragStartWinX = 0
let dragStartWinY = 0

function startWindowDrag(e: PointerEvent, allowClickExpand = false) {
  // 忽略点击头部按钮本身
  if (!allowClickExpand && (e.target as HTMLElement)?.closest('button, input, .el-button')) {
    return
  }
  if (e.button !== 0) return

  const targetEl = e.currentTarget as HTMLElement | null
  try {
    targetEl?.setPointerCapture(e.pointerId)
  } catch {}

  dragActive = true
  dragMoved = false
  dragStartScreenX = e.screenX
  dragStartScreenY = e.screenY
  dragStartWinX = window.screenX
  dragStartWinY = window.screenY

  const onMove = (ev: PointerEvent) => {
    if (!dragActive) return
    const dx = ev.screenX - dragStartScreenX
    const dy = ev.screenY - dragStartScreenY
    // 8px 容差，避免触控板轻点轻微抖动被误判为拖拽导致头像点不开
    if (!dragMoved && Math.hypot(dx, dy) > 8) {
      dragMoved = true
    }
    if (dragMoved) {
      const nx = dragStartWinX + dx
      const ny = dragStartWinY + dy
      companion.x = nx
      companion.y = ny
      bridgeRef.value?.moveCompanion(nx, ny)
    }
  }

  const onUp = (ev: PointerEvent) => {
    try {
      targetEl?.releasePointerCapture(ev.pointerId)
    } catch {}
    window.removeEventListener('pointermove', onMove)
    window.removeEventListener('pointerup', onUp)
    window.removeEventListener('pointercancel', onUp)
    const wasClick = !dragMoved
    dragActive = false
    if (allowClickExpand && wasClick) {
      toggleExpanded(true)
    }
  }

  window.addEventListener('pointermove', onMove)
  window.addEventListener('pointerup', onUp)
  window.addEventListener('pointercancel', onUp)
}

function toggleExpanded(next: boolean) {
  companion.expanded = next
  void bridgeRef.value?.setCompanion({ visible: true, expanded: next })
}

function toggleAlwaysOnTop() {
  const next = !companion.alwaysOnTop
  companion.alwaysOnTop = next
  void bridgeRef.value?.setCompanion({ alwaysOnTop: next })
}

// ---------------------------------------------------------------------------
// LLM 配置与对话状态
// ---------------------------------------------------------------------------
const LLM_STORAGE_KEY = 'webmcp_panel_llm_config'
function loadLlm() {
  try {
    return JSON.parse(localStorage.getItem(LLM_STORAGE_KEY) || '{}')
  } catch {
    return {}
  }
}
const savedLlm = loadLlm()
const llmConfig = reactive({
  baseUrl: savedLlm.baseUrl || 'https://api.openai.com/v1',
  apiKey: savedLlm.apiKey || '',
  model: savedLlm.model || 'gpt-4o-mini'
})
const llmCollapse = ref<string[]>([])

const chatInput = ref('')
const chatSending = ref(false)
let msgSeq = 1
const chatMessages = ref<ChatBubble[]>([
  {
    id: msgSeq++,
    role: 'system',
    content:
      '我是你的桌面 WebMCP 智能伙伴，默认置顶悬浮。点击「分步演示」可观看虚拟光标操作主界面；填入 OpenAI 兼容 API 后可直接用自然语言驱动页面。'
  }
])
const llmHistory: Array<Record<string, any>> = []

const webmcpBadgeText = computed(() => {
  const st = webmcpStatus.value
  if (!st) return 'WebMCP: 检测中'
  if (st.cdpDomainSupported) return 'WebMCP: 原生 CDP'
  if (st.jsApiNamespace) return `WebMCP: ${st.jsApiNamespace}`
  return 'WebMCP: 兼容模式'
})

const webmcpBadgeType = computed<'success' | 'info'>(() => {
  const st = webmcpStatus.value
  return st && (st.cdpDomainSupported || st.jsApiNamespace) ? 'success' : 'info'
})

const completedStepCount = computed(() => runState.steps.filter((s) => s.status === 'done').length)

function defaultArgsForSchema(schema?: Record<string, any>) {
  const props = schema?.properties || {}
  const sample: Record<string, any> = {}
  for (const [key, def] of Object.entries<any>(props)) {
    if (Array.isArray(def.enum) && def.enum.length > 0) {
      sample[key] = def.enum[0]
    } else if (def.type === 'integer' || def.type === 'number') {
      sample[key] = 1
    } else if (def.type === 'boolean') {
      sample[key] = false
    } else {
      sample[key] = ''
    }
  }
  return JSON.stringify(sample, null, 2)
}

function syncTools(list: WebMcpTool[], source: string) {
  tools.value = list || []
  toolsSource.value = source || 'none'
  for (const t of tools.value) {
    if (toolArgsMap[t.name] === undefined) {
      toolArgsMap[t.name] = defaultArgsForSchema(t.inputSchema)
    }
  }
}

function stepTagType(st: StepStatus): 'info' | 'warning' | 'primary' | 'success' | 'danger' {
  switch (st) {
    case 'waiting_confirm':
      return 'warning'
    case 'running':
      return 'primary'
    case 'done':
      return 'success'
    case 'failed':
    case 'aborted':
      return 'danger'
    default:
      return 'info'
  }
}

function stepStatusLabel(st: StepStatus) {
  switch (st) {
    case 'pending':
      return '等待执行'
    case 'waiting_confirm':
      return '等待确认'
    case 'running':
      return '执行中...'
    case 'done':
      return '已完成'
    case 'skipped':
      return '已跳过'
    case 'failed':
      return '失败'
    case 'aborted':
      return '已中止'
  }
}

function appendChat(role: ChatBubble['role'], content: string) {
  chatMessages.value.push({ id: msgSeq++, role, content })
}

function saveLlmConfig() {
  localStorage.setItem(LLM_STORAGE_KEY, JSON.stringify({ ...llmConfig }))
  llmCollapse.value = []
  appendChat('system', 'LLM 配置已保存。')
}

function navigateToUrl() {
  if (urlInput.value.trim()) {
    bridgeRef.value?.navigate(urlInput.value.trim())
  }
}

async function refreshTools() {
  if (!bridgeRef.value) return
  const resp = await bridgeRef.value.getTools(true)
  syncTools(resp.tools, resp.source)
}

async function runSingleTool(tool: WebMcpTool) {
  let args: Record<string, any> = {}
  const raw = (toolArgsMap[tool.name] || '').trim()
  try {
    args = raw ? JSON.parse(raw) : {}
  } catch (e: any) {
    toolResultMap[tool.name] = { ok: false, text: `JSON 参数格式错误: ${e.message}` }
    return
  }

  runningToolName.value = tool.name
  try {
    const [step] = await executeSteps(`手动执行 ${tool.name}`, [
      { name: tool.name, arguments: args, label: JSON.stringify(args), timeoutMs: 45000 }
    ])
    if (!step) return
    if (step.status === 'done') {
      toolResultMap[tool.name] = {
        ok: true,
        text: `(${step.elapsedMs}ms)\n${JSON.stringify(step.result?.data, null, 2)}`
      }
    } else if (step.status === 'skipped' || step.status === 'aborted') {
      toolResultMap[tool.name] = {
        ok: true,
        text: step.status === 'skipped' ? '已跳过' : '已中止'
      }
    } else {
      toolResultMap[tool.name] = { ok: false, text: `执行失败: ${step.error}` }
    }
  } finally {
    runningToolName.value = null
  }
}

async function runDemoSequence() {
  const names = new Set(tools.value.map((t) => t.name))
  if (!names.has('add_todo') || !names.has('toggle_todo') || !names.has('set_theme')) {
    appendChat('system', '当前主页面不是内置 Demo 页，无法运行默认分步演示。')
    return
  }
  const steps = [
    {
      name: 'add_todo',
      arguments: { title: '通过后端 API 落库的新任务', priority: 'high' },
      label: '输入任务 → 展开下拉选高优先级 → 调 POST /demo-api/todos',
      timeoutMs: 30000
    },
    {
      name: 'toggle_todo',
      arguments: { id: 1 },
      label: '勾选任务 #1 → 调 POST /demo-api/todos/1/toggle 同步',
      timeoutMs: 30000
    },
    ...(names.has('generate_summary_report')
      ? [
          {
            name: 'generate_summary_report',
            arguments: {},
            label: '发起后端异步报告任务 → 实时轮询进度至 100%',
            timeoutMs: 45000
          }
        ]
      : []),
    {
      name: 'set_theme',
      arguments: { theme: 'light' },
      label: '点击切换按钮平滑过渡至亮色主题',
      timeoutMs: 15000
    }
  ]
  await executeSteps('内置 4 步异步 WebMCP 演示', steps)
}

async function sendChat() {
  const text = chatInput.value.trim()
  if (!text || chatSending.value) return
  if (!llmConfig.baseUrl || !llmConfig.apiKey || !llmConfig.model) {
    llmCollapse.value = ['llm']
    appendChat('system', '请先展开上方「LLM 接口配置」并填入 Base URL、API Key 与 Model。')
    return
  }

  chatInput.value = ''
  chatSending.value = true
  llmHistory.push({ role: 'user', content: text })
  appendChat('user', text)

  const openaiTools = tools.value.map((t) => ({
    type: 'function',
    function: {
      name: t.name,
      description: t.description || '',
      parameters: t.inputSchema || { type: 'object', properties: {} }
    }
  }))

  const endpoint = `${llmConfig.baseUrl.replace(/\/$/, '')}/chat/completions`

  try {
    for (let round = 0; round < 5; round++) {
      const res = await fetch(endpoint, {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          Authorization: `Bearer ${llmConfig.apiKey}`
        },
        body: JSON.stringify({
          model: llmConfig.model,
          messages: [
            {
              role: 'system',
              content:
                '你是悬浮在桌面上的 WebMCP AI 伙伴。你可以调用主窗口网页注册的 WebMCP 工具完成用户任务，并用简洁中文回复。'
            },
            ...llmHistory
          ],
          ...(openaiTools.length > 0 ? { tools: openaiTools } : {})
        })
      })

      if (!res.ok) {
        const errText = await res.text()
        throw new Error(`LLM HTTP ${res.status}: ${errText}`)
      }

      const data = await res.json()
      const message = data.choices?.[0]?.message
      if (!message) throw new Error('LLM returned empty message')
      llmHistory.push(message)

      if (message.tool_calls && message.tool_calls.length > 0) {
        const stepDefs = message.tool_calls.map((tc: any) => {
          let fnArgs: Record<string, any> = {}
          try {
            fnArgs = tc.function?.arguments ? JSON.parse(tc.function.arguments) : {}
          } catch {}
          return {
            toolCallId: tc.id,
            name: tc.function?.name || '',
            arguments: fnArgs,
            label: `${tc.function?.name}(${JSON.stringify(fnArgs)})`,
            timeoutMs: 45000
          }
        })

        const executed = await executeSteps('AI 计划执行步骤', stepDefs, (step) => {
          if (step.status === 'done') {
            appendChat(
              'tool',
              `✓ ${step.name} (${step.elapsedMs}ms) -> ${JSON.stringify(
                step.result?.data?.output ?? step.result?.data
              )}`
            )
          } else if (step.status === 'skipped') {
            appendChat('tool', `↷ 已跳过 ${step.name}`)
          } else if (step.status === 'failed') {
            appendChat('tool', `✗ ${step.name} 失败: ${step.error}`)
          }
        })

        for (const step of executed) {
          llmHistory.push({
            role: 'tool',
            tool_call_id: step.toolCallId,
            content:
              step.status === 'done'
                ? JSON.stringify(step.result?.data)
                : JSON.stringify({ status: step.status, error: step.error || 'skipped or aborted' })
          })
        }

        if (executed.some((s) => s.status === 'aborted')) {
          appendChat('system', '已按用户要求中止剩余步骤。')
          break
        }
        continue
      }

      appendChat('assistant', message.content || '(无文本回复)')
      break
    }
  } catch (err: any) {
    appendChat('system', `请求失败: ${err?.message || err}`)
  } finally {
    chatSending.value = false
  }
}

let unsub: (() => void) | null = null

onMounted(async () => {
  try {
    const client = await WebMcpBridgeClient.connect()
    bridgeRef.value = client
    connected.value = 'ok'

    unsub = client.subscribe((evt) => {
      if (evt.type === 'page_changed') {
        pageTitle.value = evt.payload.title || evt.payload.url
        urlInput.value = evt.payload.url || ''
      } else if (evt.type === 'companion_changed') {
        Object.assign(companion, evt.payload)
      } else if (evt.type === 'status_changed') {
        webmcpStatus.value = evt.payload
      } else if (evt.type === 'tools_changed') {
        syncTools(evt.payload.tools, evt.payload.source)
      }
    })

    const health = await client.health()
    webmcpStatus.value = health.webmcp
    if (health.companion) {
      Object.assign(companion, health.companion)
    }

    const toolsResp = await client.getTools(true)
    syncTools(toolsResp.tools, toolsResp.source)
  } catch (err: any) {
    connected.value = 'err'
    pageTitle.value = `连接宿主失败: ${err?.message || err}`
  }
})

onBeforeUnmount(() => {
  unsub?.()
  bridgeRef.value?.close()
})
</script>

<template>
  <!-- 形态 1：默认收起为 88x88 置顶 2D 头像球（单击展开对话框，按住自由拖动） -->
  <div
    v-if="!companion.expanded"
    id="companionOrb"
    class="orb-stage"
    title="单击展开 AI 伙伴对话框 · 按住拖动到任意位置"
    @pointerdown="(e) => startWindowDrag(e, true)"
    @dblclick="toggleExpanded(true)"
  >
    <CompanionAvatar :busy="isBusy" :tool-count="tools.length" />
  </div>

  <!-- 形态 2：点击头像原地展开的悬浮对话框（默认置顶、顶部可拖拽、可缩回头像） -->
  <div v-else id="companionDialog" class="dialog-shell">
    <header class="topbar">
      <!-- 顶部可拖拽栏 -->
      <div class="drag-header" @pointerdown="(e) => startWindowDrag(e, false)">
        <div class="brand">
          <CompanionAvatar :busy="isBusy" compact />
          <div class="brand-text">
            <span class="brand-name">AI 伙伴</span>
            <span class="conn-dot" :class="connected" />
          </div>
        </div>

        <div class="header-controls">
          <el-button
            id="showMainBtn"
            size="small"
            plain
            :icon="Monitor"
            title="恢复并置前显示主窗口 (Cmd/Ctrl + 1)"
            @click="bridgeRef?.pageAction('show')"
          >
            主窗
          </el-button>
          <el-button
            id="pinBtn"
            size="small"
            :type="companion.alwaysOnTop ? 'primary' : 'default'"
            :plain="!companion.alwaysOnTop"
            :icon="Paperclip"
            title="切换窗口置顶 (Always on Top)"
            @click="toggleAlwaysOnTop"
          >
            {{ companion.alwaysOnTop ? '已置顶' : '置顶' }}
          </el-button>
          <el-button
            id="collapseBtn"
            size="small"
            :icon="Minus"
            circle
            title="收起为 2D 头像 (Cmd/Ctrl + \)"
            @click="toggleExpanded(false)"
          />
        </div>
      </div>

      <div class="nav-row">
        <el-button
          size="small"
          :icon="ArrowLeft"
          circle
          title="主界面后退"
          @click="bridgeRef?.pageAction('back')"
        />
        <el-button
          size="small"
          :icon="Refresh"
          circle
          title="刷新主界面"
          @click="bridgeRef?.pageAction('reload')"
        />
        <el-input
          v-model="urlInput"
          size="small"
          placeholder="输入主界面 URL，回车跳转..."
          @keyup.enter="navigateToUrl"
        />
        <el-button
          size="small"
          :icon="Setting"
          circle
          title="主界面 DevTools (F12)"
          @click="bridgeRef?.pageAction('devtools')"
        />
      </div>

      <div class="status-strip">
        <span class="ellipsis">{{ pageTitle }}</span>
        <el-tag :type="webmcpBadgeType" size="small" effect="dark" round>
          {{ webmcpBadgeText }}
        </el-tag>
      </div>

      <!-- 全局分步节奏栏 -->
      <div class="pacing-bar">
        <div class="pacing-item">
          <span class="pacing-label">模式</span>
          <el-select id="execModeSelect" v-model="execMode" size="small" style="width: 102px">
            <el-option label="自动分步" value="auto" />
            <el-option label="逐步确认" value="manual" />
          </el-select>
        </div>
        <div class="pacing-item">
          <span class="pacing-label">步间间隔</span>
          <el-select
            v-model="stepDelayMs"
            size="small"
            :disabled="execMode === 'manual'"
            style="width: 112px"
          >
            <el-option label="1.2s (推荐)" :value="1200" />
            <el-option label="2.0s (慢速)" :value="2000" />
            <el-option label="0.6s (较快)" :value="600" />
            <el-option label="0s (即时)" :value="0" />
          </el-select>
        </div>
      </div>
    </header>

    <!-- 实时步骤执行队列 -->
    <section v-if="runState.visible" class="step-runner">
      <div class="step-runner-head">
        <span class="step-runner-title">
          {{ runState.title }}
          <template v-if="runState.running">
            ({{ Math.min(runState.currentIndex + 1, runState.steps.length) }}/{{ runState.steps.length }})
          </template>
          <template v-else>
            (完成 {{ completedStepCount }}/{{ runState.steps.length }})
          </template>
        </span>
        <div class="step-runner-actions">
          <el-button
            v-if="runState.running && runState.manualMode"
            size="small"
            type="primary"
            plain
            @click="continueAllAuto"
          >
            全部继续
          </el-button>
          <el-button
            v-if="runState.running"
            size="small"
            type="danger"
            plain
            @click="abort"
          >
            中止
          </el-button>
          <el-button
            v-if="!runState.running"
            size="small"
            :icon="Close"
            circle
            @click="closePanel"
          />
        </div>
      </div>

      <el-scrollbar max-height="200px">
        <div class="step-list">
          <div
            v-for="(step, idx) in runState.steps"
            :key="idx"
            class="step-card"
            :class="step.status"
          >
            <div class="step-top">
              <span class="step-name">
                步骤 {{ idx + 1 }} · <code>{{ step.name }}</code>
              </span>
              <el-tag :type="stepTagType(step.status)" size="small" effect="plain">
                {{
                  step.status === 'done' && step.elapsedMs != null
                    ? `已完成 (${step.elapsedMs}ms)`
                    : stepStatusLabel(step.status)
                }}
              </el-tag>
            </div>
            <div class="step-desc">{{ step.label || JSON.stringify(step.arguments) }}</div>

            <div v-if="step.status === 'waiting_confirm'" class="step-controls">
              <el-button size="small" type="primary" :icon="CaretRight" @click="decide('run')">
                执行此步
              </el-button>
              <el-button size="small" @click="decide('skip')">跳过</el-button>
            </div>

            <el-progress
              v-if="step.countdownProgress > 0 && step.status === 'pending'"
              :percentage="step.countdownProgress"
              :show-text="false"
              :stroke-width="3"
            />
          </div>
        </div>
      </el-scrollbar>
    </section>

    <!-- 主内容标签页 -->
    <el-tabs v-model="activeTab" stretch class="panel-tabs">
      <el-tab-pane :label="`WebMCP 工具 (${tools.length})`" name="tools">
        <div class="tab-pane-body">
          <div class="section-bar">
            <span class="muted">来源: {{ toolsSource }}</span>
            <div class="btn-group">
              <el-button
                id="demoSequenceBtn"
                size="small"
                type="primary"
                :icon="VideoPlay"
                @click="runDemoSequence"
              >
                分步演示
              </el-button>
              <el-button size="small" :icon="Refresh" @click="refreshTools">刷新</el-button>
            </div>
          </div>

          <el-scrollbar class="flex-scroll">
            <el-empty
              v-if="tools.length === 0"
              description="当前主界面尚未注册 WebMCP 工具"
              :image-size="60"
            />
            <div v-else class="tools-list">
              <el-card v-for="tool in tools" :key="tool.name" shadow="never" class="tool-card">
                <div class="tool-head">
                  <code class="tool-name">{{ tool.name }}</code>
                  <el-button
                    size="small"
                    type="primary"
                    :loading="runningToolName === tool.name"
                    @click="runSingleTool(tool)"
                  >
                    执行
                  </el-button>
                </div>
                <p class="tool-desc">{{ tool.description || '无描述' }}</p>
                <el-input
                  v-model="toolArgsMap[tool.name]"
                  type="textarea"
                  :rows="3"
                  class="mono-input"
                />
                <pre
                  v-if="toolResultMap[tool.name]"
                  class="tool-result"
                  :class="{ error: !toolResultMap[tool.name]?.ok }"
                >{{ toolResultMap[tool.name]?.text }}</pre>
              </el-card>
            </div>
          </el-scrollbar>
        </div>
      </el-tab-pane>

      <el-tab-pane label="AI 对话调用" name="chat">
        <div class="tab-pane-body">
          <el-collapse v-model="llmCollapse" class="llm-collapse">
            <el-collapse-item title="LLM 接口配置（OpenAI 兼容）" name="llm">
              <el-form label-position="top" size="small">
                <el-form-item label="Base URL">
                  <el-input v-model="llmConfig.baseUrl" placeholder="https://api.openai.com/v1" />
                </el-form-item>
                <el-form-item label="API Key">
                  <el-input v-model="llmConfig.apiKey" type="password" show-password placeholder="sk-..." />
                </el-form-item>
                <el-form-item label="Model">
                  <el-input v-model="llmConfig.model" placeholder="gpt-4o-mini" />
                </el-form-item>
                <el-button type="primary" size="small" @click="saveLlmConfig">保存配置</el-button>
              </el-form>
            </el-collapse-item>
          </el-collapse>

          <el-scrollbar class="flex-scroll">
            <div class="chat-messages">
              <div
                v-for="msg in chatMessages"
                :key="msg.id"
                class="msg"
                :class="msg.role"
              >
                {{ msg.content }}
              </div>
            </div>
          </el-scrollbar>

          <div class="chat-input-row">
            <el-input
              v-model="chatInput"
              placeholder="输入指令驱动主界面..."
              :disabled="chatSending"
              @keyup.enter="sendChat"
            />
            <el-button
              type="primary"
              :icon="Promotion"
              :loading="chatSending"
              @click="sendChat"
            >
              发送
            </el-button>
          </div>
        </div>
      </el-tab-pane>
    </el-tabs>
  </div>
</template>

<style>
html,
body,
#app {
  margin: 0;
  padding: 0;
  width: 100%;
  height: 100%;
  overflow: hidden;
  background: transparent !important;
  color: var(--el-text-color-primary);
  font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
}
</style>

<style scoped>
.orb-stage {
  width: 100vw;
  height: 100vh;
  display: flex;
  align-items: center;
  justify-content: center;
  cursor: grab;
  background: radial-gradient(circle at center, rgba(30, 41, 59, 0.92) 0%, rgba(15, 23, 42, 0.96) 100%);
  border-radius: 22px;
  border: 1.5px solid rgba(96, 165, 250, 0.45);
  box-sizing: border-box;
  user-select: none;
}
.orb-stage:active {
  cursor: grabbing;
}

.dialog-shell {
  display: flex;
  flex-direction: column;
  width: 100vw;
  height: 100vh;
  border-radius: 14px;
  overflow: hidden;
  border: 1px solid var(--el-border-color);
  background: var(--el-bg-color-page);
  box-sizing: border-box;
}
.topbar {
  padding: 10px 12px;
  border-bottom: 1px solid var(--el-border-color);
  background: var(--el-bg-color);
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.drag-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  cursor: grab;
  user-select: none;
}
.drag-header:active {
  cursor: grabbing;
}
.brand {
  display: flex;
  align-items: center;
  gap: 8px;
}
.brand-text {
  display: flex;
  align-items: center;
  gap: 6px;
}
.brand-name {
  font-weight: 600;
  font-size: 13px;
}
.header-controls {
  display: flex;
  align-items: center;
  gap: 6px;
}
.conn-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--el-color-info);
}
.conn-dot.ok {
  background: var(--el-color-success);
}
.conn-dot.err {
  background: var(--el-color-danger);
}
.nav-row {
  display: flex;
  align-items: center;
  gap: 6px;
}
.status-strip {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.ellipsis {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.pacing-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding-top: 6px;
  border-top: 1px solid var(--el-border-color-lighter);
}
.pacing-item {
  display: flex;
  align-items: center;
  gap: 6px;
}
.pacing-label {
  font-size: 11px;
  color: var(--el-text-color-secondary);
}

.step-runner {
  padding: 10px 12px;
  border-bottom: 1px solid var(--el-border-color);
  background: var(--el-bg-color-overlay);
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.step-runner-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.step-runner-title {
  font-size: 12px;
  font-weight: 600;
  color: var(--el-color-primary-light-3);
}
.step-runner-actions {
  display: flex;
  gap: 6px;
}
.step-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.step-card {
  border: 1px solid var(--el-border-color);
  border-radius: 8px;
  padding: 8px 10px;
  background: var(--el-bg-color);
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.step-card.running {
  border-color: var(--el-color-primary);
}
.step-card.waiting_confirm {
  border-color: var(--el-color-warning);
}
.step-card.done {
  border-color: var(--el-color-success);
}
.step-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.step-name {
  font-size: 12px;
  font-weight: 600;
}
.step-name code {
  color: var(--el-color-primary-light-3);
}
.step-desc {
  font-size: 11px;
  color: var(--el-text-color-secondary);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.step-controls {
  display: flex;
  gap: 6px;
}

.panel-tabs {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
}
.panel-tabs :deep(.el-tabs__header) {
  margin: 0;
  background: var(--el-bg-color);
}
.panel-tabs :deep(.el-tabs__content) {
  flex: 1;
  min-height: 0;
}
.panel-tabs :deep(.el-tab-pane) {
  height: 100%;
}
.tab-pane-body {
  height: 100%;
  display: flex;
  flex-direction: column;
  padding: 12px;
  gap: 10px;
  box-sizing: border-box;
}
.section-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.btn-group {
  display: flex;
  gap: 6px;
}
.muted {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.flex-scroll {
  flex: 1;
  min-height: 0;
}
.tools-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-right: 4px;
}
.tool-card :deep(.el-card__body) {
  padding: 12px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.tool-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}
.tool-name {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-weight: 600;
  color: var(--el-color-primary-light-3);
}
.tool-desc {
  margin: 0;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.mono-input :deep(textarea) {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-size: 11px;
}
.tool-result {
  margin: 0;
  padding: 8px;
  border-radius: 6px;
  background: var(--el-fill-color-darker);
  border: 1px solid var(--el-border-color-lighter);
  color: var(--el-color-success);
  font-size: 11px;
  max-height: 130px;
  overflow: auto;
  white-space: pre-wrap;
}
.tool-result.error {
  color: var(--el-color-danger);
}
.llm-collapse :deep(.el-collapse-item__header) {
  font-size: 12px;
  height: 36px;
  padding: 0 10px;
}
.llm-collapse :deep(.el-collapse-item__content) {
  padding: 10px;
}
.chat-messages {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-right: 4px;
}
.msg {
  padding: 9px 11px;
  border-radius: 10px;
  font-size: 12px;
  line-height: 1.5;
  white-space: pre-wrap;
  word-break: break-word;
}
.msg.user {
  align-self: flex-end;
  max-width: 90%;
  background: rgba(64, 158, 255, 0.18);
  border: 1px solid rgba(64, 158, 255, 0.35);
}
.msg.assistant {
  align-self: flex-start;
  max-width: 95%;
  background: var(--el-bg-color);
  border: 1px solid var(--el-border-color);
}
.msg.tool {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-size: 11px;
  color: var(--el-color-primary-light-3);
  background: var(--el-fill-color-dark);
  border: 1px dashed var(--el-border-color);
}
.msg.system {
  color: var(--el-text-color-secondary);
  border: 1px dashed var(--el-border-color);
}
.chat-input-row {
  display: flex;
  gap: 8px;
}
</style>
