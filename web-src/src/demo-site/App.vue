<script setup lang="ts">
import { nextTick, onMounted, ref } from 'vue'
import { DataAnalysis, Loading, Moon, Plus, Sunny } from '@element-plus/icons-vue'
import AiCursorOverlay from '../components/AiCursorOverlay.vue'
import { sleep, useAiCursor } from '../shared/useAiCursor'

type Priority = 'low' | 'medium' | 'high'
type ThemeMode = 'dark' | 'light'

interface TodoItem {
  id: number
  title: string
  priority: Priority
  done: boolean
}

interface ReportSummary {
  total: number
  completed: number
  pending: number
  highPriority: number
  completionRate: string
}

interface ReportJob {
  jobId: string
  status: 'running' | 'completed'
  progress: number
  stage: string
  summary: ReportSummary | null
}

const todos = ref<TodoItem[]>([])
const loadingList = ref(false)
const addingTodo = ref(false)
const togglingId = ref<number | null>(null)

const reportRunning = ref(false)
const reportJob = ref<ReportJob | null>(null)

const todoInputText = ref('')
const todoPriority = ref<Priority>('medium')
const theme = ref<ThemeMode>('dark')
const highlightedId = ref<number | null>(null)
const enteringId = ref<number | null>(null)

const apiBadgeText = ref('检测 WebMCP API 中...')
const apiBadgeType = ref<'info' | 'success' | 'warning'>('info')
const uaText = ref('Chromium 检测中...')
const toolCount = ref(0)
const logs = ref<string[]>(['正在连接 /demo-api 后端...'])

const todoInputWrapRef = ref<HTMLElement | null>(null)
const priorityWrapRef = ref<HTMLElement | null>(null)
const addBtnWrapRef = ref<HTMLElement | null>(null)
const themeBtnWrapRef = ref<HTMLElement | null>(null)
const reportBtnWrapRef = ref<HTMLElement | null>(null)
const todoListRef = ref<HTMLElement | null>(null)

const { showToast, scheduleFade, moveCursorTo, aiClick, aiType } = useAiCursor()

const priorityLabelMap: Record<Priority, string> = {
  high: '高优先级',
  medium: '中优先级',
  low: '低优先级'
}

function appendLog(msg: string) {
  const ts = new Date().toLocaleTimeString()
  logs.value.unshift(`[${ts}] ${msg}`)
}

function applyTheme(next: ThemeMode) {
  theme.value = next
  document.documentElement.classList.toggle('dark', next === 'dark')
  document.documentElement.setAttribute('data-theme', next)
}

function triggerHighlight(id: number, isNew = false) {
  highlightedId.value = id
  if (isNew) enteringId.value = id
  setTimeout(() => {
    if (highlightedId.value === id) highlightedId.value = null
    if (enteringId.value === id) enteringId.value = null
  }, 1400)
}

function priorityTagType(p: Priority) {
  if (p === 'high') return 'danger'
  if (p === 'medium') return 'warning'
  return 'success'
}

// ---------------------------------------------------------------------------
// 真实异步业务接口调用（/demo-api/* -> Rust axum 后端）
// ---------------------------------------------------------------------------
async function apiFetchTodos(): Promise<TodoItem[]> {
  loadingList.value = true
  try {
    const res = await fetch('/demo-api/todos')
    const data = await res.json()
    if (!res.ok || !data.ok) throw new Error(data.error || `HTTP ${res.status}`)
    todos.value = data.todos
    return data.todos
  } finally {
    loadingList.value = false
  }
}

async function apiCreateTodo(
  title: string,
  priority: Priority,
  simulateError = false
): Promise<{ item: TodoItem; serverLatencyMs: number }> {
  addingTodo.value = true
  try {
    const res = await fetch('/demo-api/todos', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ title, priority, simulateError })
    })
    const data = await res.json()
    if (!res.ok || !data.ok) {
      throw new Error(data.error || `HTTP ${res.status}`)
    }
    todos.value.push(data.item)
    todoInputText.value = ''
    triggerHighlight(data.item.id, true)
    return { item: data.item, serverLatencyMs: data.serverLatencyMs }
  } finally {
    addingTodo.value = false
  }
}

async function apiToggleTodo(
  id: number
): Promise<{ item: TodoItem; serverLatencyMs: number }> {
  togglingId.value = id
  try {
    const res = await fetch(`/demo-api/todos/${id}/toggle`, { method: 'POST' })
    const data = await res.json()
    if (!res.ok || !data.ok) {
      throw new Error(data.error || `HTTP ${res.status}`)
    }
    const target = todos.value.find((t) => t.id === id)
    if (target) {
      target.done = data.item.done
    }
    triggerHighlight(id)
    return { item: data.item, serverLatencyMs: data.serverLatencyMs }
  } finally {
    togglingId.value = null
  }
}

async function apiRunAsyncReport(): Promise<ReportJob> {
  reportRunning.value = true
  try {
    const startRes = await fetch('/demo-api/reports', { method: 'POST' })
    const startData = await startRes.json()
    if (!startRes.ok || !startData.ok) {
      throw new Error(startData.error || `HTTP ${startRes.status}`)
    }
    let current: ReportJob = startData.job
    reportJob.value = current
    appendLog(`发起异步报告任务 ${current.jobId} -> ${current.stage}`)

    // 真实轮询后端长任务进度，直到 status === 'completed'
    while (current.status !== 'completed') {
      showToast(`异步报告 ${current.progress}%：${current.stage}`, 'running')
      await sleep(320)
      const pollRes = await fetch(`/demo-api/reports/${current.jobId}`)
      const pollData = await pollRes.json()
      if (!pollRes.ok || !pollData.ok) {
        throw new Error(pollData.error || `HTTP ${pollRes.status}`)
      }
      current = pollData.job
      reportJob.value = current
    }
    return current
  } finally {
    reportRunning.value = false
  }
}

async function addTodoManual() {
  const title = todoInputText.value.trim()
  if (!title || addingTodo.value) return
  try {
    const { item, serverLatencyMs } = await apiCreateTodo(title, todoPriority.value)
    appendLog(`POST /demo-api/todos (${serverLatencyMs}ms) -> #${item.id} "${item.title}"`)
  } catch (err: any) {
    appendLog(`保存失败: ${err?.message || err}`)
  }
}

async function toggleTodoManual(item: TodoItem) {
  if (togglingId.value !== null) return
  try {
    const { item: updated, serverLatencyMs } = await apiToggleTodo(item.id)
    appendLog(`POST /demo-api/todos/${item.id}/toggle (${serverLatencyMs}ms) -> done=${updated.done}`)
  } catch (err: any) {
    appendLog(`状态同步失败: ${err?.message || err}`)
  }
}

async function runReportManual() {
  if (reportRunning.value) return
  try {
    const finished = await apiRunAsyncReport()
    appendLog(`异步报告 ${finished.jobId} 完成: ${JSON.stringify(finished.summary)}`)
    showToast(`异步报告完成（完成率 ${finished.summary?.completionRate}）`, 'done', 1800)
  } catch (err: any) {
    appendLog(`报告生成失败: ${err?.message || err}`)
  }
}

function toggleThemeManual() {
  const next: ThemeMode = theme.value === 'dark' ? 'light' : 'dark'
  applyTheme(next)
  appendLog(`切换主题 -> ${next}`)
}

// ---------------------------------------------------------------------------
// 注册 WebMCP 工具（前端可视化交互 + 真实后端异步接口调用闭环）
// ---------------------------------------------------------------------------
function registerWebMcpTools() {
  const chromeMatch = navigator.userAgent.match(/Chrome\/([\d.]+)/)
  uaText.value = chromeMatch ? `Chromium ${chromeMatch[1]}` : navigator.userAgent

  const toolDefinitions = [
    {
      name: 'list_todos',
      description: '调用后端 GET /demo-api/todos 获取最新待办列表。',
      inputSchema: { type: 'object', properties: {} },
      execute: async () => {
        showToast('AI 正在请求 GET /demo-api/todos...', 'running')
        if (todoListRef.value) {
          await moveCursorTo(todoListRef.value, '拉取服务端待办')
        }
        const latest = await apiFetchTodos()
        appendLog(`Tool list_todos -> GET /demo-api/todos (${latest.length} 条)`)
        showToast(`已从后端同步 ${latest.length} 条待办`, 'done', 1400)
        scheduleFade(1200)
        return {
          content: [{ type: 'text', text: JSON.stringify(latest) }],
          todos: latest
        }
      }
    },
    {
      name: 'add_todo',
      description: '通过输入框与优先级下拉框提交 POST /demo-api/todos 新增待办（支持 simulateError 测试失败链路）。',
      inputSchema: {
        type: 'object',
        properties: {
          title: { type: 'string', description: '任务标题' },
          priority: { type: 'string', enum: ['low', 'medium', 'high'], description: '优先级' },
          simulateError: { type: 'boolean', description: '设为 true 可模拟后端 500 错误' }
        },
        required: ['title']
      },
      execute: async (input: Record<string, any> = {}) => {
        const title = String(input.title || '').trim()
        if (!title) throw new Error('title is required')
        const priority: Priority = ['low', 'medium', 'high'].includes(input.priority)
          ? input.priority
          : 'medium'
        const simulateError = Boolean(input.simulateError)

        showToast(`AI 正在输入任务：${title}`, 'running')
        if (todoInputWrapRef.value) {
          await aiType(todoInputWrapRef.value, title, (partial) => {
            todoInputText.value = partial
          })
        } else {
          todoInputText.value = title
        }

        if (todoPriority.value !== priority) {
          const targetLabel = priorityLabelMap[priority]
          const selectTrigger =
            priorityWrapRef.value?.querySelector<HTMLElement>('.el-select__wrapper') ||
            priorityWrapRef.value

          if (selectTrigger) {
            await aiClick(selectTrigger, '展开优先级下拉框')
            selectTrigger.click()
            await nextTick()
            await sleep(280)

            const optionItems = Array.from(
              document.querySelectorAll<HTMLElement>('.ai-priority-popper .el-select-dropdown__item')
            )
            const matchedOption = optionItems.find((el) => el.textContent?.trim() === targetLabel)

            if (matchedOption) {
              await aiClick(matchedOption, `点击「${targetLabel}」`)
              matchedOption.click()
              await nextTick()
              await sleep(220)
            } else {
              todoPriority.value = priority
              await sleep(180)
            }
          } else {
            todoPriority.value = priority
          }
        }

        if (addBtnWrapRef.value) {
          await aiClick(addBtnWrapRef.value, '提交 POST /demo-api/todos')
        }
        showToast('正在等待后端接口保存待办...', 'running')
        const { item, serverLatencyMs } = await apiCreateTodo(title, priority, simulateError)

        appendLog(
          `Tool add_todo -> POST /demo-api/todos (${serverLatencyMs}ms) #${item.id} "${item.title}"`
        )
        showToast(`后端已保存 #${item.id}（${serverLatencyMs}ms）`, 'done', 1600)
        scheduleFade(1500)
        return {
          content: [{ type: 'text', text: JSON.stringify(item) }],
          item,
          serverLatencyMs
        }
      }
    },
    {
      name: 'toggle_todo',
      description: '点击目标待办复选框并调用 POST /demo-api/todos/{id}/toggle 同步完成状态。',
      inputSchema: {
        type: 'object',
        properties: {
          id: { type: 'integer', description: '任务 ID' }
        },
        required: ['id']
      },
      execute: async (input: Record<string, any> = {}) => {
        const id = Number(input.id)
        const existing = todos.value.find((t) => t.id === id)
        if (!existing) throw new Error(`Todo #${input.id} not found`)

        showToast(`AI 正在点击任务 #${id} 并同步后端...`, 'running')
        await nextTick()
        const checkboxEl = todoListRef.value?.querySelector<HTMLElement>(
          `[data-todo-id="${id}"] .el-checkbox__inner`
        )
        if (checkboxEl) {
          await aiClick(checkboxEl, `勾选任务 #${id}`)
        }
        const { item, serverLatencyMs } = await apiToggleTodo(id)

        appendLog(
          `Tool toggle_todo -> POST /demo-api/todos/${id}/toggle (${serverLatencyMs}ms) done=${item.done}`
        )
        showToast(`任务 #${id} 已同步（${serverLatencyMs}ms）`, 'done', 1600)
        scheduleFade(1500)
        return {
          content: [{ type: 'text', text: JSON.stringify(item) }],
          item,
          serverLatencyMs
        }
      }
    },
    {
      name: 'generate_summary_report',
      description: '发起后端多阶段异步任务（POST /demo-api/reports）并轮询进度直至返回最终统计报告。',
      inputSchema: { type: 'object', properties: {} },
      execute: async () => {
        showToast('AI 准备发起后端异步统计报告...', 'running')
        if (reportBtnWrapRef.value) {
          await aiClick(reportBtnWrapRef.value, '点击「生成异步报告」')
        }
        const finished = await apiRunAsyncReport()
        appendLog(
          `Tool generate_summary_report -> ${finished.jobId} 完成: ${JSON.stringify(finished.summary)}`
        )
        showToast(`异步报告完成（完成率 ${finished.summary?.completionRate}）`, 'done', 1800)
        scheduleFade(1500)
        return {
          content: [{ type: 'text', text: JSON.stringify(finished) }],
          job: finished
        }
      }
    },
    {
      name: 'set_theme',
      description: '点击主题切换按钮，平滑切换页面的亮色或暗色主题。',
      inputSchema: {
        type: 'object',
        properties: {
          theme: { type: 'string', enum: ['light', 'dark'], description: '目标主题' }
        },
        required: ['theme']
      },
      execute: async (input: Record<string, any> = {}) => {
        const next: ThemeMode = input.theme === 'light' ? 'light' : 'dark'
        const label = next === 'light' ? '亮色' : '暗色'
        showToast(`AI 正在点击「切换主题」-> ${label}`, 'running')
        if (themeBtnWrapRef.value) {
          await aiClick(themeBtnWrapRef.value, `切换为${label}主题`)
        }
        applyTheme(next)
        appendLog(`Tool set_theme -> ${next}`)
        showToast(`主题已切换为${label}`, 'done', 1600)
        scheduleFade(1500)
        return {
          content: [{ type: 'text', text: `Theme set to ${next}` }],
          theme: next
        }
      }
    }
  ]

  const mc = document.modelContext || navigator.modelContext || null
  const ns = document.modelContext
    ? 'document.modelContext'
    : navigator.modelContext
      ? 'navigator.modelContext'
      : null

  window.__WEBMCP_TOOL_REGISTRY__ = []
  window.__WEBMCP_TOOL_EXECUTORS__ = {}

  let registeredNative = 0
  for (const tool of toolDefinitions) {
    window.__WEBMCP_TOOL_REGISTRY__.push({
      name: tool.name,
      description: tool.description,
      inputSchema: tool.inputSchema
    })
    window.__WEBMCP_TOOL_EXECUTORS__[tool.name] = tool.execute

    if (mc && typeof mc.registerTool === 'function') {
      try {
        mc.registerTool({
          name: tool.name,
          description: tool.description,
          inputSchema: tool.inputSchema,
          execute: tool.execute
        })
        registeredNative += 1
      } catch (err: any) {
        appendLog(`Native registerTool(${tool.name}) warning: ${err?.message || err}`)
      }
    }
  }

  toolCount.value = toolDefinitions.length
  if (ns && registeredNative > 0) {
    apiBadgeText.value = `原生 WebMCP 已启用 (${ns})`
    apiBadgeType.value = 'success'
    appendLog(`成功通过原生 ${ns}.registerTool 注册 ${registeredNative} 个工具`)
  } else if (ns) {
    apiBadgeText.value = `检测到 ${ns}（兼容模式）`
    apiBadgeType.value = 'warning'
  } else {
    apiBadgeText.value = '未检测到原生 modelContext（使用兼容注册表）'
    apiBadgeType.value = 'warning'
    appendLog('未检测到原生 modelContext，已注册兼容工具表')
  }
}

onMounted(async () => {
  applyTheme('dark')
  registerWebMcpTools()
  try {
    const initial = await apiFetchTodos()
    appendLog(`已从后端 GET /demo-api/todos 加载 ${initial.length} 条待办`)
  } catch (err: any) {
    appendLog(`初始加载待办失败: ${err?.message || err}`)
  }
})
</script>

<template>
  <div class="page-shell">
    <div class="container">
      <el-card shadow="never" class="hero-card">
        <h1>WebMCP Browser Shell — Vue 3 + Element Plus 主界面</h1>
        <p class="subtitle">
          默认以 <code>main_only</code> 无顶栏模式启动。所有操作均接入 Rust 后端真实异步接口（<code>/demo-api/*</code>），AI 会在页面中可视化模拟点击、展示真实 Loading 与异步进度，待接口完成后返回结构化结果。
        </p>

        <div class="badges">
          <el-tag id="apiBadge" :type="apiBadgeType" effect="dark" round>
            {{ apiBadgeText }}
          </el-tag>
          <el-tag type="info" effect="plain" round>{{ uaText }}</el-tag>
          <el-tag type="primary" effect="plain" round>已注册 {{ toolCount }} 个工具</el-tag>
        </div>

        <div class="shortcuts">
          <span><kbd>Cmd/Ctrl</kbd>+<kbd>\</kbd> 或 <kbd>Cmd/Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>A</kbd> 切分栏</span>
          <span><kbd>Cmd/Ctrl</kbd>+<kbd>1</kbd> 主界面选项卡</span>
          <span><kbd>Cmd/Ctrl</kbd>+<kbd>2</kbd> AI 面板选项卡</span>
          <span><kbd>F12</kbd> / <kbd>Cmd</kbd>+<kbd>Opt</kbd>+<kbd>I</kbd> 开发者工具</span>
        </div>
      </el-card>

      <el-card shadow="never">
        <template #header>
          <div class="card-header">
            <span class="card-title">待办清单（连接后端异步 API）</span>
            <div class="header-actions">
              <span ref="reportBtnWrapRef" class="inline-wrap">
                <el-button
                  type="success"
                  plain
                  size="small"
                  :icon="DataAnalysis"
                  :loading="reportRunning"
                  @click="runReportManual"
                >
                  生成异步报告
                </el-button>
              </span>
              <span ref="themeBtnWrapRef" class="inline-wrap">
                <el-button
                  :icon="theme === 'dark' ? Sunny : Moon"
                  plain
                  size="small"
                  @click="toggleThemeManual"
                >
                  {{ theme === 'dark' ? '切至亮色' : '切至暗色' }}
                </el-button>
              </span>
            </div>
          </div>
        </template>

        <div class="todo-form-row">
          <div ref="todoInputWrapRef" class="flex-1">
            <el-input
              v-model="todoInputText"
              placeholder="输入待办，或按 Cmd/Ctrl + \ 打开 AI 面板点击「分步演示」..."
              clearable
              :disabled="addingTodo"
              @keyup.enter="addTodoManual"
            />
          </div>
          <div ref="priorityWrapRef" class="priority-wrap">
            <el-select
              v-model="todoPriority"
              popper-class="ai-priority-popper"
              :disabled="addingTodo"
              style="width: 116px"
            >
              <el-option label="高优先级" value="high" />
              <el-option label="中优先级" value="medium" />
              <el-option label="低优先级" value="low" />
            </el-select>
          </div>
          <div ref="addBtnWrapRef" class="inline-wrap">
            <el-button
              type="primary"
              :icon="Plus"
              :loading="addingTodo"
              @click="addTodoManual"
            >
              {{ addingTodo ? '保存中' : '添加' }}
            </el-button>
          </div>
        </div>

        <!-- 后端异步报告进度与结果卡片 -->
        <div v-if="reportJob" id="reportCard" class="report-panel">
          <div class="report-head">
            <span class="report-title">
              异步统计报告 <code>{{ reportJob.jobId }}</code>
            </span>
            <el-tag
              :type="reportJob.status === 'completed' ? 'success' : 'primary'"
              size="small"
              effect="plain"
            >
              {{ reportJob.stage }}
            </el-tag>
          </div>
          <el-progress
            :percentage="reportJob.progress"
            :status="reportJob.status === 'completed' ? 'success' : undefined"
            :stroke-width="8"
          />
          <div v-if="reportJob.summary" class="report-metrics">
            <el-tag type="info" effect="plain">总任务: {{ reportJob.summary.total }}</el-tag>
            <el-tag type="success" effect="plain">已完成: {{ reportJob.summary.completed }}</el-tag>
            <el-tag type="warning" effect="plain">待完成: {{ reportJob.summary.pending }}</el-tag>
            <el-tag type="danger" effect="plain">高优先级: {{ reportJob.summary.highPriority }}</el-tag>
            <el-tag type="primary" effect="dark">完成率: {{ reportJob.summary.completionRate }}</el-tag>
          </div>
        </div>

        <div ref="todoListRef" v-loading="loadingList" class="todo-list">
          <el-empty v-if="!loadingList && todos.length === 0" description="暂无待办" :image-size="60" />
          <div
            v-for="item in todos"
            :key="item.id"
            :data-todo-id="item.id"
            class="todo-item"
            :class="{
              done: item.done,
              'ai-highlight': highlightedId === item.id,
              'ai-enter': enteringId === item.id
            }"
          >
            <div class="todo-left">
              <el-checkbox
                :model-value="item.done"
                :disabled="togglingId === item.id"
                @change="() => toggleTodoManual(item)"
              />
              <span class="todo-title">#{{ item.id }} {{ item.title }}</span>
              <el-icon v-if="togglingId === item.id" class="is-loading sync-icon">
                <Loading />
              </el-icon>
            </div>
            <el-tag :type="priorityTagType(item.priority)" size="small" effect="plain" round>
              {{ item.priority }}
            </el-tag>
          </div>
        </div>
      </el-card>

      <el-card shadow="never">
        <template #header>
          <span class="card-title">WebMCP 与后端异步接口日志</span>
        </template>
        <el-scrollbar max-height="160px">
          <pre class="log-box">{{ logs.join('\n') }}</pre>
        </el-scrollbar>
      </el-card>
    </div>

    <AiCursorOverlay />
  </div>
</template>

<style>
html,
body {
  margin: 0;
  padding: 0;
  min-height: 100vh;
  background-color: var(--el-bg-color-page);
  color: var(--el-text-color-primary);
  font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
  transition: background-color 0.55s ease, color 0.55s ease;
}

.ai-pressed {
  transform: scale(0.95);
  transition: transform 0.12s ease;
}
</style>

<style scoped>
.page-shell {
  padding: 28px;
}
.container {
  max-width: 880px;
  margin: 0 auto;
  display: flex;
  flex-direction: column;
  gap: 18px;
}
.hero-card h1 {
  margin: 0 0 8px;
  font-size: 21px;
}
.subtitle {
  margin: 0;
  color: var(--el-text-color-secondary);
  font-size: 13px;
  line-height: 1.6;
}
.badges {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin-top: 14px;
}
.shortcuts {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
  margin-top: 14px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
kbd {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  padding: 2px 6px;
  border-radius: 5px;
  border: 1px solid var(--el-border-color);
  background: var(--el-fill-color-light);
  color: var(--el-text-color-primary);
  font-size: 11px;
}
.card-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}
.header-actions {
  display: flex;
  align-items: center;
  gap: 8px;
}
.card-title {
  font-size: 15px;
  font-weight: 600;
}
.inline-wrap {
  display: inline-flex;
}
.todo-form-row {
  display: flex;
  gap: 10px;
  margin-bottom: 16px;
  align-items: center;
}
.flex-1 {
  flex: 1;
}
.report-panel {
  margin-bottom: 16px;
  padding: 12px 14px;
  border-radius: 10px;
  border: 1px solid var(--el-border-color);
  background: var(--el-fill-color-lighter);
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.report-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.report-title {
  font-size: 13px;
  font-weight: 600;
}
.report-metrics {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}
.todo-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-height: 48px;
}
.todo-item {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 10px 14px;
  border-radius: 10px;
  border: 1px solid var(--el-border-color-lighter);
  background: var(--el-fill-color-blank);
  transition: border-color 0.3s ease, box-shadow 0.3s ease, transform 0.3s ease, background-color 0.4s ease;
}
.todo-item.ai-enter {
  animation: todoSlideIn 0.4s cubic-bezier(0.22, 1, 0.36, 1);
}
.todo-item.ai-highlight {
  border-color: var(--el-color-primary);
  box-shadow: 0 0 0 3px rgba(64, 158, 255, 0.25);
  transform: translateX(4px);
}
@keyframes todoSlideIn {
  from {
    opacity: 0;
    transform: translateY(-8px) scale(0.98);
  }
  to {
    opacity: 1;
    transform: translateY(0) scale(1);
  }
}
.todo-left {
  display: flex;
  align-items: center;
  gap: 10px;
}
.todo-title {
  font-size: 14px;
}
.sync-icon {
  color: var(--el-color-primary);
}
.todo-item.done .todo-title {
  text-decoration: line-through;
  color: var(--el-text-color-secondary);
}
.log-box {
  margin: 0;
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-size: 12px;
  color: var(--el-text-color-secondary);
  white-space: pre-wrap;
  line-height: 1.55;
}
</style>
