import { reactive, ref, watch } from 'vue'
import type { CallToolResponse, WebMcpBridgeClient } from './panel-sdk'

export type ExecMode = 'auto' | 'manual'
export type StepStatus = 'pending' | 'waiting_confirm' | 'running' | 'done' | 'skipped' | 'failed' | 'aborted'

export interface StepInput {
  toolCallId?: string
  name: string
  arguments: Record<string, any>
  label?: string
  timeoutMs?: number
}

export interface StepRecord extends StepInput {
  status: StepStatus
  elapsedMs: number | null
  countdownProgress: number
  result: CallToolResponse | null
  error: string | null
}

export interface StepRunState {
  visible: boolean
  title: string
  running: boolean
  aborted: boolean
  manualMode: boolean
  currentIndex: number
  steps: StepRecord[]
}

const PACING_STORAGE_KEY = 'webmcp_panel_pacing_v1'

function loadPacing() {
  try {
    const raw = JSON.parse(localStorage.getItem(PACING_STORAGE_KEY) || '{}')
    return {
      mode: (raw.mode === 'manual' ? 'manual' : 'auto') as ExecMode,
      delayMs: Number.isFinite(raw.delayMs) ? Number(raw.delayMs) : 1200
    }
  } catch {
    return { mode: 'auto' as ExecMode, delayMs: 1200 }
  }
}

export function useStepExecutor(getBridge: () => WebMcpBridgeClient | null) {
  const saved = loadPacing()
  const execMode = ref<ExecMode>(saved.mode)
  const stepDelayMs = ref<number>(saved.delayMs)

  watch([execMode, stepDelayMs], () => {
    localStorage.setItem(
      PACING_STORAGE_KEY,
      JSON.stringify({ mode: execMode.value, delayMs: stepDelayMs.value })
    )
  })

  const runState = reactive<StepRunState>({
    visible: false,
    title: '',
    running: false,
    aborted: false,
    manualMode: false,
    currentIndex: 0,
    steps: []
  })

  let delayInterval: ReturnType<typeof setInterval> | null = null
  let resolveDelay: (() => void) | null = null
  let resolveDecision: ((d: 'run' | 'skip' | 'abort') => void) | null = null

  function clearDelay() {
    if (delayInterval) {
      clearInterval(delayInterval)
      delayInterval = null
    }
    if (resolveDelay) {
      resolveDelay()
      resolveDelay = null
    }
  }

  function decide(decision: 'run' | 'skip' | 'abort') {
    if (resolveDecision) {
      const fn = resolveDecision
      resolveDecision = null
      fn(decision)
    }
  }

  function continueAllAuto() {
    if (!runState.running) return
    runState.manualMode = false
    decide('run')
  }

  function abort() {
    if (!runState.running) return
    runState.aborted = true
    clearDelay()
    decide('abort')
  }

  function closePanel() {
    if (!runState.running) {
      runState.visible = false
    }
  }

  async function waitWithProgress(step: StepRecord, ms: number) {
    const started = performance.now()
    step.countdownProgress = 0
    await new Promise<void>((resolve) => {
      resolveDelay = resolve
      delayInterval = setInterval(() => {
        const ratio = Math.min(100, Math.round(((performance.now() - started) / ms) * 100))
        step.countdownProgress = ratio
        if (ratio >= 100) {
          clearDelay()
        }
      }, 30)
    })
    step.countdownProgress = 0
  }

  async function executeSteps(
    title: string,
    stepDefs: StepInput[],
    onStepDone?: (step: StepRecord) => void
  ): Promise<StepRecord[]> {
    const bridge = getBridge()
    if (!bridge) return []

    if (runState.running) {
      abort()
    }

    runState.visible = true
    runState.title = title
    runState.running = true
    runState.aborted = false
    runState.manualMode = execMode.value === 'manual'
    runState.currentIndex = 0
    runState.steps = stepDefs.map((s) => ({
      ...s,
      status: 'pending',
      elapsedMs: null,
      countdownProgress: 0,
      result: null,
      error: null
    }))

    for (let i = 0; i < runState.steps.length; i++) {
      runState.currentIndex = i
      const step = runState.steps[i]

      if (runState.aborted) {
        step.status = 'aborted'
        continue
      }

      if (runState.manualMode) {
        step.status = 'waiting_confirm'
        const decision = await new Promise<'run' | 'skip' | 'abort'>((resolve) => {
          resolveDecision = resolve
        })
        if (decision === 'abort' || runState.aborted) {
          step.status = 'aborted'
          runState.aborted = true
          continue
        }
        if (decision === 'skip') {
          step.status = 'skipped'
          onStepDone?.(step)
          continue
        }
      } else if (i > 0 && stepDelayMs.value > 0) {
        await waitWithProgress(step, stepDelayMs.value)
        if (runState.aborted) {
          step.status = 'aborted'
          continue
        }
      }

      step.status = 'running'
      try {
        const res = await bridge.callTool(step.name, step.arguments || {}, step.timeoutMs)
        step.status = 'done'
        step.elapsedMs = res.elapsedMs
        step.result = res
      } catch (err: any) {
        step.status = 'failed'
        step.error = err?.message || String(err)
      }
      onStepDone?.(step)
    }

    runState.running = false
    return runState.steps
  }

  return {
    execMode,
    stepDelayMs,
    runState,
    executeSteps,
    decide,
    continueAllAuto,
    abort,
    closePanel
  }
}
