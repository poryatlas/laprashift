<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import {
  ArchiveRestore, ArrowRight, Check, LayoutGrid, MousePointerClick, Network,
  PanelsTopLeft, ScanSearch, Sparkles,
} from '@lucide/vue'
import type { Preferences } from './preferences'
import { codexName } from './session'

const props = defineProps<{ visible: boolean, settings?: Preferences | null }>()
const emit = defineEmits<{
  navigate: [page: 'launch' | 'endpoints' | 'chrome' | 'transfer' | 'ai' | 'overview']
  finish: []
}>()
const steps = [
  { label: '本机检测', title: '先看看本机有哪些应用' },
  { label: '启动偏好', title: '设置应用下次如何启动' },
  { label: '可选服务', title: '按需连接 Chrome 和 AI' },
]
const step = ref(0)
const title = ref<HTMLElement>()
watch(step, () => title.value?.focus(), { flush: 'post' })

const apps = { discord: 'Discord', t3: 'T3 Code', telegram: 'Telegram Desktop', codex: codexName }
const states = { found: '已找到', missing: '未找到', updated: '安装未通过核验', ambiguous: '多个位置', unknown: '无法核实' }
type Discovery = Record<keyof typeof apps, keyof typeof states> & { legacy: boolean | null }
const discovery = ref<Discovery>()
const failed = ref(false)
const checking = ref(false)
const writable = computed(() => props.settings && (!props.settings.warning || props.settings.warning === 'settings_damaged'))
const legacy = computed(() => {
  if (discovery.value?.legacy == null) return '无法核实旧版启动台的位置。'
  return discovery.value.legacy ? '发现同名文件，尚未核实版本。' : '附近未发现旧版启动台。'
})

// Use only the advertised preset and exact saved ports, including manual
// overrides. Several apps or endpoint labels can refer to a single port.
const ports = computed(() => {
  const values = new Set([10808])
  for (const entry of [...(props.settings?.endpoints ?? []), ...(props.settings?.entries ?? [])]) {
    const port = entry.port
    if (port !== null && Number.isInteger(port) && port > 0 && port <= 65535) values.add(port)
  }
  return [...values]
})
const results = ref<Record<number, string>>({})
let generation = 0
function reset() {
  generation++
  checking.value = failed.value = false
  discovery.value = undefined
  results.value = {}
}
watch([() => props.visible, ports], reset)
onBeforeUnmount(reset)

async function discover() {
  if (!props.visible || checking.value) return
  reset()
  const current = generation
  checking.value = true
  try {
    const reply = await invoke<Discovery>('setup_discover')
    if (current !== generation) return
    discovery.value = reply
    // Keep the queue short. Leaving or hiding the guide cancels later batches.
    const pending = ports.value.slice()
    while (pending.length && current === generation) {
      await Promise.all(pending.splice(0, 4).map(async port => {
        const status = await invoke<boolean>('check_port', { port })
          .then(open => open ? 'TCP 可连接' : 'TCP 未连通', () => '检测失败')
        if (current === generation) results.value[port] = status
      }))
    }
  } catch {
    if (current === generation) failed.value = true
  } finally {
    if (current === generation) checking.value = false
  }
}
function finish() {
  reset()
  emit('finish')
}
</script>

<template>
  <section class="setup" aria-label="首次使用引导">
    <div class="top">
      <ol aria-label="引导步骤">
        <li v-for="(item, i) of steps" :key="item.label" :aria-current="i === step ? 'step' : undefined">
          <span><Check v-if="i < step" :size="14" aria-hidden="true" /><template v-else>{{ i + 1 }}</template></span>{{ item.label }}
        </li>
      </ol>
      <button v-if="step < 2" id="setup-skip" type="button" @click="finish">跳过引导</button>
    </div>

    <h2 ref="title" tabindex="-1">{{ steps[step].title }}</h2>
    <template v-if="step === 0">
      <p>点击「开始检测」后才会检查下列项目。不会启动或重启应用，也不会更改系统代理。</p>
      <div class="row">
        <ScanSearch aria-hidden="true" />
        <div>
          <strong>应用安装位置</strong>
          <p>选择应用时再核对身份和可用功能。Skydive 与 ChatGPT / Codex 共用宿主。</p>
          <ul>
            <li v-for="(label, key) in apps" :key="key">
              {{ label }}<template v-if="discovery"> · {{ states[discovery[key]] }}</template>
            </li>
          </ul>
        </div>
      </div>
      <div class="row">
        <Network aria-hidden="true" />
        <div>
          <strong>本机代理入口</strong>
          <p>仅连接 127.0.0.1 上的 10808 预设和已保存端口。TCP 连通无法证明代理可用。</p>
          <ul class="ports">
            <li v-for="port in ports" :key="port">
              {{ port }}<template v-if="results[port]"> · {{ results[port] }}</template>
            </li>
          </ul>
        </div>
      </div>
      <div class="row">
        <ArchiveRestore aria-hidden="true" />
        <div>
          <strong>旧版 10808 应用启动台</strong>
          <p>只在本程序目录和上两级目录查找「10808 应用启动台.exe」，不读取历史内容。</p>
          <p v-if="discovery">{{ legacy }}</p>
        </div>
      </div>
      <p v-if="failed" class="error" role="alert">本机检测未完成。可重试或跳过，稍后手动选择应用。</p>
      <p v-else-if="checking || discovery" role="status">{{ checking ? '正在检测本机…' : '检测完成，未更改设置。' }}</p>
    </template>
    <template v-else-if="step === 1">
      <p>可以先沿用原设置。保存偏好后，下次启动时生效，正在运行的应用保持原样。</p>
      <div class="row">
        <MousePointerClick aria-hidden="true" />
        <div>
          <strong>选择应用</strong>
          <p>选好启动入口即可启动。想保留这个应用可点「加入常用」。Telegram Desktop 请使用内置代理。</p>
        </div>
        <button id="setup-launch" type="button" @click="emit('navigate', 'launch')">启动与检查</button>
      </div>
      <div v-if="writable" class="row">
        <Network aria-hidden="true" />
        <div>
          <strong>给常用端口命名</strong>
          <p>填写代理工具实际使用的 HTTP 或 mixed 端口。多个应用可共用一个入口。</p>
        </div>
        <button id="setup-endpoints" type="button" @click="emit('navigate', 'endpoints')">代理入口</button>
      </div>
      <div v-if="settings" class="row">
        <ArchiveRestore aria-hidden="true" />
        <div>
          <strong>从 10808 应用启动台迁移</strong>
          <p v-if="discovery">{{ legacy }}</p>
          <p v-if="!settings.warning">点「预览 10808 预设」核对缺少的应用和入口，确认后才补齐。旧版历史请另选副本预览。</p>
          <p v-else>当前偏好不可用，暂不能补齐预设。可查看本机备份与恢复选项。</p>
        </div>
        <button id="setup-transfer" type="button" @click="emit('navigate', 'transfer')">迁移与备份</button>
      </div>
      <div v-if="writable && settings?.entries.length" class="row">
        <LayoutGrid aria-hidden="true" />
        <div><strong>已保存 {{ settings.entries.length }} 个应用</strong><p>查看已保存的偏好，或把常用应用编成组合。</p></div>
        <button id="setup-overview" type="button" @click="emit('navigate', 'overview')">应用与组合</button>
      </div>
    </template>
    <template v-else>
      <p>两项都可以跳过，随时从主导航打开。</p>
      <div class="row">
        <PanelsTopLeft aria-hidden="true" />
        <div>
          <strong>Chrome 独立环境与监控</strong>
          <p>指定代理启动、隔离账号和资源监控无需扩展。要管理现有资料或动态换代理，可在「连接与权限」安装扩展。标签管理需另行授权。</p>
        </div>
        <button id="setup-chrome" type="button" @click="emit('navigate', 'chrome')">Chrome 管理</button>
      </div>
      <div class="row">
        <Sparkles aria-hidden="true" />
        <div>
          <strong>AI 辅助整理和分析</strong>
          <p>默认「仅用规则」。如需模型建议，可配置 Pi CLI 或 OpenAI 兼容服务，发送前先核对数据和接收地址。</p>
        </div>
        <button id="setup-ai" type="button" @click="emit('navigate', 'ai')">AI 服务</button>
      </div>
    </template>

    <div class="bottom">
      <button v-if="step > 0" id="setup-back" type="button" @click="step--">上一步</button>
      <button v-else id="setup-detect" :class="{ primary: !discovery }" type="button"
        :disabled="!visible || checking" @click="discover">
        <ScanSearch :size="16" aria-hidden="true" />{{ discovery || failed ? '重新检测' : '开始检测' }}
      </button>
      <button v-if="step < 2" id="setup-next" type="button" :class="{ primary: step > 0 || discovery }"
        :disabled="checking" @click="step++">
        {{ step === 0 && !discovery ? '跳过检测' : '下一步' }}<ArrowRight :size="15" aria-hidden="true" />
      </button>
      <button v-else id="setup-finish" type="button" class="primary" @click="finish">完成引导</button>
    </div>
  </section>
</template>

<style scoped>
.setup { padding: 18px 22px; background: var(--paper); border: 1px solid var(--border); border-radius: 13px; overflow-wrap: anywhere; }
.top, .bottom, ol, ul, li { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; }
.top, .bottom { justify-content: space-between; }
.top { min-height: 32px; margin-bottom: 18px; }
.top button, .row button { min-height: 32px; padding: 4px 10px; font-size: 13px; }
ol, ul { padding: 0; margin: 0; list-style: none; color: var(--muted); font-size: 13px; }
ol { gap: 18px; }
ol span { display: grid; place-items: center; width: 22px; height: 22px; border-radius: 50%; background: var(--wash); }
[aria-current] { color: var(--ink); font-weight: 600; }
[aria-current] span { color: var(--paper); background: var(--ink); }
h2 { font-size: 19px; }
h2 + p { margin: 4px 0 12px; }
.row { display: grid; grid-template-columns: auto minmax(0, 1fr) auto; align-items: center; gap: 12px; padding: 14px 0; border-top: 1px solid var(--border); }
.row > svg { width: 21px; color: var(--muted); align-self: start; }
.row p { margin-top: 3px; }
ul { margin-top: 8px; gap: 5px; }
ul li { display: block; background: var(--wash); padding: 3px 8px; color: var(--ink); border-radius: 5px; }
.ports { max-height: 102px; overflow: auto; font-variant-numeric: tabular-nums; }
.bottom { margin-top: 14px; }
@media (max-width: 650px) {
  .setup { padding: 14px; }
  ol { gap: 8px; }
  .row { grid-template-columns: auto minmax(0, 1fr); gap: 8px; }
  .row button { grid-column: 2; justify-self: start; }
}
</style>
