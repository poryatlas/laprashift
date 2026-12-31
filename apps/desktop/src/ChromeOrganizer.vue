<script setup lang="ts">
import { computed, reactive, ref } from 'vue'
import { Copy, FolderPlus, Moon, Shield } from '@lucide/vue'
import { groupable, validGroup, type ChromeWindow, type OrganizerCommand } from './chrome'
import { canKeep, defaultKeep, idleDurations, organize, proposal, type Member, type Suggestion } from './chromeOrganizer'

const props = defineProps<{ current: ChromeWindow, busy: boolean }>()
const emit = defineEmits<{ review: [command: OrganizerCommand] }>()
const idleMinutes = ref(120)
const protectedIds = reactive(new Set<number>())
const manualKeep = new Set<number>()
const siteDrafts = new Map<string, { name: string, selected: number[] }>()
const plan = ref(organize(props.current.tabs, idleMinutes.value, Date.now(), protectedIds))
const counts = computed(() => ({
  duplicate: plan.value.groups.filter(group => group.kind === 'closeDuplicates').length,
  idle: plan.value.groups.find(group => group.kind === 'discardIdle')?.members.length ?? 0,
  site: plan.value.groups.filter(group => group.kind === 'classifyTabs').length,
}))

function recalculate() {
  const next = organize(props.current.tabs, idleMinutes.value, Date.now(), protectedIds)
  // A site may disappear entirely while its tabs qualify for idle review.
  const previous = plan.value.groups
  for (const group of previous) {
    if (group.kind === 'classifyTabs') siteDrafts.set(group.host, { name: group.name, selected: group.selected })
  }
  for (const group of next.groups) {
    if (group.kind === 'closeDuplicates') {
      const old = previous.find(item => item.kind === 'closeDuplicates' && item.id === group.id)
      if (old?.kind === 'closeDuplicates') {
        group.keepTabId = old.keepTabId
        group.selected = old.selected
      }
    }
    if (group.kind === 'classifyTabs') {
      const draft = siteDrafts.get(group.host)
      if (draft) {
        group.name = draft.name
        group.selected = draft.selected.filter(id => !protectedIds.has(id) && group.members.some(page => page.tab.id === id))
      }
    }
  }
  plan.value = next
}

function chooseKeep(group: Suggestion, id: number) {
  if (group.kind !== 'closeDuplicates') return
  manualKeep.add(group.id)
  group.keepTabId = id
  group.selected = group.selected.filter(selected => selected !== id)
}
function protect(id: number, group?: Suggestion) {
  if (protectedIds.has(id)) protectedIds.delete(id)
  else protectedIds.add(id)
  if (!group) return
  group.selected = group.selected.filter(selected => selected !== id)
  if (group.kind === 'closeDuplicates' && !manualKeep.has(group.id)) {
    group.keepTabId = defaultKeep(group.members, protectedIds)
    group.selected = group.selected.filter(selected => selected !== group.keepTabId)
  }
}
function selectable(group: Suggestion, page: Member) {
  if (page.reason || protectedIds.has(page.tab.id)) return false
  if (group.kind === 'closeDuplicates' && (group.keepTabId == null || group.keepTabId === page.tab.id)) return false
  return group.selected.includes(page.tab.id) || group.selected.length < (group.kind === 'classifyTabs' ? 50 : 20)
}
function lastUsed(page: Member) {
  if (page.tab.active) return ''
  const minutes = page.minutes
  if (minutes === null) return '最近使用时间未知'
  if (minutes < 60) return minutes + ' 分钟前使用'
  if (minutes < 1440) return Math.floor(minutes / 60) + ' 小时前使用'
  return Math.floor(minutes / 1440) + ' 天前使用'
}
const verbs = { closeDuplicates: '关闭', discardIdle: '休眠', classifyTabs: '分组' }
function review(group: Suggestion) {
  const command = proposal(group, props.current.id, protectedIds)
  if (command && !props.busy) emit('review', command)
}
</script>

<template>
  <section class="organizer" aria-label="自动整理建议">
    <div class="box overview">
      <div class="line">
        <h2 class="grow">重复 {{ counts.duplicate }} 组 · 闲置 {{ counts.idle }} 页 · 站点分类 {{ counts.site }} 组</h2>
        <button type="button" :disabled="busy" @click="recalculate">重新计算</button>
      </div>
      <div class="line">
        <label>闲置至少
          <select v-model="idleMinutes" aria-label="闲置时长" :disabled="busy" @change="recalculate">
            <option v-for="[value, label] in idleDurations" :key="value" :value="value">{{ label }}</option>
            <option :value="0">暂不建议休眠</option>
          </select>
        </label>
        <small>更改时长或重新计算会清空休眠勾选。</small>
      </div>
      <p>仅在本机分析此窗口的 {{ current.tabs.length }} 页。先排查重复页，再检查闲置，最后按站点分组。每次只执行你确认的一项。</p>
      <p>请先保护含草稿、通话或下载的页面。提交、离开整理或资料变化后，本轮保护失效。已设的页面和站点保护仍然有效。</p>
      <div v-if="protectedIds.size" class="line">
        <Shield :size="14" aria-hidden="true" />本轮已保护 {{ protectedIds.size }} 页
      </div>
    </div>
    <p v-if="!plan.groups.length" class="notice">没有符合条件的整理建议。可调整闲置时长或查看跳过原因。</p>
    <section v-for="(group, index) in plan.groups" :key="index" class="box suggestion" :class="group.kind">
      <div class="intro">
        <template v-if="group.kind === 'closeDuplicates'">
          <h2><Copy :size="16" aria-hidden="true" />重复页 · 完整网址相同 · {{ group.members.length }} 页</h2>
          <p>优先保留当前页或受保护页，其次保留最近使用的页面。同址页面的草稿可能不同，请逐页核对。</p>
          <p v-if="group.keepTabId == null">没有可核实的保留页，暂不能关闭。</p>
          <p v-else-if="!group.members.some(page => !page.reason && page.tab.id !== group.keepTabId && !protectedIds.has(page.tab.id))">
            保留页以外的页面均受保护。
          </p>
        </template>
        <template v-else-if="group.kind === 'discardIdle'">
          <h2><Moon :size="16" aria-hidden="true" />闲置休眠 · {{ group.members.length }} 页</h2>
          <p>标签仍在，再次访问会重新加载。无法判断是否有未提交的表单。</p>
        </template>
        <template v-else>
          <h2><FolderPlus :size="16" aria-hidden="true" />按站点分类 · <bdi>{{ group.host }}</bdi></h2>
          <label>新组名称
            <input class="grow" v-model="group.name" type="text" autocomplete="off" :disabled="busy"
              :aria-invalid="!validGroup(group.name)" />
          </label>
          <p v-if="!validGroup(group.name)" class="error">名称需为 1 至 24 个字符，不能含控制字符。</p>
        </template>
      </div>
      <div v-for="page in group.members" :key="page.tab.id" class="line member"
        :class="{ checked: group.selected.includes(page.tab.id) }">
        <div class="grow">
          <bdi>{{ page.position }}. {{ page.tab.title || '无标题' }}</bdi>
          <small><bdi>{{ page.tab.host }}</bdi>
            <template v-if="page.reason"> · {{ page.reason }}</template>
            <template v-if="lastUsed(page)"> · {{ lastUsed(page) }}</template>
          </small>
        </div>
        <div class="line options">
          <label v-if="group.kind === 'closeDuplicates'">
            <input type="radio" :name="'keep-' + group.id" :checked="group.keepTabId === page.tab.id"
              :disabled="busy || !canKeep(page)" :aria-label="'保留第 ' + page.position + ' 页'"
              @change="chooseKeep(group, page.tab.id)" />保留
          </label>
          <label>
            <input v-model="group.selected" type="checkbox" :value="page.tab.id"
              :aria-label="verbs[group.kind] + '第 ' + page.position + ' 页'"
              :disabled="busy || !selectable(group, page)" />{{ verbs[group.kind] }}
          </label>
          <button v-if="!page.reason" type="button" :aria-pressed="protectedIds.has(page.tab.id)" :disabled="busy"
            :aria-label="'本轮保护第 ' + page.position + ' 页'" @click="protect(page.tab.id, group)">
            {{ protectedIds.has(page.tab.id) ? '取消本轮保护' : '本轮保护' }}
          </button>
        </div>
      </div>
      <div class="line footer">
        <small class="grow">已选 {{ group.selected.length }} 页 · 每次{{ group.kind === 'classifyTabs' ? ' 2 至 50 页' : '最多 20 页' }}</small>
        <button type="button" class="review-button" :class="group.kind === 'closeDuplicates' ? 'danger' : 'primary'"
          :disabled="busy || !proposal(group, current.id, protectedIds)" @click="review(group)">
          预览{{ verbs[group.kind] }}
        </button>
      </div>
    </section>
    <details v-if="plan.skipped.length" class="box">
      <summary>已跳过 {{ plan.skipped.length }} 页 · 查看原因</summary>
      <div v-for="page in plan.skipped" :key="page.tab.id" class="line member">
        <div class="grow">
          <bdi>{{ page.position }}. {{ page.tab.title || '无标题' }}</bdi>
          <small>{{ page.reason }}<template v-if="lastUsed(page)"> · {{ lastUsed(page) }}</template></small>
        </div>
        <button v-if="!page.tab.active && groupable(page.tab)" type="button" :disabled="busy"
          :aria-pressed="protectedIds.has(page.tab.id)" :aria-label="'本轮保护第 ' + page.position + ' 页'"
          @click="protect(page.tab.id)">{{ protectedIds.has(page.tab.id) ? '取消本轮保护' : '本轮保护' }}</button>
      </div>
    </details>
  </section>
</template>

<style scoped>
.organizer, .overview, .suggestion .intro { display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; }
.box { background: var(--paper); border: 1px solid var(--border); border-radius: 12px; }
.overview, .intro, .member, .footer, summary { padding: 10px 13px; }
.overview { background: var(--wash); gap: 6px; }
.line, label { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
.options, .options label { gap: 6px; font-size: 13px; }
.grow { flex: 1 1 180px; min-width: 0; }
.intro h2 { flex-wrap: wrap; }
.member, .footer { border-top: 1px solid var(--border); }
.checked { background: var(--selected); }
button, select, input[type="text"] { min-height: 32px; font-size: 13px; padding-inline: 9px; }
select, input[type="text"] {
  font-family: inherit; color: var(--ink); background: var(--paper); border: 1px solid var(--border); border-radius: 7px;
}
select, label:has(input:enabled) { cursor: pointer; }
input:is([type="checkbox"], [type="radio"]) { width: 16px; height: 16px; accent-color: var(--ink); margin: 0; }
.danger { color: var(--accent); }
</style>
