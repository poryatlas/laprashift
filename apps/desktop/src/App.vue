<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { Activity, CircleCheck, CircleAlert, Monitor, Network, Terminal } from '@lucide/vue'
import mark from '../src-tauri/icon.svg'

const desktop = isTauri()
const mode = ref<'inherit' | 'http'>('http')
const input = ref('10808')
const port = computed(() => {
  if (!/^[0-9]{1,5}$/.test(input.value)) return null
  const value = Number(input.value)
  return value > 0 && value <= 65535 ? value : null
})
const preview = ref('')
const previewFailed = ref(false)
const status = ref<'idle' | 'checking' | 'open' | 'closed' | 'error'>('idle')
const messages = {
  idle: '支持 HTTP 端口及 Mihomo 的 mixed 端口。',
  checking: '正在尝试连接本机端口…',
  open: 'TCP 连接成功。代理协议和应用流量仍需验证。',
  closed: '无法连接。请检查本机代理是否已启动及端口是否正确。',
  error: '检测未完成，请在桌面窗口中重试。',
}

// An old check must not update a new selection, even after switching back.
let revision = 0
watch([mode, input], () => {
  revision++
  status.value = 'idle'
  void generatePreview()
}, { immediate: true })

// Retrying the preview does not change the selection or invalidate a TCP check.
async function generatePreview() {
  const current = revision
  preview.value = ''
  previewFailed.value = false
  if (mode.value === 'http' && !port.value) return
  if (!desktop) {
    preview.value = '请在桌面窗口中生成启动参数。'
    return
  }
  try {
    const args = await invoke<string[]>('preview_chromium', {
      port: mode.value === 'http' ? port.value : null,
    })
    if (current === revision) preview.value = args.length ? args.join(' ') : '不添加代理参数'
  } catch {
    if (current === revision) previewFailed.value = true
  }
}

async function checkPort() {
  if (!desktop || !port.value || status.value === 'checking') return
  const current = revision
  status.value = 'checking'
  try {
    const open = await invoke<boolean>('check_port', { port: port.value })
    if (current === revision) status.value = open ? 'open' : 'closed'
  } catch {
    if (current === revision) status.value = 'error'
  }
}
</script>

<template>
  <header>
    <img :src="mark" alt="" width="34" height="34" />
    <strong>LapraShift</strong>
    <span>{{ desktop ? '开发预览' : '浏览器预览' }}</span>
  </header>

  <main>
    <h1>应用代理</h1>
    <p>预览下次启动的代理设置。此版本不会启动应用或更改系统代理。</p>
    <fieldset>
      <legend>代理方式</legend>
      <label class="choice" :class="{ selected: mode === 'inherit' }">
        <Monitor aria-hidden="true" />
        <span>沿用原设置<small>保留应用自身或系统的代理设置</small></span>
        <input v-model="mode" type="radio" name="route" value="inherit" />
      </label>
      <label class="choice" :class="{ selected: mode === 'http' }">
        <Network aria-hidden="true" />
        <span>指定本机代理<small>为支持的应用指定独立端口</small></span>
        <input v-model="mode" type="radio" name="route" value="http" />
      </label>
    </fieldset>

    <section v-if="mode === 'http'">
      <label for="port">本机端口</label>
      <div class="controls">
        <div class="address">
          <span>http://127.0.0.1 :</span>
          <input id="port" v-model="input" inputmode="numeric" autocomplete="off"
            spellcheck="false" :aria-invalid="!port" aria-describedby="result" />
        </div>
        <button type="button" :disabled="!desktop || !port || status === 'checking'" @click="checkPort">
          <Activity aria-hidden="true" :size="17" />
          {{ status === 'checking' ? '检测中…' : '检测端口' }}
        </button>
      </div>
      <p id="result" role="status" :class="!port ? 'error' : status">
        <template v-if="!port">请输入 1 到 65535 之间的整数端口。</template>
        <template v-else-if="!desktop">端口检测需要在桌面窗口中运行。</template>
        <template v-else>
          <CircleCheck v-if="status === 'open'" aria-hidden="true" :size="16" />
          <CircleAlert v-if="status === 'closed' || status === 'error'" aria-hidden="true" :size="16" />
          {{ messages[status] }}
        </template>
      </p>
    </section>
    <section v-else>
      <h2>保持应用当前的行为</h2>
      <p>应用原本跟随系统代理时会继续跟随。应用有独立代理设置时，该设置仍然有效。</p>
    </section>

    <footer>
      <h2><Terminal aria-hidden="true" :size="17" />Chromium 启动参数预览</h2>
      <div class="preview">
        <div role="status">
          <span v-if="previewFailed" class="error">未能生成参数。</span>
          <code v-else>{{ preview || (port || mode === 'inherit' ? '正在生成…' : '等待有效端口') }}</code>
        </div>
        <button v-if="previewFailed" type="button" @click="generatePreview">重新生成</button>
      </div>
    </footer>
  </main>
</template>
