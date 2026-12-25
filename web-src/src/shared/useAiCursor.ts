import { reactive } from 'vue'

export interface RippleItem {
  id: number
  x: number
  y: number
}

export interface TargetBoxRect {
  visible: boolean
  left: number
  top: number
  width: number
  height: number
}

export interface AiCursorState {
  visible: boolean
  clicking: boolean
  x: number
  y: number
  label: string
  targetBox: TargetBoxRect
  ripples: RippleItem[]
  toast: {
    visible: boolean
    text: string
    status: 'running' | 'done'
  }
}

export interface MoveOptions {
  /** 'center' 默认居中；'input' 落在输入框左侧输入起始区域 */
  anchor?: 'center' | 'input'
}

const state = reactive<AiCursorState>({
  visible: false,
  clicking: false,
  x: 640,
  y: 120,
  label: 'AI',
  targetBox: {
    visible: false,
    left: 0,
    top: 0,
    width: 0,
    height: 0
  },
  ripples: [],
  toast: {
    visible: false,
    text: '',
    status: 'running'
  }
})

let rippleSeq = 1
let cursorHideTimer: ReturnType<typeof setTimeout> | null = null
let toastHideTimer: ReturnType<typeof setTimeout> | null = null

export function sleep(ms: number) {
  return new Promise<void>((resolve) => setTimeout(resolve, ms))
}

function nextFrame() {
  return new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
}

/** 仅当目标元素不在可视区域内时才滚动，并等待平滑滚动彻底稳定后再返回。 */
async function ensureInViewportAndSettled(el: HTMLElement) {
  const margin = 48
  const r = el.getBoundingClientRect()
  const inView =
    r.top >= margin &&
    r.bottom <= window.innerHeight - margin &&
    r.left >= 16 &&
    r.right <= window.innerWidth - 16

  if (!inView) {
    el.scrollIntoView({ behavior: 'smooth', block: 'nearest', inline: 'nearest' })
    let prevTop = r.top
    let prevLeft = r.left
    let stableFrames = 0
    for (let i = 0; i < 36; i++) {
      await nextFrame()
      const cur = el.getBoundingClientRect()
      if (Math.abs(cur.top - prevTop) < 0.5 && Math.abs(cur.left - prevLeft) < 0.5) {
        stableFrames += 1
        if (stableFrames >= 3) break
      } else {
        stableFrames = 0
      }
      prevTop = cur.top
      prevLeft = cur.left
    }
  } else {
    await nextFrame()
  }
}

/** 解析真实可点击的内部控件节点，避免外层容器 padding 导致框选偏移。 */
function resolveVisualTarget(el: HTMLElement): HTMLElement {
  if (el.matches('button, input, textarea, .el-select__wrapper, .el-checkbox__inner, .el-select-dropdown__item')) {
    return el
  }
  const inner = el.querySelector<HTMLElement>(
    '.el-checkbox__inner, .el-select__wrapper, .el-input__wrapper, button'
  )
  return inner || el
}

function computeTargetPoint(rect: DOMRect, anchor: 'center' | 'input' = 'center') {
  if (anchor === 'input') {
    return {
      x: Math.round(rect.left + Math.min(36, rect.width * 0.25)),
      y: Math.round(rect.top + rect.height * 0.5)
    }
  }
  return {
    x: Math.round(rect.left + rect.width * 0.5),
    y: Math.round(rect.top + rect.height * 0.5)
  }
}

export function useAiCursor() {
  function showToast(text: string, status: 'running' | 'done' = 'running', autoHideMs = 0) {
    if (toastHideTimer) {
      clearTimeout(toastHideTimer)
      toastHideTimer = null
    }
    state.toast.text = text
    state.toast.status = status
    state.toast.visible = true
    if (autoHideMs > 0) {
      toastHideTimer = setTimeout(() => {
        state.toast.visible = false
      }, autoHideMs)
    }
  }

  function scheduleFade(delayMs = 1500) {
    if (cursorHideTimer) clearTimeout(cursorHideTimer)
    cursorHideTimer = setTimeout(() => {
      state.visible = false
      state.targetBox.visible = false
    }, delayMs)
  }

  function spawnRipple(x: number, y: number) {
    const id = rippleSeq++
    state.ripples.push({ id, x, y })
    setTimeout(() => {
      const idx = state.ripples.findIndex((r) => r.id === id)
      if (idx >= 0) state.ripples.splice(idx, 1)
    }, 600)
  }

  function updateTargetBox(el: HTMLElement) {
    const rect = el.getBoundingClientRect()
    const pad = 3
    state.targetBox.left = Math.round(rect.left - pad)
    state.targetBox.top = Math.round(rect.top - pad)
    state.targetBox.width = Math.round(rect.width + pad * 2)
    state.targetBox.height = Math.round(rect.height + pad * 2)
    state.targetBox.visible = true
    return rect
  }

  async function moveCursorTo(el: HTMLElement, label = 'AI 操作', opts: MoveOptions = {}) {
    if (cursorHideTimer) {
      clearTimeout(cursorHideTimer)
      cursorHideTimer = null
    }
    const target = resolveVisualTarget(el)
    await ensureInViewportAndSettled(target)

    const rect = updateTargetBox(target)
    const pt = computeTargetPoint(rect, opts.anchor)

    state.label = label
    state.visible = true
    state.x = pt.x
    state.y = pt.y

    await sleep(460)

    // 移动结束后二次校准实时坐标，防止期间页面元素（如报告卡片/下拉弹层）引起位移
    const settledRect = updateTargetBox(target)
    const settledPt = computeTargetPoint(settledRect, opts.anchor)
    state.x = settledPt.x
    state.y = settledPt.y
    return { target, ...settledPt }
  }

  async function aiClick(el: HTMLElement, label = '点击', opts: MoveOptions = {}) {
    const { target, x, y } = await moveCursorTo(el, label, opts)
    state.clicking = true
    target.classList.add('ai-pressed')
    spawnRipple(x, y)
    await sleep(160)
    state.clicking = false
    target.classList.remove('ai-pressed')
    await sleep(140)
  }

  async function aiType(
    el: HTMLElement,
    text: string,
    onUpdate: (partial: string) => void
  ) {
    const innerInput =
      el.tagName === 'INPUT' || el.tagName === 'TEXTAREA'
        ? (el as HTMLInputElement)
        : el.querySelector<HTMLInputElement>('input, textarea')

    await aiClick(el, '输入内容', { anchor: 'input' })
    innerInput?.focus()
    onUpdate('')

    const chars = Array.from(text)
    const perCharMs = Math.max(24, Math.min(55, Math.floor(420 / Math.max(chars.length, 1))))
    let acc = ''
    for (const ch of chars) {
      acc += ch
      onUpdate(acc)
      await sleep(perCharMs)
    }
    await sleep(160)
  }

  return {
    state,
    showToast,
    scheduleFade,
    moveCursorTo,
    aiClick,
    aiType
  }
}
