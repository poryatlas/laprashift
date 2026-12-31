import vue from '@vitejs/plugin-vue'
import { defineConfig } from 'vite'

export default defineConfig({
  plugins: [vue()],
  define: {
    'import.meta.env.LAPRASHIFT_BUILT_UTC': JSON.stringify(new Date().toISOString()),
  },
  server: {
    host: '127.0.0.1',
    port: 1420,
    strictPort: true,
    watch: { ignored: ['**/src-tauri/**'] },
  },
  build: { target: ['es2021', 'chrome105', 'safari14'] },
})
