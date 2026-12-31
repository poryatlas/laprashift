import { FixtureError } from '../browser-fixture.mjs'
import { mockIPC } from '@tauri-apps/api/mocks'
import { createApp } from 'vue'
import App from '../../apps/desktop/src/App.vue'
import '../../apps/desktop/src/style.css'

const settings = {
  version: 2, trayAvailable: true, resident: true, warning: null,
  entries: [{ key: 'a'.repeat(64), path: 'C:\\Example\\' + 'Example'.repeat(10) + '.exe', port: 10808 }],
  endpoints: [{ id: 1, name: '入口', port: 7890 }],
}
const tabs = ['开发文档', '开发手册', '天气'].map((title, index) => ({
  id: index + 1, title, host: index === 2 ? 'news.example' : 'docs.example',
  active: index === 2, pinned: false, discarded: false, grouped: false, loading: false,
  audible: false, canClose: index !== 2, canDiscard: index !== 2,
}))
const profile = {
  id: 'fixture', session: 1, revision: 1, alias: '工作', tabsEnabled: true,
  proxy: { mode: 'local', port: 10808, control: 'ours' }, organizer: { rules: [], history: [] },
  windows: [
    { id: 1, focused: true, tabs },
    { id: 2, focused: false, tabs: [{ ...tabs[2], id: 4, title: '另一窗口', host: 'other.example' }] },
  ],
}
const secondProfile = {
  ...profile, session: 2, id: 'second', alias: '阅读', tabsEnabled: false,
  windows: [{ id: 1, focused: true, tabs: [] }],
  proxy: { mode: 'direct', control: 'ours' },
}
const ai = { revision: 1, effortRevision: 1, effortRules: [], current: null, previous: null, connection: null, savedBases: [], libraryRevision: 1, favorites: [] }
const report = { ok: false, scale: devicePixelRatio, clicks: 0, widths: [], overflow: [], errors: [] }
const calls = []
let options, schedule, running, environments
settings.entries[0].canStop = true
settings.entries[0].supportsProxy = true
const at = Date.now()
window.isTauri = true
mockIPC((cmd, args) => {
  calls.push(cmd)
  switch (cmd) {
    case 'read_preferences': return settings
    case 'set_resident': return { ...settings, resident: args.enabled }
    case 'select_saved': return {
      id: 1, name: 'Example.exe', path: settings.entries[0].path, binding: args.key, supportsProxy: true,
    }
    case 'prepare_launch': return { plan: 1, args: ['--proxy-server=http://127.0.0.1:' + args.port] }
    case 'prepare_batch':
      check(running && args.action === 'stop' && args.keys.length === 1, 'Expected an isolated stop plan')
      return { plan: 2, rows: [{ ...settings.entries[0], status: 'ready', pids: [123, 456], port: null }] }
    case 'submit_batch':
      check(args.plan === 2 && !args.force, 'Expected normal exit only')
      running = false
      return [{ ...settings.entries[0], status: 'closed', port: null }]
    case 'submit_launch':
      check(!running && args.plan === 1, 'Unexpected launch')
      running = true
      return { request: 'submitted', probe: 'open', error: null, at, snapshot: { tcp: true, processes: [{ pid: 123, ports: [7890] }] } }
    case 'setup_discover': return { discord: 'missing', t3: 'found', telegram: 'missing', codex: 'updated', legacy: false }
    case 'check_port': return args.port === 10808
    case 'quality_status': return { revision: 0, current: null }
    case 'traffic_status': return { revision: 0, running: false, stopping: false, routes: [] }
    case 'traffic_history': return {
      at, count: 0, valid: 0, points: [], apps: [], nodes: [], options: { apps: [], ports: [], nodes: [] },
    }
    case 'journal_history': return { at, revision: 0, events: [], quality: [], advice: [], issues: [] }
    case 'legacy_history': return { revision: 0, entries: [] }
    case 'sample_saved': return [{
      key: settings.entries[0].key, error: null,
      sample: { at, processes: running ? 3 : 0, workingSet: 1048576, tcpConnections: 2, ports: [7890] },
    }]
    case 'chrome_schedule_status': return schedule?.token ?? null
    case 'chrome_env_list': return environments
    case 'chrome_env_save':
      environments = [{ ...args, id: 'synthetic', status: 'stopped', at, endToken: null, endpointChanged: false }]
      return environments
    case 'chrome_env_launch':
      check(args.id === 'synthetic' && args.port === 7890, 'Wrong environment route')
      environments = [{ ...environments[0], status: 'running', processes: 5, privateWorkingSet: 64000000,
        cpuPercent: 1.2, startedPort: args.port, observed: true, endToken: 'test' }]
      return environments
    case 'chrome_env_end':
      check(args.id === 'synthetic' && args.token === 'test' && !args.force, 'Wrong environment exit')
      environments = [{ ...environments[0], status: 'stopped', endToken: null }]
      return environments
    case 'chrome_status': return { registered: true, listening: true, profiles: [profile, secondProfile], schedule }
    case 'chrome_memory': return { at, processes: 5, cpuTicks: '42', logicalCpus: 4, privateWorkingSet: 2048, unverified: 0 }
    case 'chrome_history': return { running: false, failed: false, points: [] }
    case 'chrome_schedule_preview':
      options = args.options
      return { token: 4, actions: [] }
    case 'chrome_schedule':
      if (args.change.kind === 'start' && args.change.token === 4 && args.change.allowGroup) {
        schedule = { token: 5, options, running: false, nextAt: at + 600_000, count: 0, review: [] }
      } else if (args.change.kind === 'stop' && args.change.token === 5) schedule = null
      else report.errors.push('Unexpected schedule change')
      return
    case 'ai_status': return ai
    case 'ai_pi_efforts':
      check(args.candidate && args.config.source === 'pi', 'Wrong Pi lookup')
      return ['off', 'low', 'high']
    case 'ai_effort_save':
      check(args.effortRevision === ai.effortRevision && !('key' in args), 'Stale effort settings')
      ai.effortRevision++
      ai.effortRules = args.mode === 'auto' ? [] : [{ config: args.config, mode: args.mode, levels: args.levels }]
      return { ...ai }
    case 'ai_favorite': {
      check(args.revision === ai.revision && args.libraryRevision === ai.libraryRevision, 'Stale library')
      check(!('key' in args) && !('key' in args.config), 'Secret sent to favorites')
      const favorites = args.remove ? [] : [args.config]
      Object.assign(ai, { libraryRevision: ai.libraryRevision + 1, favorites })
      return { ...ai }
    }
    case 'ai_pi_info': return { source: 'portable', path: 'C:\\Example\\pi.exe', version: null }
    case 'ai_choices': return [{
      source: 'pi', provider: 'example', model: 'example-chat', baseUrl: 'https://model.example/v1', api: 'chat', auth: 'pi',
    }]
    case 'ai_save': return Object.assign(ai, {
      revision: ai.revision + 1, previous: ai.current, current: args.config,
      connection: args.config.source === 'custom' ? args.config : ai.connection,
    })
    case 'ai_save_connection':
      check(args.key === 'fixture-only' && args.revision === ai.revision, 'Unexpected connection save')
      return Object.assign(ai, {
        revision: ai.revision + 1, connection: args.config, savedBases: [args.config.baseUrl],
      })
    case 'ai_exchange':
      if (args.request.config.source === 'custom') {
        check(args.request.config.proxyPort === 10808 && !args.request.key, 'Wrong proxy or saved key binding')
      }
      return {
        models: { models: ['example-custom'], efforts: [{ model: 'example-custom', levels: ['low', 'high'] }] },
        connection: { text: 'OK', inputTokens: 14, outputTokens: 1 }, tabs: '{"groups":[{"name":"开发","ids":[1,2]}]}',
        monitorCheck: '{"deltaGB":1.4,"cpuPercent":null,"cause":null}',
      }[args.request.task]
    default: report.errors.push('Unexpected IPC ' + cmd); throw Error(cmd)
  }
}, { shouldMockEvents: true })

const get = selector => document.querySelector(selector)
const all = selector => [...document.querySelectorAll(selector)]
function check(value, message) {
  if (!value) throw new FixtureError(innerWidth + 'px ' + message)
}
async function settle() {
  // No task timers or native I/O. Drain the synchronous mock replies and Vue renders before measuring.
  for (let i = 0; i < 24; i++) await Promise.resolve()
}
function measure(stage) {
  const root = document.documentElement
  const clipped = all('button, nav, aside, .panel, section').filter(el => el.clientWidth && el.scrollWidth > el.clientWidth + 1)
  if (clipped.length) report.overflow.push({ width: innerWidth, stage, clipped: clipped.map(el => [el.tagName, el.id || el.className, el.parentElement.className, el.scrollWidth - el.clientWidth]) })
  if (root.scrollWidth <= root.clientWidth) return
  const offenders = all('#app *').filter(el => el.getBoundingClientRect().right > root.clientWidth + 1)
  report.overflow.push({
    width: innerWidth, stage, pixels: root.scrollWidth - root.clientWidth,
    elements: offenders.slice(-5).map(el => el.tagName + '#' + el.id + '.' + el.getAttribute('class')),
  })
}
async function click(selector) {
  const node = get(selector)
  check(node && !node.disabled && node.offsetWidth, 'Missing or disabled ' + selector)
  node.scrollIntoView({ block: 'center' })
  const { left, top, width, height } = node.getBoundingClientRect()
  check(node.contains(document.elementFromPoint(left + width / 2, top + height / 2)), 'Covered ' + selector)
  node.focus()
  node.click()
  report.clicks++
  await settle()
  measure(selector)
}

async function exercise(width, height) {
  frameElement.width = width
  frameElement.height = height
  check(innerWidth === width && innerHeight === height, 'Unexpected frame dimensions')
  localStorage.removeItem('laprashift.guide.v1')
  calls.length = 0
  running = true
  environments = []
  ai.current = null
  ai.previous = null
  ai.connection = null
  ai.favorites = []
  ai.savedBases = []
  const app = createApp(App)
  app.config.errorHandler = () => report.errors.push('Vue render or event failure')
  app.mount('#app')
  await settle()
  measure('home')
  const rail = get('.rail').getBoundingClientRect()
  const main = get('main').getBoundingClientRect()
  // At 150% a 975px frame can snap to 1463 physical pixels. innerWidth is rounded.
  const compact = matchMedia('(max-width: 975px)').matches
  check(width === 975 || compact === (width < 975), 'Unexpected navigation breakpoint')
  check(compact ? rail.bottom <= main.top : rail.right <= main.left, 'Unexpected navigation placement')
  check(calls.filter(command => command === 'sample_saved').length === 1, 'Expected one passive snapshot')
  await click('#home-refresh')
  check(calls.filter(command => command === 'sample_saved').length === 2, 'Expected one dashboard refresh')
  check(get('.home-row').innerText.includes('未观察到'), 'Saved route is not an observed connection')
  const connection = get('.home-row .connections').innerText
  await click('.home-row .once')
  const temporary = get('.home-row .next select')
  check(temporary.getAttribute('aria-label') === '下次启动入口', 'Running app route must apply to the next launch')
  temporary.value = '1'
  temporary.dispatchEvent(new Event('change', { bubbles: true }))
  await settle()
  check(get('.home-row .connections').innerText === connection, 'Editing the next launch changed the snapshot')
  await click('.home-row .end-more')
  check(get('.home-row .force') && !calls.includes('prepare_batch'), 'Opening exit options requested an exit')
  get('.home-row .force').focus()
  get('.home-row .force').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
  await settle()
  check(document.activeElement === get('.home-row .end-more') && !get('.home-row .force'), 'Escape must dismiss exit options')
  await click('.home-row .end-action')
  check(!get('.home-row dialog') && calls.filter(cmd => cmd === 'submit_batch').length === 1, 'Expected one native confirmation')
  check(!calls.includes('submit_launch') && !calls.includes('prepare_launch') && !running, 'Stop queued an unexpected launch')
  check(temporary.value === '1' && get('.home-row .once').checked, 'Stop discarded a temporary route')
  await click('.home-row .start-action')
  check(running && !get('.home-row .once').checked && get('.home-row .manual').value === '10808', 'One-off changed the default')
  await click('.home-diagnose')
  check(get('#quality-port')?.value === '10808', 'Wrong dashboard diagnosis port')
  await click('#home-page')
  await click('#start-guide')
  check(!calls.includes('check_port') && !calls.includes('setup_discover'), 'Unexpected automatic discovery')
  await click('#setup-detect')
  check(get('.setup').innerText.includes('TCP 可连接') && get('.setup').innerText.includes('TCP 未连通'), 'Port report')
  await click('#setup-next')
  await click('#setup-launch')
  await click('#resume-guide')
  await click('#setup-next')
  await click('#setup-ai')
  await click('#ai-pi')
  await click('#ai-refresh')
  await click('.models button')
  await click('#ai-pi-efforts')
  check(get('#ai-test-effort').options.length === 4, 'Pi thinking levels')
  await click('#ai-test')
  check(get('.ai-settings').innerText.includes('3 项通过'), 'AI checks')
  await click('#ai-apply')
  check(!calls.includes('ai_save'), 'AI saved without review')
  await click('#ai-confirm')
  check(get('#ai-current').innerText.includes('example-chat'), 'AI selection')
  await click('#ai-custom')
  check(get('#ai-apply').disabled, 'Invalid model allowed')
  const input = (id, value) => {
    const field = get(id)
    field.value = value
    field.dispatchEvent(new Event('input', { bubbles: true }))
  }
  check(get('#ai-key').type === 'password' && get('#ai-list').disabled, 'Expected a password field')
  input('#ai-key', 'fixture-only')
  await settle()
  const requests = () => calls.filter(command => command === 'ai_exchange').length
  const before = requests()
  check(get('#ai-proxy-port').value === '10808', 'Wrong initial port')
  await click('#ai-direct')
  check(!get('#ai-proxy-port') && get('#ai-key').value === 'fixture-only', 'Direct selection')
  await click('#ai-proxy')
  await click('#ai-save-connection')
  check(!get('#ai-review').textContent.includes('fixture-only') && !ai.connection, 'Premature save or exposed key')
  await click('#ai-confirm')
  check(!get('#ai-key').value && ai.connection?.proxyPort === 10808 && !ai.connection.model &&
    ai.current.source === 'pi' && before === requests(), 'Saving a connection must be offline and preserve Pi')
  await click('#ai-list')
  await click('.models button')
  check(get('#ai-model').value === 'example-custom', 'Custom model not selected')
  check(get('#ai-test-effort').options.length === 3, 'Service thinking levels')
  await click('#ai-effort-settings summary')
  await click('#ai-effort-manual')
  input('#ai-effort-extra', 'custom-effort')
  await settle()
  await click('#ai-effort-add')
  await click('#ai-effort-save')
  check(get('#ai-test-effort').options.length === 4, 'Custom thinking level')
  await click('#ai-effort-disabled')
  await click('#ai-effort-save')
  check(!get('#ai-test-effort'), 'Disabled thinking level')
  await click('#ai-effort-auto')
  await click('#ai-effort-save')
  check(get('#ai-test-effort').options.length === 3, 'Restored thinking levels')
  await click('#ai-effort-settings summary')
  await click('#ai-test')
  check(get('.candidate').textContent.includes('3 项通过'), 'Custom checks')
  const checked = requests()
  await click('#ai-add-favorite')
  await click('#ai-favorites summary')
  check(get('#ai-favorites').innerText.includes('example-custom') && ai.current.source === 'pi', 'Saved inactive model')
  await click('.load-favorite')
  await click('.remove-favorite')
  check(!get('#ai-favorites') && requests() === checked && ai.current.source === 'pi', 'Offline library editing')
  await click('#ai-usage summary')
  check(get('#ai-usage').innerText.includes('输入 token'), 'Missing token statistics')
  await click('#ai-usage button')
  check(get('#ai-usage summary').innerText.includes('0 次'), 'Usage reset')
  await click('#ai-apply')
  check(!get('#ai-review').textContent.includes('fixture-only'), 'Review exposes a draft value')
  await click('#ai-back')
  input('#ai-key', 'unsaved-change')
  await settle()
  input('#ai-base', 'https://other.example/v1')
  await settle()
  check(!get('#ai-key').value && get('#ai-list').disabled && get('#ai-apply').disabled,
    'Changing receiver must clear approval and the temporary key')
  await click('#ai-load-connection')
  input('#ai-model', 'example-custom')
  await settle()
  await click('#ai-apply')
  check(get('#ai-review').textContent.includes('127.0.0.1:10808'), 'Missing route confirmation')
  await click('#ai-confirm')
  check(get('#ai-current').textContent.includes('127.0.0.1:10808'), 'Route not enabled')
  await click('#resume-guide')
  await click('#setup-chrome')
  check(get('#chrome-environments[aria-pressed="true"]') && get('#chrome-env-name'), 'Missing independent environments')
  input('#chrome-env-name', '工作')
  const endpoint = get('.environments .create select')
  endpoint.value = '1'
  endpoint.dispatchEvent(new Event('change', { bubbles: true }))
  await settle()
  await click('#chrome-env-create')
  await click('.environment .launch')
  check(get('.environment').innerText.includes('已观察到目标端口连接'), 'Environment monitor unavailable')
  await click('.environment .end')
  check(!get('.environment .launch').disabled, 'Environment was not left stopped')
  check(!calls.includes('chrome_status'), 'Unexpected connection on the basic Chrome page')
  await click('#chrome-windows')
  input('#chrome-profile-search', '阅读')
  await settle()
  check(all('.profiles button').length === 1 && get('.identity-line h2').innerText === '工作',
    'Filtering must not redirect an action to another profile')
  await click('.profiles button')
  check(get('.identity-line h2').innerText === '阅读' && !get('#chrome-window-search'),
    'An unauthorized profile exposed tab search')
  await click('.profiles button[aria-pressed="false"]')
  check(get('.identity-line h2').innerText === '工作', 'Wrong profile after switch')
  await click('#change-proxy')
  await click('.proxy-form input[value="direct"]')
  await click('.proxy-form .primary')
  check(get('#confirm-chrome'), 'Missing proxy confirmation')
  get('.chrome').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
  await settle()
  check(!get('#confirm-chrome'), 'Escape did not dismiss review')
  input('#chrome-window-search', '开发')
  await settle()
  check(all('.window-row').length === 1, 'Unexpected matching windows')
  await click('.window-row [aria-label^="查看"]')
  check(get('[aria-label="搜索标签"]')?.value === '开发', 'Window query not preserved')
  await click('#clear-tab-filters')
  await click('#ai-tabs')
  check(get('.ai-task .recipient').textContent.includes('127.0.0.1:10808'), 'Missing task route')
  await click('.ai-confirm')
  await click('.ai-review')
  check(get('#confirm-chrome'), 'Missing group confirmation')
  await click('#chrome-schedule')
  await click('#schedule-group')
  await click('#schedule-preview')
  check(get('#schedule-start').disabled, 'Automatic grouping allowed without confirmation')
  await click('#schedule-allow-group')
  await click('#schedule-start')
  check(get('#schedule-stop'), 'Missing active schedule')
  await click('#chrome-memory')
  await click('#chrome-connect')
  await click('#resume-guide')
  await click('#setup-finish')
  check(!get('#start-guide') && localStorage.getItem('laprashift.guide.v1') === 'done', 'Guide dismissal')
  await click('#stop-schedule-background')
  check(!schedule && !get('#stop-schedule-background'), 'Schedule stop failed')
  await click('.dashboard .quick')
  check(document.activeElement === get('.identity h2') && get('#port').value === '10808', 'Favorite launch draft')
  check(get('.next select').value === 'manual' && !get('#preferences'), 'Expected one shared route selector')
  await click('#clear')
  await click('#settings-page')
  await click('#settings-resident')
  check(!get('#resident').checked && !get('#settings-resident').checked, 'Tray settings disagree')
  await click('#resident')
  check(get('#settings-resident').checked, 'Tray change not reflected in settings')
  await click('#reopen-guide')
  await click('#setup-skip')
  const pages = all('.pages button')
  check(pages.length === 12, 'Missing navigation')
  for (const page of pages) {
    const changed = page.getAttribute('aria-pressed') !== 'true'
    await click('#' + page.id)
    check(page.getAttribute('aria-pressed') === 'true' && get('#page-title').innerText === page.title, page.id)
    if (changed) check(document.activeElement === get('#page-title'), 'Focus after ' + page.id)
  }
  report.widths.push({ width, height, pages: pages.length })
  app.unmount()
  localStorage.removeItem('laprashift.guide.v1')
  const fresh = createApp(App)
  fresh.mount('#app')
  await settle()
  await click('#skip-guide')
  check(document.activeElement === get('.dashboard .links .primary'), 'Home skip lost keyboard focus')
  fresh.unmount()
}
async function run() {
  try {
    for (const [w, h] of [[1920, 1080], [1120, 790], [976, 700], [975, 700], [974, 700], [480, 480]]) await exercise(w, h)
    report.ok = !report.errors.length && !report.overflow.length
  } catch (error) {
    report.errors.push(error instanceof FixtureError ? error.message : 'Unexpected UI failure')
  } finally {
    parent.document.getElementById('report').textContent = encodeURIComponent(JSON.stringify(report))
  }
}
void run()
