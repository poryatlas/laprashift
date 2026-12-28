// Approximate Vue's foreground lifecycle only. WebView2 itself stays hidden
// and may throttle rendering or timers regardless of document.hidden.
hidden => {
  if (!document.querySelector('#demo:enabled') || !document.querySelector('#traffic-page:enabled')) return false
  Object.defineProperty(document, 'hidden', { configurable: true, value: hidden })
  document.dispatchEvent(new Event('visibilitychange'))
  return true
}
