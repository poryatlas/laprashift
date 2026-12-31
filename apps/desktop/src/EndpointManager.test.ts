// @vitest-environment jsdom
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import EndpointManager from './EndpointManager.vue'
import NextLaunch from './NextLaunch.vue'
import type { Preferences } from './preferences'
import type { Target } from './session'

const endpoint = { id: 7, name: 'Work', port: 10808 }
const entries = [
  { key: 'a', path: 'C:\\甲\\app.exe', port: 10808, endpoint: 7 },
  { key: 'b', path: 'C:\\乙\\app.exe', port: 10808, endpoint: 7 },
  { key: 'c', path: 'C:\\丙\\app.exe', port: 10808 },
]
const settings: Preferences = {
  entries, endpoints: [endpoint], version: 2, resident: false, trayAvailable: true, warning: null,
}
const target: Target = {
  id: 5, binding: 'a', name: 'app', path: entries[0].path, running: true, readOnly: false,
  supportsProxy: true, discordProxy: true, t3Proxy: false, telegram: false,
}
const change = vi.fn()
const check = vi.fn()
enableAutoUnmount(afterEach)
beforeEach(() => {
  change.mockReset().mockResolvedValue(true)
  check.mockReset().mockResolvedValue(true)
  mockIPC((command, args) => {
    if (command === 'check_port') return check(args)
    throw new Error('Unexpected command ' + command)
  })
})
afterEach(() => clearMocks())

async function panel(value: Preferences = settings) {
  const wrapper = mount(EndpointManager, { props: { settings: value, busy: false, change } })
  return wrapper
}

it('adds only a label and numeric loopback port, without probing on save', async () => {
  const app = await panel()
  await app.get('#add-endpoint').trigger('click')
  for (const invalid of [' ', 'a'.repeat(33), 'http://example', 'user@host', 'a\u202eb', 'wOrK']) {
    await app.get('#endpoint-name').setValue(invalid)
    expect(app.get<HTMLButtonElement>('.primary').element.disabled).toBe(true)
    await app.get('form').trigger('submit')
  }
  await app.get('#endpoint-name').setValue(' 备用 1 ')
  for (const invalid of ['', '0', '65536', '1234a', '1.0', '-1']) {
    await app.get('#endpoint-port').setValue(invalid)
    expect(app.get<HTMLButtonElement>('form .probe').element.disabled).toBe(true)
    await app.get('form').trigger('submit')
  }
  await app.get('#endpoint-port').setValue('65535')
  await app.get('form').trigger('submit')
  expect(change).toHaveBeenCalledExactlyOnceWith('save_endpoint', {
    previous: null, name: '备用 1', port: 65535, affected: [],
  })
  expect(check).not.toHaveBeenCalled()
})

it('shows every affected path and confirms the reviewed keys, excluding manual matches', async () => {
  const app = await panel()
  expect(app.get<HTMLButtonElement>('.remove').element.disabled).toBe(true)
  await app.get('.edit').trigger('click')
  expect(app.get<HTMLButtonElement>('.primary').element.disabled).toBe(true)
  await app.get('#endpoint-port').setValue('10809')
  await app.get('form').trigger('submit')
  expect(change).not.toHaveBeenCalled()
  expect(app.text()).toContain('保存时路径')
  expect(app.findAll('li').map(li => li.text())).toEqual(entries.slice(0, 2).map(item => item.path))
  expect(app.text()).toContain('Work · 10808 → Work · 10809')
  await app.get('.primary').trigger('click')
  expect(change).toHaveBeenCalledExactlyOnceWith('save_endpoint', {
    previous: endpoint, name: 'Work', port: 10809, affected: ['a', 'b'],
  })
})

it('shows the chosen shared-host entry on an endpoint even for an updated Codex package', async () => {
  const path = 'D:/WindowsApps/OpenAI.Codex_27.123.4567.0_x64__2p2nqsd0c76g0/app/ChatGPT.exe'
  const entry = { ...entries[0], path }
  const app = await panel({ ...settings, entries: [entry] })
  expect(app.get('.item').text()).toContain('ChatGPT / Codex')
  await app.setProps({ settings: { ...settings, entries: [{ ...entry, skydive: true }] } })
  expect(app.get('.item').text()).toContain('Skydive')
})

it('requires confirmation to remove an unbound endpoint and protects a newer format', async () => {
  const app = await panel({ ...settings, entries: [entries[2]] })
  await app.get('.remove').trigger('click')
  expect(change).not.toHaveBeenCalled()
  await app.get('.primary').trigger('click')
  expect(change).toHaveBeenCalledExactlyOnceWith('remove_endpoint', { endpoint })
  await app.setProps({ settings: { ...settings, warning: 'settings_version' } })
  expect(app.find('#endpoints').exists()).toBe(false)
})

it('keeps probe results local to the checked endpoint and drops late results for old ports', async () => {
  const app = await panel()
  expect(check).not.toHaveBeenCalled()
  let finish!: (open: boolean) => void
  check.mockReturnValueOnce(new Promise<boolean>(resolve => { finish = resolve }))
  await app.get('.probe').trigger('click')
  expect(check).toHaveBeenCalledExactlyOnceWith({ port: 10808 })
  await app.setProps({ settings: { ...settings, endpoints: [{ ...endpoint, port: 1 }] } })
  finish(true)
  await flushPromises()
  expect(app.text()).toContain('尚未检测')
  await app.get('.probe').trigger('click')
  await flushPromises()
  expect(check).toHaveBeenLastCalledWith({ port: 1 })
  expect(app.text()).toContain('TCP 连接成功')
  await app.get('.edit').trigger('click')
  await app.get('form .probe').trigger('click')
  await flushPromises()
  expect(app.text()).toContain('TCP 连接成功')
  await app.get('#endpoint-port').setValue('2')
  expect(app.text()).not.toContain('TCP 连接成功')
  expect(change).not.toHaveBeenCalled()
})

it('emits a reference only when a named route is selected, and respects explicit unbinding', async () => {
  const app = mount(NextLaunch, { props: { target, busy: false, endpoints: [endpoint], saved: entries[0] } })
  expect(app.get('#preferences').text()).toContain('Work 10808')
  await app.get('#preferences').trigger('click')
  expect(app.find('#next-port').exists()).toBe(false)
  await app.get('form').trigger('submit')
  await app.get('select').setValue('true')
  expect(app.get<HTMLInputElement>('#next-port').element.value).toBe('10808')
  expect(app.find('[role="alert"]').exists()).toBe(false)
  await app.get('form').trigger('submit')
  await app.get('select').setValue('false')
  await app.get('form').trigger('submit')
  await app.get('select').setValue('7')
  await app.get('form').trigger('submit')
  expect(app.emitted('save')).toEqual([[10808, 7], [10808], [null], [10808, 7]])
})

it('keeps drafts manual and invalidates a deleted selection even if its ID is later reused', async () => {
  const app = mount(NextLaunch, { props: {
    target, busy: false, endpoints: [endpoint], saved: entries[0], draft: 10809,
  } })
  await app.get('#preferences').trigger('click')
  expect(app.get<HTMLInputElement>('#next-port').element.value).toBe('10809')
  await app.get('select').setValue('7')
  await app.setProps({ endpoints: [] })
  await app.setProps({ endpoints: [{ ...endpoint, name: 'New' }] })
  expect(app.get<HTMLButtonElement>('#save-next').element.disabled).toBe(true)
  await app.get('form').trigger('submit')
  expect(app.emitted('save')).toBeUndefined()
})

it('never offers a named HTTP route to an unsupported target', async () => {
  const app = mount(NextLaunch, { props: {
    target: { ...target, supportsProxy: false }, busy: false, endpoints: [endpoint],
  } })
  await app.get('#preferences').trigger('click')
  expect(app.find('select').exists()).toBe(false)
  await app.get('form').trigger('submit')
  expect(app.emitted('save')).toEqual([[null]])
})
