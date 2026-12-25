<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'

defineProps<{
  busy?: boolean
  toolCount?: number
  compact?: boolean
}>()

const blinking = ref(false)
let blinkTimer: ReturnType<typeof setInterval> | null = null

onMounted(() => {
  blinkTimer = setInterval(() => {
    blinking.value = true
    setTimeout(() => {
      blinking.value = false
    }, 150)
  }, 3600)
})

onBeforeUnmount(() => {
  if (blinkTimer) clearInterval(blinkTimer)
})
</script>

<template>
  <div class="avatar-shell" :class="{ busy, compact }">
    <div v-if="busy && !compact" class="orbit-ring" />
    <svg class="avatar-svg" viewBox="0 0 100 100" fill="none" xmlns="http://www.w3.org/2000/svg">
      <defs>
        <linearGradient id="bgGrad" x1="10" y1="8" x2="90" y2="92" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stop-color="#3b82f6" />
          <stop offset="55%" stop-color="#6366f1" />
          <stop offset="100%" stop-color="#0ea5e9" />
        </linearGradient>
        <linearGradient id="hairGrad" x1="20" y1="16" x2="80" y2="70" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stop-color="#1e293b" />
          <stop offset="100%" stop-color="#312e81" />
        </linearGradient>
        <linearGradient id="faceGrad" x1="50" y1="30" x2="50" y2="82" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stop-color="#fff4ec" />
          <stop offset="100%" stop-color="#fde4d2" />
        </linearGradient>
      </defs>

      <!-- 圆形渐变背景 -->
      <circle cx="50" cy="50" r="46" fill="url(#bgGrad)" />
      <circle cx="50" cy="50" r="44.5" stroke="rgba(255,255,255,0.35)" stroke-width="1.5" />

      <!-- 柔和光晕 -->
      <circle cx="32" cy="24" r="14" fill="rgba(255,255,255,0.14)" />

      <!-- 耳机与小天线 -->
      <path d="M22 50C22 33 34 21 50 21C66 21 78 33 78 50" stroke="#e0f2fe" stroke-width="4" stroke-linecap="round" />
      <rect x="16" y="45" width="9" height="16" rx="4.5" fill="#38bdf8" stroke="#ffffff" stroke-width="1.5" />
      <rect x="75" y="45" width="9" height="16" rx="4.5" fill="#38bdf8" stroke="#ffffff" stroke-width="1.5" />
      <line x1="50" y1="21" x2="50" y2="12" stroke="#bae6fd" stroke-width="2.5" stroke-linecap="round" />
      <circle cx="50" cy="10.5" r="3.5" :fill="busy ? '#4ade80' : '#38bdf8'" />

      <!-- 肩颈 -->
      <path d="M31 90C34 79 41 75 50 75C59 75 66 79 69 90" fill="#1e293b" />
      <path d="M44 75L50 82L56 75" fill="#38bdf8" />

      <!-- 2D 头发后层 -->
      <path d="M24 54C23 35 34 24 50 24C66 24 77 35 76 54C75 66 70 72 66 74L34 74C30 72 25 66 24 54Z" fill="url(#hairGrad)" />

      <!-- 脸部 -->
      <ellipse cx="50" cy="54" rx="21" ry="20" fill="url(#faceGrad)" />

      <!-- 刘海 -->
      <path d="M28 48C30 33 40 27 50 27C61 27 70 34 72 48C66 43 61 40 56 44C52 39 46 39 41 44C36 40 32 43 28 48Z" fill="url(#hairGrad)" />

      <!-- 眼睛（支持自动眨眼与执行中专注高光） -->
      <g v-if="!blinking">
        <ellipse cx="41.5" cy="54.5" rx="3.4" ry="4.2" fill="#1e1b4b" />
        <ellipse cx="58.5" cy="54.5" rx="3.4" ry="4.2" fill="#1e1b4b" />
        <circle cx="42.7" cy="53" r="1.4" fill="#ffffff" />
        <circle cx="59.7" cy="53" r="1.4" fill="#ffffff" />
        <circle cx="40.5" cy="56.2" r="0.8" fill="#38bdf8" />
        <circle cx="57.5" cy="56.2" r="0.8" fill="#38bdf8" />
      </g>
      <g v-else>
        <path d="M38 54.5Q41.5 57.5 45 54.5" stroke="#1e1b4b" stroke-width="2.2" stroke-linecap="round" />
        <path d="M55 54.5Q58.5 57.5 62 54.5" stroke="#1e1b4b" stroke-width="2.2" stroke-linecap="round" />
      </g>

      <!-- 腮红 -->
      <ellipse cx="35.5" cy="60.5" rx="3.3" ry="1.8" fill="rgba(244, 114, 182, 0.42)" />
      <ellipse cx="64.5" cy="60.5" rx="3.3" ry="1.8" fill="rgba(244, 114, 182, 0.42)" />

      <!-- 微笑表情 -->
      <path
        v-if="!busy"
        d="M45 63.5Q50 68 55 63.5"
        stroke="#be185d"
        stroke-width="2.1"
        stroke-linecap="round"
        fill="none"
      />
      <ellipse v-else cx="50" cy="64.5" rx="3.2" ry="2.4" fill="#fb7185" />
    </svg>

    <span v-if="!compact && (toolCount ?? 0) > 0" class="tool-badge">
      {{ toolCount }}
    </span>
  </div>
</template>

<style scoped>
.avatar-shell {
  position: relative;
  width: 72px;
  height: 72px;
  border-radius: 50%;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  user-select: none;
  animation: floatBreathe 3.2s ease-in-out infinite;
  transition: transform 0.2s cubic-bezier(0.22, 1, 0.36, 1);
}
.avatar-shell:hover {
  transform: scale(1.06);
}
.avatar-shell:active {
  transform: scale(0.95);
}
.avatar-shell.compact {
  width: 30px;
  height: 30px;
  animation: none;
}
.avatar-shell.compact:hover {
  transform: none;
}
.avatar-svg {
  width: 100%;
  height: 100%;
  border-radius: 50%;
  filter: drop-shadow(0 6px 14px rgba(15, 23, 42, 0.55));
}
.avatar-shell.compact .avatar-svg {
  filter: none;
}
.orbit-ring {
  position: absolute;
  inset: -4px;
  border-radius: 50%;
  border: 2.5px solid transparent;
  border-top-color: #4ade80;
  border-right-color: #38bdf8;
  animation: spinOrbit 1s linear infinite;
}
.tool-badge {
  position: absolute;
  right: 0;
  top: 0;
  min-width: 20px;
  height: 20px;
  padding: 0 5px;
  border-radius: 999px;
  background: #22c55e;
  color: #fff;
  font-size: 11px;
  font-weight: 700;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: 2px solid #0f172a;
  box-shadow: 0 2px 6px rgba(0, 0, 0, 0.35);
}

@keyframes floatBreathe {
  0%,
  100% {
    transform: translateY(0px);
  }
  50% {
    transform: translateY(-2.5px);
  }
}
@keyframes spinOrbit {
  to {
    transform: rotate(360deg);
  }
}
</style>
