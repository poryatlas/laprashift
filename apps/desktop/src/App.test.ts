// @vitest-environment jsdom
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import App from './App.vue'

const defaultArg = '--proxy-server=http://127.0.0.1:10808'
const preview = vi.fn()
const check = vi.fn()

enableAutoUnmount(afterEach)
beforeEach(() => {
  vi.stubGlobal('isTauri', true)
  preview.mockReset().mockResolvedValue([defaultArg])
  check.mockReset().mockResolvedValue(true)
  mockIPC((command, args) => {
    if (command === 'preview_chromium') return preview(args)
    if (command === 'check_port') return check(args)
    throw new Error(`Unexpected command: ${command}`)
  })
})
afterEach(() => {
  clearMocks()
  vi.unstubAllGlobals()
})

async function renderApp() {
  const app = mount(App)
  await flushPromises()
  return app
}

// Resolve IPC calls in a chosen order without relying on timers.
function pending<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>(finish => { resolve = finish })
  return { promise, resolve }
}

it('previews the default port but connects only on request', async () => {
  const app = await renderApp()
  expect(preview).toHaveBeenCalledExactlyOnceWith({ port: 10808 })
  expect(app.get('footer code').text()).toBe(defaultArg)
  expect(check).not.toHaveBeenCalled()

  await app.get('.controls button').trigger('click')
  await flushPromises()
  expect(check).toHaveBeenCalledExactlyOnceWith({ port: 10808 })
  expect(app.get('#result').text()).toContain('TCP 连接成功')
})

it('disables native actions in a browser', async () => {
  vi.stubGlobal('isTauri', false)
  const app = await renderApp()
  await app.get('#port').setValue('1')
  expect(app.get<HTMLButtonElement>('.controls button').element.disabled).toBe(true)
  expect(app.get('footer').text()).toContain('桌面窗口')
  expect(preview).not.toHaveBeenCalled()
  expect(check).not.toHaveBeenCalled()
})

it.each(['', '0', '65536', '1e3', '-1', '1.5'])('clears stale results for invalid input "%s"', async value => {
  const app = await renderApp()
  await app.get('.controls button').trigger('click')
  await flushPromises()
  await app.get('#port').setValue(value)
  expect(app.get('#port').attributes('aria-invalid')).toBe('true')
  expect(app.get<HTMLButtonElement>('.controls button').element.disabled).toBe(true)
  expect(app.get('#result').text()).not.toContain('TCP 连接成功')
  expect(app.get('footer').text()).not.toContain(defaultArg)
  expect(preview).toHaveBeenCalledTimes(1)
  expect(check).toHaveBeenCalledTimes(1)
})

it.each([1, 65535])('passes the boundary port %i as a number', async port => {
  const app = await renderApp()
  await app.get('#port').setValue(String(port))
  await app.get('.controls button').trigger('click')
  await flushPromises()
  expect(preview).toHaveBeenLastCalledWith({ port })
  expect(check).toHaveBeenCalledExactlyOnceWith({ port })
})

it('keeps inherited settings when the previous preview arrives late', async () => {
  const first = pending<string[]>()
  preview.mockReturnValueOnce(first.promise).mockResolvedValueOnce([])
  const app = await renderApp()
  await app.get('input[value="inherit"]').setValue()
  await flushPromises()
  expect(preview).toHaveBeenLastCalledWith({ port: null })
  expect(app.find('#port').exists()).toBe(false)
  first.resolve([defaultArg])
  await flushPromises()
  expect(app.get('footer code').text()).toBe('不添加代理参数')
})

it('ignores the first check after changing ports and switching back', async () => {
  const first = pending<boolean>()
  check.mockReturnValueOnce(first.promise).mockResolvedValueOnce(false)
  const app = await renderApp()
  const button = app.get<HTMLButtonElement>('.controls button')
  await button.trigger('click')
  expect(button.element.disabled).toBe(true)
  await app.get('#port').setValue('8080')
  await app.get('#port').setValue('10808')
  await button.trigger('click')
  await flushPromises()
  expect(app.get('#result').text()).toContain('无法连接')
  first.resolve(true)
  await flushPromises()
  expect(app.get('#result').text()).toContain('无法连接')
})

it('allows a failed port check to be retried independently of the preview', async () => {
  check.mockRejectedValueOnce(new Error('IPC failed'))
  const app = await renderApp()
  await app.get('.controls button').trigger('click')
  await flushPromises()
  expect(app.get('#result').text()).toContain('检测未完成')
  await app.get('.controls button').trigger('click')
  await flushPromises()
  expect(app.get('#result').text()).toContain('TCP 连接成功')
  expect(preview).toHaveBeenCalledTimes(1)
})

it.each(['completed', 'pending'])('retries the preview without disturbing a %s check', async state => {
  const probe = pending<boolean>()
  check.mockReturnValueOnce(probe.promise)
  preview.mockRejectedValueOnce(new Error('IPC failed'))
  const app = await renderApp()
  expect(app.get('footer').text()).toContain('未能生成参数')
  await app.get('.controls button').trigger('click')
  if (state === 'completed') {
    probe.resolve(true)
    await flushPromises()
    expect(app.get('#result').text()).toContain('TCP 连接成功')
  }
  const retry = app.get('footer button')
  expect(retry.text()).toContain('重新生成')
  await retry.trigger('click')
  await flushPromises()
  expect(preview).toHaveBeenCalledTimes(2)
  expect(preview).toHaveBeenLastCalledWith({ port: 10808 })
  expect(app.get('footer code').text()).toBe(defaultArg)
  expect(app.find('footer button').exists()).toBe(false)
  if (state === 'pending') {
    expect(app.get<HTMLButtonElement>('.controls button').element.disabled).toBe(true)
    probe.resolve(true)
    await flushPromises()
  }
  expect(check).toHaveBeenCalledTimes(1)
  expect(app.get('#result').text()).toContain('TCP 连接成功')
})
