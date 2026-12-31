<script setup lang="ts">
import { ref, watch } from 'vue'
import { Activity, Pause, Play, RefreshCw, Square, Plus } from '@lucide/vue'
import LaunchControls from './LaunchControls.vue'
import GroupBar from './GroupBar.vue'
import { routeName, type Preferences, type Saved } from './preferences'
import { codexEvidence, codexLaunch, codexName, explain, savedPath, time } from './session'
import { label, useOverview, type Change, type GroupView } from './overview'

const props = defineProps<{ settings: Preferences, visible: boolean, saving: boolean, change: Change }>()
const emit = defineEmits<{ busy: [value: boolean], open: [entry: Saved], add: [], applied: [] }>()
const groupView = ref<GroupView>('list')
const reportHeading = ref<HTMLElement>()
const {
  all, rows, running, lastAt, selected, live, seconds, refresh, sampling, sampleError,
  action, groupName, work, locked, reviewing, ready, report, issue, clear, prepare, submit,
  relinking, relinkBusy, candidate, relinkGroups, relinkNotice, previewRelink, applyRelink,
} = useOverview(props, value => emit('busy', value), () => emit('applied'))

watch(work, current => {
  if (!current && props.visible) reportHeading.value?.focus()
}, { flush: 'post' })
watch(relinkBusy, busy => {
  if (!busy && props.visible && relinking.value) document.getElementById('relink-title')?.focus()
}, { flush: 'post' })

// Only a hint for the file picker. Native verification determines eligibility.
function relinkHint(name?: string) {
  if (name === codexName || name === 'Skydive') return '推荐自动检测商店版。手动时请选择当前安装包的 ChatGPT.exe，不能选择命令行 codex.exe。'
  if (/^Discord$/i.test(name ?? '')) return '请选择 Discord 安装目录下最新 app-版本号 文件夹中的 Discord.exe，不能选择 Update.exe。'
  if (/^T3 Code(?: \(Beta\))?$/i.test(name ?? '')) return '自动检测会检查原位置。若改装到 Program Files，请手动选择 t3code 或 T3 Code (Beta) 文件夹中的 T3 Code (Beta).exe。'
  return ''
}

function memory(bytes: number | null | undefined) {
  if (bytes == null) return '—'
  return bytes >= 1073741824 ? (bytes / 1073741824).toFixed(2) + ' GiB' : (bytes / 1048576).toFixed(1) + ' MiB'
}
</script>

<template>
  <section class="overview" aria-label="应用总览">
    <div v-if="!rows.length" class="empty">
      <Activity :size="26" aria-hidden="true" />
      <h2>把常用应用放到这里</h2>
      <p>选择应用后点「加入常用」，即可查看资源占用和本机连接，或一次启动多个应用。</p>
      <button type="button" class="primary" @click="emit('add')"><Plus :size="16" />选择应用</button>
    </div>
    <template v-else>
      <div class="bar">
        <div class="grow">
          <h2>{{ lastAt ? running + ' 个运行中' : '已保存应用' }} <small>共 {{ rows.length }} 个</small></h2>
          <p>{{ !visible ? '窗口已收起' : reviewing || work ? '已暂停采样' : sampling ? '正在读取…' : live ? '实时监控中' : '手动刷新' }}
            <time v-if="lastAt"> · {{ time(lastAt) }}</time>
          </p>
        </div>
        <button type="button" id="refresh-all" :disabled="locked || sampling || reviewing" @click="refresh">
          <RefreshCw :size="14" aria-hidden="true" />刷新
        </button>
        <select v-model="seconds" aria-label="总览采样间隔" :disabled="locked || reviewing">
          <option v-for="n in [2, 5, 10]" :key="n" :value="n">{{ n }} 秒</option>
        </select>
        <button type="button" id="live-all" :aria-pressed="live" :disabled="locked || reviewing" @click="live = !live">
          <component :is="live ? Pause : Activity" aria-hidden="true" :size="15" />{{ live ? '暂停监控' : '实时监控' }}
        </button>
      </div>
      <p v-if="sampleError" class="error" role="alert">{{ sampleError }}</p>
      <GroupBar v-model:view="groupView" v-model:selected="selected" :settings="settings" :change="change"
        :disabled="locked || reviewing" @start="prepare('start', $event)" />
      <div class="list">
        <div class="line captions">
          <label><input id="all-apps" v-model="all" :indeterminate="!!selected.length && !all" type="checkbox"
            :disabled="locked || reviewing || groupView === 'remove'" />全选</label>
          <span>进程</span><span>CPU</span><span>工作集</span><span>本机 TCP · 端口</span><span>安装路径</span>
        </div>
        <div v-for="{ entry, name, reading } in rows" :key="entry.key" class="line app-row" :class="{ picked: selected.includes(entry.key) }">
          <div class="app">
            <input type="checkbox" v-model="selected" :value="entry.key" :aria-label="'选择 ' + name + ' · ' + savedPath(entry.path)"
              :disabled="locked || reviewing || groupView === 'remove'" />
            <button type="button" class="open" :disabled="locked || reviewing || groupView !== 'list'" :title="savedPath(entry.path)" @click="emit('open', entry)">
              <span><bdi>{{ name }}</bdi><small>默认 · {{ routeName(entry.port, entry.endpoint, settings.endpoints) }}</small></span>
            </button>
          </div>
          <p v-if="reading?.error" class="error missing">{{ explain(reading.error) }}</p>
          <template v-else>
            <span><i>进程</i>{{ reading?.sample?.processes ?? '—' }}</span>
            <span><i>CPU</i>{{ reading?.cpu == null ? '—' : reading.cpu.toFixed(1) + '%' }}</span>
            <span><i>工作集</i>{{ memory(reading?.sample?.workingSet) }}</span>
            <span><i>本机 TCP</i>{{ reading?.sample?.tcpConnections ?? '—' }}
              <small v-if="reading?.sample?.ports.length">{{ reading.sample.ports.join('、') }}</small>
            </span>
          </template>
          <button v-if="relinkHint(name)" type="button" class="relink" :aria-label="'重新关联 ' + name + ' · ' + savedPath(entry.path)" :aria-expanded="relinking === entry.key"
            :disabled="locked || reviewing || groupView !== 'list'" @click="previewRelink(entry.key)">重新关联</button>
          <div v-if="groupView === 'list' && !relinking" class="controls">
            <LaunchControls :entry="entry" :running="reading?.sample ? !!reading.sample.processes : undefined"
              :disabled="locked || reviewing" @refresh="refresh" />
          </div>
          <section v-if="relinking === entry.key" class="relink-panel" aria-label="重新关联应用" aria-live="polite">
            <h2 id="relink-title" tabindex="-1">重新关联 <bdi>{{ name }}</bdi></h2>
            <p>应用升级通过核验后会自动沿用原偏好。重新关联只核对当前安装并保存路径。</p>
            <p>保存时路径　<bdi dir="ltr">{{ entry.path }}</bdi></p>
            <p v-if="candidate">当前路径　<bdi dir="ltr">{{ candidate.path }}</bdi></p>
            <p>保留启动方式 · {{ routeName(entry.port, entry.endpoint, settings.endpoints) }}
              <template v-if="relinkGroups?.length">　保留组合 · {{ relinkGroups.join('、') }}</template>
              <template v-if="entry.skydive">　保留 Skydive 入口</template>
            </p>
            <p>{{ relinkHint(name) }} 手动选择也须通过身份核验。</p>
            <p v-if="candidate">请在 2 分钟内确认。超时后可重新检测。</p>
            <p v-if="relinkBusy" role="status">正在核对应用身份…</p>
            <p v-else-if="issue" class="error" role="alert">{{ issue }}</p>
            <p v-else-if="relinkNotice" role="status">{{ relinkNotice }}</p>
            <div class="bar">
              <button id="detect-relink" type="button" :disabled="locked" @click="previewRelink(entry.key)">自动检测</button>
              <button id="pick-relink" type="button" :disabled="locked" @click="previewRelink(entry.key, true)">手动选择 .exe</button>
              <button id="cancel-relink" type="button" :disabled="locked" @click="clear">取消</button>
              <button v-if="candidate" id="confirm-relink" class="primary" type="button" :disabled="locked" @click="applyRelink">确认重新关联</button>
            </div>
          </section>
        </div>
      </div>
      <p v-if="relinkNotice && !relinking" class="note" role="status">{{ relinkNotice }}</p>
      <p class="note">点击应用名查看详情。CPU 需要连续两次采样，工作集含共享内存。回环 TCP 端口仅供参考，无法证明代理生效。</p>
      <div v-if="!reviewing && !work && groupView === 'list'" class="bar actions-bar">
        <strong class="grow">已选 {{ selected.length }} 个</strong>
        <button type="button" id="stop-selected" :disabled="locked || !selected.length" @click="prepare('stop')">
          <Square :size="15" aria-hidden="true" />结束所选…
        </button>
        <button type="button" id="start-selected" class="primary" :disabled="locked || !selected.length" @click="prepare('start')">
          <Play :size="15" aria-hidden="true" />启动未运行项…
        </button>
      </div>
      <p v-if="work" role="status" class="note">
        {{ work === 'prepare' ? '正在核对应用和进程…' : action === 'stop' ? '正在等待确认或应用正常退出…' : '正在按顺序提交启动请求…' }}
      </p>
      <p v-if="issue && !relinking" class="note error" role="alert">{{ issue }}</p>
      <div v-if="report.length && !work" class="report" aria-live="polite">
        <h2 ref="reportHeading" tabindex="-1">
          <bdi v-if="groupName">{{ groupName }}</bdi>
          {{ action === 'stop' ? '结束所选' : '启动未运行项' }} · {{ reviewing ? '预检' : '执行结果' }}
        </h2>
        <p v-if="reviewing && action === 'stop' && ready" class="warning">
          请先保存工作，结束通话和直播。只请求正常退出，应用可以拒绝。不会强退或再次启动。
        </p>
        <p v-else-if="reviewing">只执行通过预检的项目。<template v-if="action === 'start'">使用已保存的默认入口，忽略「仅这次」。</template>确认有效期为两分钟。</p>
        <p v-else-if="action === 'start'">已提交仅代表系统接受了启动请求。请核对上方的进程和连接快照。</p>
        <p v-else>已重新检查进程。要再次打开应用，请单独点击「启动」。</p>
        <div class="outcome" v-for="result in report" :key="result.key">
          <strong>{{ label[result.status] }}</strong>
          <div>
            <bdi v-if="result.path" dir="ltr">{{ result.path }}</bdi>
            <bdi v-else-if="result.entry" dir="ltr">{{ savedPath(result.entry.path) }}</bdi>
            <p v-if="result.adapter === 'codex' || result.skydive">
              <strong>{{ result.skydive ? 'Skydive 入口' : 'ChatGPT / Codex 入口' }}</strong> ·
              ChatGPT / Codex 与 Skydive 共享宿主，不含独立 CLI。
              <template v-if="action === 'start' && (result.status === 'ready' || result.status === 'submitted')">
                {{ result.skydive ? '通过 chatgpt-desktop.exe 追加 --open-skydive 冷启动共享宿主。' : codexLaunch }}{{ codexEvidence }}
              </template>
            </p>
            <p v-if="result.pids.length">PID {{ result.pids.join('、') }}</p>
            <p v-if="action === 'start' && (result.status === 'ready' || result.status === 'submitted')">
              {{ result.port ? 'HTTP 127.0.0.1:' + result.port + ' · --proxy-server' : '沿用原设置' }}
              <template v-if="result.port && result.adapter === 'discord'"> · ALL_PROXY</template>
              <template v-if="result.port && (result.adapter === 't3' || result.adapter === 'codex')"> · HTTP_PROXY、HTTPS_PROXY、NODE_USE_ENV_PROXY、NO_PROXY</template>
            </p>
            <p v-if="result.error" class="error">{{ result.status === 'submitted' && result.error !== 'codex_early_exit' ? '启动后检查未完成。' : '' }}{{ explain(result.error) }}</p>
          </div>
        </div>
        <div class="bar">
          <button type="button" id="dismiss-batch" @click="clear">{{ reviewing ? '取消' : '收起结果' }}</button>
          <button type="button" id="confirm-batch" v-if="reviewing && ready" class="primary" :disabled="locked" @click="submit">
            {{ action === 'stop' ? '正常退出' : '确认启动' }} {{ ready }} 个应用
          </button>
        </div>
      </div>
    </template>
  </section>
</template>

<style scoped>
.overview { background: var(--paper); border: 1px solid var(--border); border-radius: 13px; padding: 16px 18px; }
.empty { padding: 42px 12px; display: grid; justify-items: center; gap: 12px; text-align: center; }
.empty > svg, .warning { color: var(--accent); }
.bar, label, .app { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; }
.grow { flex: 1 1 auto; }
.bar button, select { min-height: 32px; padding-inline: 10px; font-size: 13px; }
select { border: 1px solid var(--border); border-radius: 7px; color: inherit; background: var(--paper); }
input { accent-color: var(--ink); width: 16px; height: 16px; margin: 0; flex-shrink: 0; }
.list { margin-block: 14px 10px; border: 1px solid var(--border); border-radius: 9px; }
.line { display: grid; grid-template-columns: minmax(0, 1.9fr) .5fr .6fr 1fr 1.2fr 76px; gap: 9px; align-items: center;
  padding: 9px 12px; font-variant-numeric: tabular-nums; font-size: 13px; overflow-wrap: anywhere; }
.captions { background: var(--wash); color: var(--muted); border-radius: 9px 9px 0 0; }
.app-row { border-top: 1px solid var(--border); }
.app-row:last-child { border-radius: 0 0 9px 9px; }
.picked { background: var(--selected); }
.app { flex-wrap: nowrap; }
.open { text-align: left; padding: 0; border: none; background: transparent; font-size: 14px; min-width: 0; }
.open:hover bdi { text-decoration: underline; }
.actions-bar { margin-top: 14px; }
.note { margin-top: 10px; }
.missing { grid-column: 2 / -2; }
.relink { min-height: 30px; padding-inline: 6px; }
.controls { grid-column: 1 / -1; min-width: 0; }
.relink-panel { grid-column: 1 / -1; min-width: 0; display: grid; gap: 7px; padding: 12px; border-radius: 9px; background: var(--wash); }
.relink-panel bdi { color: var(--ink); }
.report { margin-top: 14px; background: var(--wash); border-radius: 9px; padding: 14px; display: grid; gap: 9px; }
.report h2 { flex-wrap: wrap; overflow-wrap: anywhere; }
.outcome { display: grid; grid-template-columns: minmax(76px, 15%) 1fr; gap: 10px; padding-top: 9px; border-top: 1px solid var(--border);
  overflow-wrap: anywhere; font-size: 13px; }
.report .bar { justify-content: end; }
i { display: none; }
@media (max-width: 720px) {
  .line { grid-template-columns: .7fr .85fr 1.3fr 1.4fr; }
  .captions span { display: none; }
  label, .missing { grid-column: 1 / -1; }
  .app { grid-column: 1 / -2; }
  .relink { grid-row: 1; grid-column: -2 / -1; justify-self: end; }
  i { display: block; font-size: 12px; color: var(--muted); font-style: normal; }
}
</style>
