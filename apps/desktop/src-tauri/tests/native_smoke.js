// One synchronous step per poll. Only our own windowless verifier may run.
(port, checkRunningCodex, trayStage) => {
  const root = document.querySelector('#app')
  if (!root) return false
  if (trayStage) {
    if (!document.querySelector('#resident:checked') || !document.querySelector('#hide:enabled')) return false
    const name = document.querySelector('#endpoint-name')
    const input = document.querySelector('#endpoint-port')
    if (trayStage === 'draft') {
      if (!root.dataset.chromeChecked) {
        // The off-screen fixture has no packaged host. Verify a successful
        // status response without registering, connecting, or sampling.
        if (!document.querySelector('#chrome-page[aria-pressed="true"]')) {
          document.querySelector('#chrome-page:enabled')?.click()
          return false
        }
        if (!document.querySelector('#chrome-register:enabled') ||
            !document.querySelector('#chrome-link:disabled') ||
            document.querySelector('.chrome [role="alert"]')) return false
        root.dataset.chromeChecked = '1'
      }
      if (!root.dataset.historyChecked) {
        // This fixture rejects the native prompt. Exercise both commands
        // without reading an existing archive or starting the recorder.
        if (!document.querySelector('#chrome-memory[aria-pressed="true"]')) {
          document.querySelector('#chrome-memory:enabled')?.click()
          return false
        }
        const panel = document.querySelector('.chrome [aria-label="Chrome 长期内存分析"]')
        const toggle = panel?.querySelector('.toggle:enabled')
        if (!toggle?.textContent.includes('开始长期记录') || panel.querySelector('[role="alert"]')) return false
        if (!root.dataset.historyRequested) {
          root.dataset.historyRequested = '1'
          toggle.click()
          return false
        }
        if (!panel.textContent.includes('已取消操作。') || !panel.textContent.includes('记录已关闭')) return false
        root.dataset.historyChecked = '1'
      }
      if (!root.dataset.aiChecked) {
        if (!document.querySelector('#ai-page[aria-pressed="true"]')) {
          document.querySelector('#ai-page:enabled')?.click()
          return false
        }
        if (!document.querySelector('#ai-rules[aria-pressed="true"]') ||
          !document.querySelector('#ai-current')?.textContent.includes('AI 未启用')) return false
        root.dataset.aiChecked = '1'
      }
      if (!document.querySelector('#endpoint-page[aria-pressed="true"]')) {
        document.querySelector('#endpoint-page:enabled')?.click()
        return false
      }
      if (!name || !input) {
        document.querySelector('#add-endpoint:enabled')?.click()
        return false
      }
      name.value = '托盘草稿'
      input.value = '31234'
      for (const field of [name, input]) field.dispatchEvent(new Event('input', { bubbles: true }))
    }
    if (trayStage === 'repair') {
      if (input?.value !== '0' || !document.querySelector('.endpoints .primary:disabled')) return false
      input.value = '31234'
      input.dispatchEvent(new Event('input', { bubbles: true }))
      return true
    }
    if (name?.value !== '托盘草稿' || input?.value !== '31234' || !document.querySelector('.endpoints .primary:enabled')) return false
    if (trayStage === 'edit') {
      if (input.disabled || input.readOnly) return false
      input.value = '0'
      input.dispatchEvent(new Event('input', { bubbles: true }))
    }
    return trayStage !== 'result' ||
      !!document.querySelector('.settings-error')?.textContent.includes('快捷启动已提交 0 项，1 项需检查')
  }
  // Opt-in read-only check of an existing host. This branch can only select
  // and save an in-memory preference. It never clicks a launch control.
  if (root.dataset.codex) {
    const stage = root.dataset.codex
    if (stage === 'select') {
      document.querySelector('#codex').click()
      root.dataset.codex = 'preferences'
    } else if (stage === 'preferences') {
      if (!document.querySelector('#inspect') || document.querySelector('#launch')) return false
      if (!document.querySelector('.identity')?.textContent.includes('Skydive')) return false
      document.querySelector('#preferences').click()
      root.dataset.codex = 'route'
    } else if (stage === 'route') {
      const choice = document.querySelector('.next select')
      if (!choice) return false
      choice.value = 'true'
      choice.dispatchEvent(new Event('change', { bubbles: true }))
      root.dataset.codex = 'port'
    } else if (stage === 'port') {
      const field = document.querySelector('#next-port')
      if (!field) return false
      field.value = String(port)
      field.dispatchEvent(new Event('input', { bubbles: true }))
      root.dataset.codex = 'save'
    } else if (stage === 'save') {
      document.querySelector('#save-next').click()
      root.dataset.codex = 'saved'
    } else if (stage === 'saved') {
      if (!document.querySelector('.favorite')?.textContent.includes(String(port))) return false
      if (!document.querySelector('#inspect') || document.querySelector('#launch')) return false
      document.querySelector('#overview').click()
      root.dataset.codex = 'overview'
    } else if (stage === 'overview') {
      const row = document.querySelector('.overview .app-row')
      if (!row?.textContent.includes('ChatGPT / Codex') || !row.textContent.includes(String(port))) return false
      document.querySelector('#launch-page').click()
      root.dataset.codex = 'skydive'
    } else if (stage === 'skydive') {
      document.querySelector('#skydive').click()
      root.dataset.codex = 'protected'
    } else if (stage === 'protected') {
      return document.querySelector('.identity h2')?.textContent === 'Skydive' &&
        !!document.querySelector('#inspect') && !document.querySelector('#launch')
    }
    return false
  }
  if (root.dataset.submitted) {
    if (!document.querySelector('.diagnostics')?.textContent.includes('验证程序已收到预览中的参数')) return false
    // The hidden test uses a fresh in-memory preferences store. Exercise the
    // actual Vue navigation, command allowlist, and named endpoint round trip.
    const page = root.dataset.page
    if (!page) {
      const tab = document.querySelector('#overview')
      if (!tab || tab.disabled) return false
      tab.click()
      root.dataset.page = 'overview'
    } else if (page === 'overview' && document.querySelector('.overview .empty')) {
      document.querySelector('#endpoint-page').click()
      root.dataset.page = 'endpoints'
    } else if (page === 'endpoints' && document.querySelector('#add-endpoint')) {
      document.querySelector('#add-endpoint').click()
      root.dataset.page = 'create'
    } else if (page === 'create' && document.querySelector('#endpoint-name')) {
      for (const [id, value] of [['name', '本机测试'], ['port', String(port)]]) {
        const field = document.querySelector('#endpoint-' + id)
        field.value = value
        field.dispatchEvent(new Event('input', { bubbles: true }))
      }
      root.dataset.page = 'save'
    } else if (page === 'save') {
      document.querySelector('.endpoints .primary').click()
      root.dataset.page = 'saved'
    } else if (page === 'saved') {
      const item = document.querySelector('.endpoints .item')
      if (!item?.textContent.includes('本机测试') || !item.textContent.includes('127.0.0.1:' + port)) return false
      // Use the listener's port so the native connection count catches any
      // automatic probe. The hidden window can leave the form disabled.
      item.querySelector('.diagnose').click()
      root.dataset.page = 'quality'
    } else if (page === 'quality' && document.querySelector('#quality-page[aria-pressed="true"]')) {
      const center = document.querySelector('.center')
      if (center?.querySelector('.fields output')?.textContent !== String(port) ||
          center.querySelector('#quality-target')?.value !== 'local' ||
          center.querySelector('#quality-interval')?.value !== '0' ||
          center.querySelector('#quality-archive')?.checked !== false ||
          center.querySelector('.status')?.textContent !== '未开启' ||
          center.querySelector('[role="alert"], #stop-quality, #confirm-quality')) return false
      document.querySelector('#traffic-page').click()
      root.dataset.page = 'traffic'
    } else if (page === 'traffic' && document.querySelector('#traffic-page[aria-pressed="true"]')) {
      const history = document.querySelector('.traffic')
      if (history?.querySelector('#record-port')?.value !== '10808' ||
          history.querySelector('#record-interval')?.value !== '10' ||
          history.querySelector('#record-limit')?.value !== '500' ||
          history.querySelector('.tag')?.textContent !== '记录未开启' ||
          history.querySelector('#stop-traffic, #confirm-traffic, #apply-watch')) return false
      document.querySelector('#journal-page').click()
      root.dataset.page = 'journal'
    } else if (page === 'journal' && document.querySelector('#journal-page[aria-pressed="true"]')) {
      if (document.querySelector('#journal-hours')?.value !== '24') return false
      document.querySelector('#chrome-page').click()
      root.dataset.page = 'chrome'
    } else if (page === 'chrome' && document.querySelector('#chrome-windows[aria-pressed="true"]')) {
      // Native IPC rejects a status read from a windowless fixture, even
      // before Vue receives its first visibility event.
      if (!document.querySelector('.chrome')?.textContent.includes('窗口已收起') ||
          document.querySelector('#chrome-register, #chrome-link, #confirm-chrome')) return false
      document.querySelector('#chrome-memory').click()
      root.dataset.page = 'chrome-memory'
    } else if (page === 'chrome-memory' && document.querySelector('#chrome-memory[aria-pressed="true"]')) {
      if (!document.querySelector('.chrome')?.textContent.includes('尚未采样')) return false
      document.querySelector('#transfer-page').click()
      root.dataset.page = 'transfer'
    } else if (page === 'transfer' && document.querySelector('#preset-preview')) {
      if (!document.querySelector('#skydive') || document.querySelector('#apply-transfer')) return false
      document.querySelector('#endpoint-page').click()
      root.dataset.page = 'back'
    } else if (page === 'back' && document.querySelector('.endpoints .item')) {
      if (document.querySelector('.quality-notice')) return false
      document.querySelector('.endpoints .item .remove').click()
      root.dataset.page = 'remove'
    } else if (page === 'remove') {
      document.querySelector('.endpoints .primary').click()
      root.dataset.page = 'removed'
    } else if (page === 'removed' && document.querySelector('#add-endpoint')) {
      if (document.querySelector('.endpoints .item')) return false
      if (!checkRunningCodex) return true
      document.querySelector('#launch-page').click()
      root.dataset.codex = 'select'
    }
    return false
  }
  const inherit = document.querySelector('input[value="inherit"]')
  if (!inherit) return false
  const demo = document.querySelector('#demo')
  if (!root.dataset.initial) {
    if (!inherit.checked || document.querySelector('#port') ||
        document.querySelector('footer code')?.textContent !== '不添加代理参数') return false
    root.dataset.initial = 'checked'
    if (demo) demo.click()
    return 1
  }
  // Windows prepares a plan for the built-in verifier. Other desktop
  // platforms use the independent Chromium preview.
  if (demo && demo.getAttribute('aria-pressed') !== 'true') return false
  if (inherit.checked) {
    if (document.querySelector('footer code')?.textContent !== '不添加代理参数') return false
    document.querySelector('input[value="http"]').click()
    return false
  }
  const input = document.querySelector('#port')
  if (!input) return false
  if (input.value !== String(port)) {
    input.value = String(port)
    input.dispatchEvent(new Event('input', { bubbles: true }))
    return false
  }

  const expected = `--proxy-server=http://127.0.0.1:${port}`
  if (document.querySelector('footer code')?.textContent !== expected) return false
  if (document.querySelector('#result.idle')) document.querySelector('.controls button').click()
  if (!document.querySelector('#result.open')) return false
  if (!demo) return true
  const submit = document.querySelector('#launch')
  if (!submit || submit.disabled) return false
  root.dataset.submitted = '1'
  submit.click()
  submit.click()
  return false
}
