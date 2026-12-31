<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { History, Shield, Undo2 } from '@lucide/vue'
import type { ChromeWindow, OrganizerData, RecordCommand } from './chrome'
import { entryKinds, entryResults, historyLifetime, recentHistory, recordTime, ruleLimit, ruleMatches } from './chromeOrganizer'

const props = defineProps<{
  data: OrganizerData, windows: ChromeWindow[], busy: boolean, attempted: Set<string>
}>()
const emit = defineEmits<{ review: [command: RecordCommand] }>()
const pane = ref<'rules' | 'history'>()
const now = ref(Date.now())
const history = computed(() => recentHistory(props.data.history, now.value))
const rules = computed(() => props.data.rules.slice().sort((a, b) => b.at - a.at)
  .map(rule => ({ ...rule, matches: ruleMatches(rule, props.windows) })))

// The extension need not send a new revision when a deadline passes.
watch(() => props.data.history, (entries, _, cleanup) => {
  let timer: number | undefined
  function update() {
    now.value = Date.now()
    const deadlines = entries.flatMap(entry => [entry.at, entry.at + historyLifetime, entry.expiresAt ?? 0])
    const next = Math.min(...deadlines.filter(time => time > now.value))
    if (Number.isFinite(next)) timer = window.setTimeout(update, Math.min(next - now.value, historyLifetime))
  }
  update()
  cleanup(() => window.clearTimeout(timer))
}, { immediate: true })
</script>

<template>
  <section class="records" aria-label="本资料的保护与整理记录">
    <div class="line">
      <button type="button" id="protection-rules" :aria-expanded="pane === 'rules'" :disabled="busy"
        @click="pane = pane === 'rules' ? undefined : 'rules'">
        <Shield :size="15" aria-hidden="true" />保护规则 · {{ data.rules.length }}
      </button>
      <button type="button" id="organizer-history" :aria-expanded="pane === 'history'" :disabled="busy"
        @click="pane = pane === 'history' ? undefined : 'history'">
        <History :size="15" aria-hidden="true" />整理历史 · {{ history.length }}
      </button>
      <small>本资料的全部普通窗口</small>
    </div>
    <div v-if="pane === 'rules'" class="list" aria-label="保护规则">
      <div class="intro">
        <h2>保护规则 · {{ rules.length }} / {{ ruleLimit }}</h2>
        <p>在标签的「管理」中添加。页面规则匹配完整网址，站点规则匹配完整主机名。手动或自动整理时都不会关闭、休眠或分组受保护的页面。</p>
        <p v-if="rules.length >= ruleLimit" class="error">规则已达上限，请先解除不再需要的规则。</p>
      </div>
      <p v-if="!rules.length" class="row">本资料还没有保护规则。</p>
      <div v-for="rule in rules" :key="rule.id" class="row line">
        <div class="grow">
          <strong>{{ rule.scope === 'page' ? '页面' : '站点' }} · <bdi>{{ rule.host }}</bdi></strong>
          <small>{{ recordTime.format(rule.at) }} 添加 · #{{ rule.id.slice(0, 8) }}</small>
          <small>{{ rule.matches }}</small>
        </div>
        <button type="button" class="danger" :disabled="busy" :aria-label="'解除保护规则 ' + rule.id.slice(0, 8)"
          @click="emit('review', { kind: 'removeRule', entryId: rule.id })">解除保护</button>
      </div>
    </div>
    <div v-if="pane === 'history'" class="list" aria-label="整理历史">
      <div class="intro">
        <div class="line">
          <h2 class="grow">整理历史 · 近 7 天，最多 50 条</h2>
          <button type="button" id="clear-organizer-history" class="danger" :disabled="busy || !history.length"
            @click="emit('review', { kind: 'clearHistory' })">清空历史</button>
        </div>
        <p>当前连接最多保留 10 次操作的恢复信息，每次在 10 分钟内可尝试一次。过期或断开后无法恢复。</p>
      </div>
      <p v-if="!history.length" class="row">本资料近 7 天没有整理记录。</p>
      <div v-for="entry in history" :key="entry.id" class="row line">
        <div class="grow">
          <strong>{{ entryKinds[entry.kind] }} · {{ entryResults[entry.status] }}</strong>
          <small>{{ recordTime.format(entry.at) }} · 整理完成 {{ entry.completed }} / {{ entry.requested }} 页 · #{{ entry.id.slice(0, 8) }}</small>
          <small v-if="attempted.has(entry.id)">已提交恢复，请核对 Chrome</small>
          <small v-else-if="entry.expiresAt && entry.expiresAt > now">可恢复至 {{ recordTime.format(entry.expiresAt) }}</small>
          <small v-else-if="entry.expiresAt">恢复已过期</small>
          <small v-else-if="entry.status.startsWith('restore')">已使用恢复机会</small>
          <small v-else>不可恢复</small>
        </div>
        <button v-if="entry.expiresAt && entry.expiresAt > now && !attempted.has(entry.id)" type="button"
          class="restore" :disabled="busy" :aria-label="'尝试恢复 ' + recordTime.format(entry.at) + ' 的' + entryKinds[entry.kind]"
          @click="emit('review', { kind: 'restore', entryId: entry.id })">
          <Undo2 :size="14" aria-hidden="true" />尝试恢复
        </button>
      </div>
    </div>
  </section>
</template>

<style scoped>
.records, .intro { display: grid; grid-template-columns: minmax(0, 1fr); gap: 8px; }
.line { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; }
.grow { flex: 1 1 170px; min-width: 0; }
.list { background: var(--paper); border: 1px solid var(--border); border-radius: 12px; overflow: auto; max-height: 46vh; }
.intro, .row { padding: 9px 13px; }
.intro { background: var(--wash); gap: 5px; }
.row { border-top: 1px solid var(--border); }
.row small { display: block; margin-top: 2px; }
button { min-height: 32px; padding-inline: 10px; font-size: 13px; }
button[aria-expanded="true"] { background: var(--selected); border-color: var(--ink); }
.danger:enabled { color: var(--accent); }
</style>
