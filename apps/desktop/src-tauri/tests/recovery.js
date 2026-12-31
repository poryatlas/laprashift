// Called only in a hidden smoke window. The test never opens a user profile.
stage => {
  if (stage === 0) {
    const button = document.querySelector('#quality-page:enabled')
    if (button?.getAttribute('aria-pressed') === 'false') button.click()
    return document.querySelector('.center .status')?.textContent === '未开启'
  }
  const failed = stage === 4
  const report = document.querySelector('.quality-report')
  if (!report || document.querySelector('.center .status')?.textContent !== (failed ? '连续失败' : '监控中')) return false
  const bars = [...report.querySelectorAll('.bars i')].map(item => item.className)
  return bars.length === stage && bars.every((kind, i) => kind === (i > 0 && i < 4 ? 'failure' : 'success')) &&
    !!document.querySelector('.running [role="alert"]') === failed &&
    report.querySelectorAll('ol.records .closed').length === 1 &&
    report.querySelectorAll('ol.records .open').length === (failed ? 0 : 1)
}
