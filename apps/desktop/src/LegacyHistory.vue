<script setup lang="ts">
import { Database, FolderOpen, Trash2 } from '@lucide/vue'
import { invoke } from '@tauri-apps/api/core'
import { computed, ref, shallowRef, watch } from 'vue'
import { size, total, type Bytes } from './trafficReport'

type Kind = 'monitor' | 'quality'
interface Stats {
  first: number
  last: number
  rows: number
  valid: number
  missing: number
  baseline: number
  core: Bytes | null
  apps: (Bytes | null)[]
  probes: number
  success: number
}
interface Report { kind: Kind, total: Stats, days: Stats[] }
interface History { revision: number, entries: Report[] }
interface Preview { token: number, report: Report }

const props = defineProps<{ visible: boolean }>()
const labels = { monitor: '流量', quality: '质量' }
const apps = ['T3 Code', 'Discord', 'Codex']
const messages: Record<string, string> = {
  legacy_name: '请选择原文件名为 monitor.sqlite3 或 quality.sqlite3 的副本。',
  legacy_source: '无法只读打开文件。请停止旧版写入，将数据库和对应的 WAL 一起复制到本机固定磁盘的普通文件夹。',
  legacy_folder: '请把副本从系统临时目录根部移到单独的文件夹，避免在源目录中写入临时文件。',
  legacy_invalid: '数据库结构、记录或 WAL 校验失败。请确认旧版已停止写入，重新复制完整文件。',
  legacy_empty: '这份副本没有可导入的记录。请确认是否遗漏同名的 -wal 文件。',
  legacy_limit: '超过导入上限。文件含 WAL 最多 512 MiB，最多 1,000 万条、366 个 UTC 日，流量须在安全整数范围内。',
  legacy_storage: '无法读写本机旧版历史，请检查数据目录及磁盘空间。',
  legacy_temp: '无法创建临时副本，请检查本机临时目录和可用空间。',
  legacy_cleanup: '临时副本未能完全清理，请检查系统临时目录下的 LapraShift-legacy 文件夹。',
  legacy_changed: '预览已过期或已保存的记录发生变化，请刷新后重新选择。',
  busy: '请先完成其他正在进行的操作。',
  hidden: '请恢复窗口后再试。',
}
const saved = shallowRef<History>()
const preview = shallowRef<Preview>()
const selected = ref<Record<string, number>>({})
const progress = ref('')
const notice = ref('')
const error = ref('')
const disabled = computed(() => !props.visible || !!progress.value)
const replacing = computed(() => saved.value?.entries.some(r => r.kind === preview.value?.report.kind))
const panels = computed(() => {
  const reports = (saved.value?.entries ?? []).map(report => ({ report, draft: false }))
  if (preview.value) reports.unshift({ report: preview.value.report, draft: true })
  return reports.map(({ report, draft }) => {
    const key = draft ? 'preview' : report.kind
    const stats = report.days[selected.value[key]] ?? report.total
    return { report, draft, key, stats, name: (draft ? '预览' : '已保存') + ' · 旧版' + labels[report.kind] }
  })
})

function utc(seconds: number) {
  return new Date(seconds * 1000).toISOString().slice(0, 19).replace('T', ' ')
}

function amount(bytes: Bytes | null) {
  return bytes ? '上传 ' + size(bytes.up) + ' · 下载 ' + size(bytes.down) : '没有可统计的流量记录'
}

function appTotal(stats: Stats) {
  const values = stats.apps.filter((b): b is Bytes => !!b)
  return values.length ? size(values.reduce((sum, b) => sum + b.up + b.down, 0)) : '—'
}

let session = 0
watch(() => props.visible, (visible, _, onCleanup) => {
  onCleanup(() => session++)
  saved.value = preview.value = undefined
  notice.value = error.value = ''
  selected.value = {}
  if (visible) void run('read')
}, { immediate: true })

async function run(action: 'read' | 'preview' | 'import' | 'remove', kind?: Kind) {
  if (disabled.value) return
  const current = session
  notice.value = error.value = ''
  progress.value = {
    read: '正在读取本机汇总…', preview: '正在选择并校验副本…',
    import: '正在确认导入…', remove: '正在确认删除…',
  }[action]
  try {
    if (action === 'preview') {
      preview.value = undefined
      delete selected.value.preview
      const result = await invoke<Preview | null>('legacy_preview')
      if (current === session) preview.value = result ?? undefined
      return
    }
    let result: History
    if (action === 'import') {
      if (!preview.value) return
      result = await invoke('legacy_import', { token: preview.value.token })
    } else if (action === 'remove') {
      if (!saved.value || !kind || preview.value) return
      result = await invoke('legacy_remove', { kind, revision: saved.value.revision })
    } else {
      result = await invoke('legacy_history')
    }
    if (current !== session) return
    saved.value = result
    preview.value = undefined
    selected.value = {}
    if (action !== 'read') notice.value = action === 'import' ? '已保存旧版日汇总。' : '已删除该类旧版汇总。'
  } catch (cause) {
    if (current !== session) return
    if (cause === 'legacy_cancelled') notice.value = '已取消，汇总未更改。'
    else error.value = messages[String(cause)] ?? '本机旧版历史操作失败，请刷新后重试。'
    if (cause === 'legacy_changed') preview.value = undefined
  } finally {
    progress.value = ''
    if (current !== session && props.visible) void run('read')
  }
}
</script>

<template>
  <section class="legacy" aria-label="旧版历史">
    <div class="row">
      <h2><Database :size="16" aria-hidden="true" />旧版历史</h2>
      <button id="legacy-preview" type="button" :disabled="disabled || !saved || !!preview" @click="run('preview')">
        <FolderOpen :size="15" aria-hidden="true" />选择副本并预览
      </button>
    </div>
    <p>请先停止旧启动台的记录，复制 monitor.sqlite3 或 quality.sqlite3。如有同名 -wal 文件，请一起复制到本机同一文件夹。单份含 WAL 最多 512 MiB。</p>
    <p>只读所选副本，确认后按 UTC 日单独保存汇总，不保留节点、路径或逐条记录。流量和质量各保留一份，均不计入新版统计。</p>
    <p v-if="progress || notice" role="status">{{ progress || notice }}</p>
    <div v-if="error" class="row">
      <p class="error" role="alert">{{ error }}</p>
      <button type="button" :disabled="disabled" @click="run('read')">刷新汇总</button>
    </div>
    <p v-if="saved && !panels.length && !progress && !error">尚未导入旧版历史。</p>
    <section v-for="{ key, name, draft, report, stats } in panels" :key="key" class="record"
      :class="{ draft }" :aria-label="name">
      <div class="row">
        <strong>{{ name }}</strong>
        <select v-model="selected[key]" :aria-label="name + '查看日期（UTC）'" :disabled="disabled">
          <option :value="undefined">全部 {{ report.days.length }} 天</option>
          <option v-for="(day, i) in report.days" :key="day.first" :value="i">{{ utc(day.first).slice(0, 10) }}</option>
        </select>
      </div>
      <p>{{ utc(stats.first) }} 至 {{ utc(stats.last) }} UTC · {{ stats.rows.toLocaleString('zh-CN') }} 条记录</p>
      <template v-if="report.kind === 'monitor'">
        <div class="metrics">
          <div>
            <span>内核总量</span>
            <strong>{{ size(total(stats.core)) }}</strong>
            <small>{{ amount(stats.core) }}</small>
          </div>
          <div v-for="(app, i) in apps" :key="app">
            <span>{{ app }} 估算</span>
            <strong>{{ size(total(stats.apps[i])) }}</strong>
            <small>{{ amount(stats.apps[i]) }}</small>
          </div>
        </div>
        <p>应用估算合计 {{ appTotal(stats) }} · 内核有效 {{ stats.valid }} 次 · 缺测 {{ stats.missing }} 次 · 基线 {{ stats.baseline }} 次。</p>
        <p>内核包含其他应用，不能与应用估算相加。Codex 沿用旧版分组，含 ChatGPT 和 Skydive。记录数含资源采样。</p>
      </template>
      <template v-else>
        <div class="row">
          <strong>成功率 {{ stats.probes ? (stats.success * 100 / stats.probes).toFixed(1) + '%' : '—' }}</strong>
          <span>HTTPS 检测 {{ stats.probes }} 次 · 成功 {{ stats.success }} 次 · 失败 {{ stats.probes - stats.success }} 次</span>
        </div>
        <p>缺测标记 {{ stats.missing }} 条（采样间隔异常或本地采样异常）。成功率仅统计实际检测，事件记录不计为失败。</p>
      </template>
      <template v-if="draft">
        <p>将导入全部 {{ report.days.length }} 天共 {{ report.total.rows.toLocaleString('zh-CN') }} 条记录的汇总。{{ replacing ? '会完整替换已保存的同类汇总，不会累加。' : '' }}</p>
        <div class="row">
          <button id="legacy-import" type="button" class="primary" :disabled="disabled" @click="run('import')">
            {{ replacing ? '替换同类汇总' : '导入日汇总' }}
          </button>
          <button type="button" :disabled="disabled" @click="preview = undefined; notice = error = ''">取消预览</button>
        </div>
      </template>
      <button v-else :id="'legacy-remove-' + report.kind" type="button"
        :disabled="disabled || !!preview" @click="run('remove', report.kind)">
        <Trash2 :size="14" aria-hidden="true" />删除全部旧版{{ labels[report.kind] }}汇总
      </button>
    </section>
  </section>
</template>

<style scoped>
.legacy, .record { display: grid; gap: 8px; min-width: 0; }
.legacy { background: var(--paper); border: 1px solid var(--border); border-radius: 12px; padding: 18px; overflow-wrap: anywhere; }
.row { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 14px; }
h2, .record .row:first-child strong { margin-right: auto; }
button, select { min-height: 32px; padding-inline: 10px; font-size: 13px; }
select { color: var(--ink); background: var(--paper); border: 1px solid var(--border); border-radius: 7px; }
.record { padding: 12px; background: var(--wash); border: 1px solid var(--border); border-radius: 10px; font-size: 13px; font-variant-numeric: tabular-nums; }
.draft { background: var(--selected); border-color: var(--muted); }
.record > button { justify-self: start; }
.metrics { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(180px, 100%), 1fr)); gap: 10px; }
.metrics span { display: block; color: var(--muted); }
.metrics strong { font-size: 16px; }
</style>
