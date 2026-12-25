<script setup lang="ts">
import { useAiCursor } from '../shared/useAiCursor'

const { state } = useAiCursor()
</script>

<template>
  <!-- AI 目标元素聚焦高亮框 -->
  <div
    id="aiTargetBox"
    class="ai-target-box"
    :class="{ visible: state.targetBox.visible }"
    :style="{
      left: `${state.targetBox.left}px`,
      top: `${state.targetBox.top}px`,
      width: `${state.targetBox.width}px`,
      height: `${state.targetBox.height}px`
    }"
  />

  <!-- 点击扩散涟漪（圆心严格对齐 (x, y)） -->
  <div
    v-for="r in state.ripples"
    :key="r.id"
    class="ai-ripple"
    :style="{ left: `${r.x}px`, top: `${r.y}px` }"
  />

  <!-- AI 虚拟光标（箭头尖端严格位于坐标 (0, 0)，与点击波纹圆心像素级重合） -->
  <div
    id="aiCursor"
    class="ai-cursor"
    :class="{ visible: state.visible, clicking: state.clicking }"
    :style="{ transform: `translate3d(${state.x}px, ${state.y}px, 0)` }"
  >
    <svg class="ai-cursor-arrow" viewBox="0 0 24 24" fill="none">
      <path
        d="M0.8 0.8L8.4 21.2L11.4 13.4L19.4 10.4L0.8 0.8Z"
        fill="#409eff"
        stroke="#ffffff"
        stroke-width="1.6"
        stroke-linejoin="round"
      />
    </svg>
    <span class="ai-cursor-tag">{{ state.label }}</span>
  </div>

  <!-- 右下角 AI 操作状态浮窗 -->
  <div
    id="aiToast"
    class="ai-toast"
    :class="[state.toast.status, { visible: state.toast.visible }]"
  >
    <span class="ai-toast-dot" />
    <span>{{ state.toast.text }}</span>
  </div>
</template>

<style scoped>
.ai-target-box {
  position: fixed;
  pointer-events: none;
  border: 2px solid var(--el-color-primary, #409eff);
  border-radius: 8px;
  background: rgba(64, 158, 255, 0.1);
  box-shadow: 0 0 0 3px rgba(64, 158, 255, 0.16);
  opacity: 0;
  box-sizing: border-box;
  transition: left 0.3s cubic-bezier(0.22, 1, 0.36, 1),
    top 0.3s cubic-bezier(0.22, 1, 0.36, 1),
    width 0.3s cubic-bezier(0.22, 1, 0.36, 1),
    height 0.3s cubic-bezier(0.22, 1, 0.36, 1),
    opacity 0.2s ease;
  z-index: 9990;
}
.ai-target-box.visible {
  opacity: 1;
}

.ai-cursor {
  position: fixed;
  left: 0;
  top: 0;
  width: 0;
  height: 0;
  pointer-events: none;
  opacity: 0;
  transition: transform 0.44s cubic-bezier(0.22, 1, 0.36, 1), opacity 0.2s ease;
  z-index: 9998;
  will-change: transform;
}
.ai-cursor.visible {
  opacity: 1;
}
.ai-cursor-arrow {
  display: block;
  width: 24px;
  height: 24px;
  transform: translate(-1px, -1px);
  transform-origin: 0 0;
  filter: drop-shadow(0 3px 8px rgba(0, 0, 0, 0.45));
  transition: transform 0.12s ease;
}
.ai-cursor.clicking .ai-cursor-arrow {
  transform: translate(-1px, -1px) scale(0.84);
}
.ai-cursor-tag {
  position: absolute;
  left: 16px;
  top: 16px;
  white-space: nowrap;
  padding: 3px 10px;
  border-radius: 999px;
  background: var(--el-color-primary, #409eff);
  color: #fff;
  font-size: 11px;
  font-weight: 600;
  box-shadow: 0 4px 14px rgba(64, 158, 255, 0.45);
}

.ai-ripple {
  position: fixed;
  width: 18px;
  height: 18px;
  margin-left: -9px;
  margin-top: -9px;
  border-radius: 50%;
  border: 2.5px solid var(--el-color-primary, #409eff);
  background: rgba(64, 158, 255, 0.28);
  pointer-events: none;
  z-index: 9995;
  animation: aiRippleAnim 0.55s cubic-bezier(0.16, 1, 0.3, 1) forwards;
}
@keyframes aiRippleAnim {
  0% {
    transform: scale(0.4);
    opacity: 1;
  }
  100% {
    transform: scale(3.0);
    opacity: 0;
  }
}

.ai-toast {
  position: fixed;
  right: 24px;
  bottom: 24px;
  min-width: 260px;
  max-width: 380px;
  padding: 12px 16px;
  border-radius: 12px;
  background: rgba(20, 24, 34, 0.94);
  border: 1px solid var(--el-color-primary, #409eff);
  color: #f0f4fa;
  box-shadow: 0 10px 30px rgba(0, 0, 0, 0.35);
  backdrop-filter: blur(8px);
  display: flex;
  align-items: center;
  gap: 10px;
  font-size: 13px;
  opacity: 0;
  transform: translateY(12px);
  pointer-events: none;
  transition: opacity 0.25s ease, transform 0.25s ease, border-color 0.25s ease;
  z-index: 9999;
}
.ai-toast.visible {
  opacity: 1;
  transform: translateY(0);
}
.ai-toast.done {
  border-color: var(--el-color-success, #67c23a);
}
.ai-toast-dot {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  background: var(--el-color-primary, #409eff);
  flex-shrink: 0;
}
.ai-toast.running .ai-toast-dot {
  animation: pulseDot 0.9s infinite ease-in-out;
}
.ai-toast.done .ai-toast-dot {
  background: var(--el-color-success, #67c23a);
}
@keyframes pulseDot {
  0%,
  100% {
    transform: scale(0.85);
    opacity: 0.6;
  }
  50% {
    transform: scale(1.25);
    opacity: 1;
  }
}
</style>
