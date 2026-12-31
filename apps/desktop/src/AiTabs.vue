<script setup lang="ts">
import { computed, ref, shallowRef, watch } from 'vue'
import AiTask from './AiTask.vue'
import { classifyAi, type AiStatus, type AiGroup, type AiTab } from './ai'
import { groupable, validGroup, type ChromeTab } from './chrome'

const props = defineProps<{ tabs: ChromeTab[], initial: number[] }>()
const emit = defineEmits<{ cancel: [], ai: [], review: [name: string, tabIds: number[]] }>()

function safeTitle(text: string) {
  // Skip the whole field when a title itself looks like an address.
  if (/[?&#]\s*[^\s=?&#]+\s*=|[\w-]+:\d+[?#]/u.test(text)) return ''
  if (/[/\\]|www\.|(?:https?|ftp|file|data|blob|chrome|about|mailto|javascript):|(?:[\w-]+\.)+[\w-]+(?::\d+)?[?#]/iu.test(text)) return ''
  return Array.from(text.replace(/[\p{Cc}\p{Cs}\p{Bidi_Control}]/gu, ' ').trim()).slice(0, 120).join('')
}
// The parent discards this component on revision, scope or filter changes.
const candidates = props.tabs.filter(tab => groupable(tab) && !tab.active && tab.host.length <= 253 &&
  /^(?:[a-z0-9._-]+|\[[a-f0-9.:]+\])$/i.test(tab.host))
const pageSize = 50
const page = ref(0)
const pageCount = Math.ceil(candidates.length / pageSize)
const positions = new Map(candidates.map((tab, index) => [tab.id, index]))
const initial = props.initial.length ? props.initial.filter(id => positions.has(id)) : undefined
const tooMany = (initial?.length ?? candidates.length) > 30
const selected = ref(new Set(tooMany ? [] : initial ?? positions.keys()))
// Sort just the checked pages, so temporary numbers follow window order even
// when users select pages across batches or return to an earlier batch.
const chosen = computed(() => Array.from(selected.value, id => positions.get(id)!)
  .sort((a, b) => a - b).map(index => candidates[index]))
const numbers = computed(() => new Map(chosen.value.map((tab, index) => [tab.id, index + 1])))
const showingSelection = ref(pageCount > 1 && selected.value.size > 0)
watch(() => selected.value.size, count => {
  if (!count) showingSelection.value = false
})
const displayed = computed(() => showingSelection.value ? chosen.value
  : candidates.slice(page.value * pageSize, (page.value + 1) * pageSize))
const includeTitles = ref(false)
const sent = shallowRef<ChromeTab[]>([])
function classify(status: AiStatus) {
  // Keep the temporary IDs bound to exactly the pages in this submission.
  sent.value = chosen.value
  const input: AiTab[] = sent.value.map(({ host, title }, index) => {
    const text = includeTitles.value && safeTitle(title)
    return { id: index + 1, host, ...(text ? { title: text } : {}) }
  })
  return classifyAi(status, input)
}

const groups = ref<AiGroup[]>()
const assignment = ref<number[]>([])
function answer(result: AiGroup[]) {
  groups.value = result
  const indices = Array<number>(sent.value.length).fill(-1)
  result.forEach((group, index) => {
    for (const id of group.ids) indices[id - 1] = index
  })
  assignment.value = indices
}
const members = computed(() => {
  const ids = (groups.value ?? []).map(() => [] as number[])
  assignment.value.forEach((group, index) => ids[group]?.push(sent.value[index].id))
  return ids
})
function review(index: number) {
  const name = groups.value?.[index]?.name
  const ids = members.value[index]
  if (name && validGroup(name) && ids.length >= 2) emit('review', name.trim(), ids)
}
</script>

<template>
  <AiTask title="AI 智能分类" confirm="仅本次允许并生成" :submit="classify"
    :blocked="chosen.length < 2 || chosen.length > 30" @answer="answer" @cancel="emit('cancel')" @ai="emit('ai')">
    <template #default="{ sending }">
      <template v-if="!groups">
        <p>本窗口筛选结果中，选择 2 至 30 个可分组的后台页。排除当前页、受保护页、已有分组和不可用页。</p>
        <div class="bar">
          <strong>本次发送 {{ chosen.length }} 页</strong>
          <label><input v-model="includeTitles" type="checkbox" class="ai-titles" :disabled="sending" />附加页面标题</label>
        </div>
        <p>发送勾选页的临时编号和主机名。{{ includeTitles
          ? '另附所示标题，最多 120 个字符，疑似网址的标题省略。标题可能包含敏感内容。'
          : '标题仅供本机核对。' }}不发送页面网址、资料别名和真实编号。</p>
        <small v-if="pageCount > 1 && !showingSelection">翻页会保留勾选。发送前可用「仅看已选」核对所有勾选页。</small>
        <small v-if="tooMany && !chosen.length">候选页超过 30 个。请逐页勾选或缩小筛选范围。</small>
        <div v-if="candidates.length >= 2" class="bar choices">
          <small role="status">共 {{ candidates.length }} 个候选页<template v-if="chosen.length === 30"> · 已达上限</template></small>
          <template v-if="pageCount > 1">
            <template v-if="!showingSelection">
              <button type="button" :disabled="sending || !page" @click="page--">上一页</button>
              <span>{{ page + 1 }} / {{ pageCount }}</span>
              <button type="button" :disabled="sending || page + 1 >= pageCount" @click="page++">下一页</button>
            </template>
            <button type="button" :disabled="sending || !chosen.length" :aria-pressed="showingSelection"
              @click="showingSelection = !showingSelection">{{ showingSelection ? '全部候选' : '仅看已选' }}</button>
          </template>
          <button type="button" :disabled="sending || !chosen.length" @click="selected.clear()">清空选择</button>
        </div>
        <div v-if="candidates.length" :key="showingSelection ? 'selected' : page" class="pages-list">
          <label v-for="tab in displayed" :key="tab.id">
            <input v-model="selected" type="checkbox" class="ai-page" :value="tab.id"
              :disabled="sending || (chosen.length >= 30 && !selected.has(tab.id))" />
            <span>
              <strong v-if="selected.has(tab.id)">#{{ numbers.get(tab.id) }} · </strong><bdi>{{ tab.host }}</bdi>
              <small v-if="includeTitles && selected.has(tab.id)"><bdi>{{ safeTitle(tab.title) || '标题已省略' }}</bdi></small>
              <small v-else>仅本机 · <bdi>{{ tab.title || '无标题' }}</bdi></small>
            </span>
          </label>
        </div>
        <p v-if="candidates.length < 2">可用页不足两页，请调整筛选或更换窗口。</p>
      </template>
      <p v-else-if="!groups.length" role="status">本次没有合适的分组建议。可返回手动管理或按站点整理。</p>
      <template v-else>
        <p role="status">可修改组名和每页归属。一次只核对一个组，再次确认后才会在 Chrome 新建分组，其余建议将丢弃。</p>
        <div v-for="(group, index) in groups" :key="index" class="bar">
          <label>组 {{ index + 1 }}
            <input v-model="group.name" class="ai-group" autocomplete="off" :aria-invalid="!validGroup(group.name)" />
          </label>
          <small>{{ members[index].length }} 页</small>
          <button type="button" class="ai-review" :disabled="!validGroup(group.name) || members[index].length < 2"
            @click="review(index)">核对此组</button>
          <small v-if="!validGroup(group.name)" class="error">组名限 1 至 24 个字符，不能含控制字符。</small>
        </div>
        <div class="pages-list">
          <label v-for="(tab, index) in sent" :key="tab.id">
            <span>#{{ index + 1 }} · <bdi>{{ tab.host }}</bdi><small><bdi>{{ tab.title || '无标题' }}</bdi></small></span>
            <select v-model="assignment[index]" :aria-label="'第 ' + (index + 1) + ' 页归属'">
              <option :value="-1">不分组</option>
              <option v-for="(group, i) in groups" :key="i" :value="i">组 {{ i + 1 }} · {{ group.name }}</option>
            </select>
          </label>
        </div>
      </template>
    </template>
  </AiTask>
</template>

<style scoped>
.bar, label { display: flex; align-items: center; gap: 8px; }
.bar { flex-wrap: wrap; }
.bar label { min-width: 0; }
.bar:not(.choices) button, select { margin-left: auto; }
.choices small { margin-right: auto; }
.pages-list { max-height: 36vh; overflow: auto; }
.pages-list label { border-top: 1px solid var(--border); padding: 8px 4px; }
input[type="checkbox"] { margin: 0; width: 16px; height: 16px; accent-color: var(--ink); flex-shrink: 0; }
.ai-group, select {
  min-width: 0; min-height: 32px; border-radius: 7px; padding-inline: 8px;
  border: 1px solid var(--border); background: var(--paper); color: inherit; font: inherit;
}
select { max-width: 46%; flex-shrink: 0; }
button { min-height: 32px; padding-inline: 10px; }
select, label:has(input:enabled) { cursor: pointer; }
</style>
