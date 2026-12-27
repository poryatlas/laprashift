// Each evaluation is synchronous. Let Vue and both IPC calls finish between polls.
port => {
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
  return !!document.querySelector('#result.open')
}
