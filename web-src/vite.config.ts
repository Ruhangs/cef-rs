import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'
import { resolve } from 'node:path'

export default defineConfig({
  plugins: [vue()],
  base: '/',
  build: {
    outDir: resolve(__dirname, '../web'),
    emptyOutDir: true,
    rollupOptions: {
      input: {
        demo: resolve(__dirname, 'demo-site/index.html'),
        panel: resolve(__dirname, 'ai-panel/index.html')
      }
    }
  }
})
