<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, reactive, ref, shallowRef, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { Clock3 } from '@lucide/vue'
import {
  message, type ChromeSchedule, type ChromeWindow, type Profile, type ScheduleAction, type ScheduleChange, type ScheduleOptions,
} from './chrome'
import { idleDurations, recordTime } from './chromeOrganizer'

const props = defineProps<{
  profile: Profile, current: ChromeWindow, windowName: string, busy: boolean, active?: ChromeSchedule | null
}>()
const emit = defineEmits<{ change: [change: ScheduleChange], review: [command: ScheduleAction] }>()
const form = reactive({ group: false, duplicates: false, idle: false, minutes: 120, interval: 30 })
const allowGroup = ref(false)
const preview = shallowRef<{ token: number, actions: ScheduleAction[] }>()
const checking = ref(false)
const error = ref('')
const heading = ref<HTMLElement>()
const previewButton = ref<HTMLButtonElement>()
const selected = ref<number[]>([])
const settings = computed<ScheduleOptions>(() => props.active?.options ?? {
  session: props.profile.session, windowId: props.current.id, group: form.group, duplicates: form.duplicates,
  idleMinutes: form.idle ? form.minutes : null, intervalMinutes: form.interval,
})
const summary = computed(() => [
  settings.value.group && '按站点自动分组',
  settings.value.duplicates && '检查闲置至少 24 小时的重复页',
  settings.value.idleMinutes && '检查闲置至少 ' + settings.value.idleMinutes + ' 分钟的页面',
].filter(Boolean).join(' · '))
const results: Record<string, string> = {
  empty: '没有符合条件的页面', review: '已生成待核对清单', busy: '其他操作进行中，已跳过',
  stale: '资料状态已改变，原清单失效', protected: '页面状态变化或受保护，已跳过',
  clock: '系统时间发生变化或唤醒延迟，请重新设置',
  partial: '仅完成部分操作，请核对整理历史', storage: '记录保存失败，请核对 Chrome',
  verify: '无法核实分组结果，请核对 Chrome',
}
const outcome = computed(() => {
  const plan = props.active
  if (!plan?.result) return '尚未检查'
  const grouped = '已分组 ' + plan.count + ' 页'
  if (plan.result === 'classifyTabs') return grouped
  const status = results[plan.result] ?? '检查失败，请核对 Chrome 和整理历史'
  return plan.count > 0 ? grouped + ' · ' + status : status
})
const labels = { classifyTabs: '自动分组', discardIdle: '待确认休眠', closeDuplicates: '待确认关闭重复页' }
const rows = computed(() => (preview.value?.actions ?? props.active?.review ?? []).map(action => {
  const { tabs } = props.current
  const keeper = action.kind === 'closeDuplicates' ? action.keepTabId : null
  const pages = tabs.map((tab, index) => ({ tab, position: index + 1 }))
  return {
    action, keep: pages.find(page => page.tab.id === keeper),
    targets: pages.filter(page => action.tabIds.includes(page.tab.id)),
  }
}))
let generation = 0
let timer: number | undefined
let deadline = 0
function reset(reason = '') {
  generation++
  checking.value = allowGroup.value = false
  error.value = reason
  preview.value = undefined
  selected.value = []
  window.clearTimeout(timer)
}
function cancel(reason = '') {
  reset(reason)
  void nextTick(() => previewButton.value?.focus())
}
onBeforeUnmount(() => reset())
watch([() => props.profile.revision, () => props.active?.token, () => props.active?.lastAt, () => props.active?.reviewAt], () => {
  reset(preview.value || checking.value ? '资料或计划已变化，请重新预览。' : '')
})
async function check() {
  if (!summary.value || props.busy || props.active || checking.value || preview.value) return
  reset()
  const request = generation
  checking.value = true
  try {
    const response = await invoke<{ token: number, actions: ScheduleAction[] }>('chrome_schedule_preview', {
      options: settings.value, revision: props.profile.revision,
    })
    if (generation !== request || props.busy || props.active) return
    preview.value = response
    deadline = Date.now() + 60_000
    timer = window.setTimeout(() => cancel('预览已过期，请重新核对。'), 60_000)
    void nextTick(() => heading.value?.focus())
  } catch (failure) {
    if (generation === request) error.value = message(failure)
  } finally {
    if (generation === request) checking.value = false
  }
}
function start() {
  if (props.busy || props.active || !preview.value || allowGroup.value !== settings.value.group) return
  if (Date.now() >= deadline) return cancel('预览已过期，请重新核对。')
  const change = { kind: 'start' as const, token: preview.value.token, allowGroup: allowGroup.value }
  reset()
  emit('change', change)
}
function chosen(action: ScheduleAction) {
  return action.tabIds.filter(id => selected.value.includes(id))
}
function recheck() {
  if (!props.active?.nextAt || props.active.running || props.busy) return
  selected.value = []
  emit('change', { kind: 'review', token: props.active.token, revision: props.profile.revision })
}
function review(action: ScheduleAction) {
  const tabIds = chosen(action)
  if (!props.active || props.busy || !tabIds.length || action.kind === 'classifyTabs') return
  emit('review', { ...action, tabIds })
}
</script>

<template>
  <section class="schedule" aria-label="本次连接的定时整理" @keydown.esc="preview && cancel()">
    <div class="box">
      <div class="line">
        <h2 ref="heading" class="grow" tabindex="-1">
          <Clock3 :size="16" aria-hidden="true" />
          {{ active ? (active.running ? '正在检查' : active.nextAt ? '定时整理已开启' : '定时整理已暂停') : preview ? '核对定时整理' : '设置定时整理' }}
        </h2>
        <button v-if="active" type="button" id="schedule-stop" :disabled="busy"
          @click="emit('change', { kind: 'stop', token: active.token })">停止计划</button>
      </div>
      <p><bdi>{{ profile.alias }}</bdi> · {{ windowName }} · {{ current.tabs.length }} 页 · 仅此普通窗口，包含以后新开的页面</p>
      <template v-if="active || preview">
        <strong>每 {{ settings.intervalMinutes }} 分钟 · {{ summary }}</strong>
        <template v-if="active">
          <p role="status">上次{{ active.lastAt ? ' ' + recordTime.format(active.lastAt) + ' · ' + outcome : '尚未检查' }}</p>
          <p v-if="active.nextAt && !active.running">下次 {{ recordTime.format(active.nextAt) }}</p>
          <p v-if="!active.nextAt" class="notice">已暂停，不会自动重试。请核对结果，停止计划后重新设置。</p>
          <p v-if="active.running">停止计划会取消后续检查，已发出的分组仍可能完成。</p>
          <div v-if="active.nextAt && (settings.duplicates || settings.idleMinutes)" class="line">
            <button type="button" id="schedule-recheck" :disabled="busy || active.running" @click="recheck">重新检查待核对项</button>
            <small v-if="active.reviewAt">{{ recordTime.format(active.reviewAt) }} · {{ rows.length ? rows.length + ' 批待核对' : '暂无待核对项' }}</small>
            <small v-else>仅更新清单，不触发自动分组</small>
          </div>
        </template>
        <p v-else>下方为当前快照的试运行结果。首次检查在 {{ settings.intervalMinutes }} 分钟后，届时重新读取窗口。</p>
      </template>
      <template v-else>
        <div class="line">
          <label>检查间隔
            <select v-model="form.interval" aria-label="检查间隔" :disabled="busy || checking">
              <option v-for="value in [15, 30, 60, 120]" :key="value" :value="value">{{ value }} 分钟</option>
            </select>
          </label>
        </div>
        <label><input v-model="form.group" id="schedule-group" type="checkbox" :disabled="busy || checking" />
          同一主机名至少 2 页时自动新建分组</label>
        <div class="line">
          <label><input v-model="form.idle" id="schedule-idle" type="checkbox" :disabled="busy || checking" />
            列出闲置页，确认后休眠</label>
          <select v-if="form.idle" v-model="form.minutes" aria-label="定时整理闲置时长" :disabled="busy || checking">
            <option v-for="[value, label] in idleDurations" :key="value" :value="value">至少 {{ label }}</option>
          </select>
        </div>
        <label><input v-model="form.duplicates" id="schedule-duplicates" type="checkbox" :disabled="busy || checking" />
          列出完整网址相同、闲置至少 24 小时的较旧副本，确认后关闭</label>
      </template>
      <p>每轮每项最多 5 页。优先保留当前页或最近使用的副本。重复页不分组、不休眠。已列为闲置的页面不分组。</p>
      <p>跳过受保护、活动、固定、分组、发声、加载、休眠和不可自动回收的页面。请先在「分类与标签」保护含草稿、通话或下载的页面。</p>
      <p>仅用本机规则，收起到托盘后继续。关窗、断开或退出即停止，重连后需重新开启。休眠和关闭始终由你逐批确认。</p>
      <p v-if="error" role="alert" class="error">{{ error }}</p>
      <div v-if="!active && !preview" class="line">
        <button ref="previewButton" type="button" id="schedule-preview" class="primary"
          :disabled="busy || checking || !summary" @click="check">{{ checking ? '核对中…' : '预览计划' }}</button>
        <small>默认关闭，同时只能开启一个计划</small>
      </div>
    </div>
    <p v-if="preview && !rows.length" class="notice">当前没有符合条件的页面。开启后仍会按计划检查。</p>
    <div v-for="{ action, keep, targets } in rows" :key="action.kind" class="box">
      <strong>{{ labels[action.kind] }} · {{ targets.length }} 页
        <bdi v-if="action.kind === 'classifyTabs'"> · {{ action.name }}</bdi>
      </strong>
      <p v-if="keep">保留第 {{ keep.position }} 页 · <bdi>{{ keep.tab.title || '无标题' }}</bdi></p>
      <label v-for="{ tab, position } in targets" :key="tab.id" class="member">
        <input v-if="active" v-model="selected" :disabled="busy || active.running" type="checkbox" :value="tab.id"
          :aria-label="labels[action.kind] + '第 ' + position + ' 页'" />
        <bdi class="grow">{{ position }}. {{ tab.title || '无标题' }}</bdi><small><bdi>{{ tab.host }}</bdi></small>
      </label>
      <div v-if="active" class="line">
        <button type="button" :disabled="busy || active.running || !chosen(action).length" @click="review(action)">
          {{ action.kind === 'closeDuplicates' ? '核对关闭' : '核对休眠' }}
        </button>
        <small>页面或资料有变化时清单失效。可在「分类与标签」查看整理历史与恢复选项。</small>
      </div>
    </div>
    <div v-if="preview" class="box">
      <label v-if="settings.group"><input v-model="allowGroup" type="checkbox" id="schedule-allow-group" :disabled="busy" />
        允许在本窗口按以上规则自动分组，无需逐次确认</label>
      <div class="line">
        <button type="button" class="primary" id="schedule-start" :disabled="busy || (settings.group && !allowGroup)"
          @click="start">确认开启计划</button>
        <button type="button" :disabled="busy" @click="cancel()">返回修改</button>
        <small>本次预览 60 秒内有效</small>
      </div>
    </div>
  </section>
</template>

<style scoped>
.schedule, .box { display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; }
.box { background: var(--paper); border: 1px solid var(--border); border-radius: 12px; padding: 14px; }
.line, label, h2 { display: flex; align-items: center; gap: 8px; }
.line { flex-wrap: wrap; }
.member { padding-top: 8px; border-top: 1px solid var(--border); }
.grow { flex: 1 1 160px; min-width: 0; }
button, select { font-size: 13px; min-height: 32px; padding-inline: 10px; }
select { color: var(--ink); background: var(--paper); border: 1px solid var(--border); border-radius: 7px; font-family: inherit; }
select, label:has(input:enabled) { cursor: pointer; }
input { width: 16px; height: 16px; flex-shrink: 0; accent-color: var(--ink); margin: 0; }
</style>
