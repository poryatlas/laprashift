import { ref, watch, type Ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import type { Page } from './navigation'

export function useScheduleNotice(windows: boolean, visible: Ref<boolean>, page: Ref<Page>) {
  const schedule = ref<number | null>(null)
  const uncertain = ref(false)
  const stopping = ref(false)

  function updateSchedule(token: number | null) {
    schedule.value = token
    uncertain.value = false
  }

  // A restored WebView may have missed the original start. Never copy tab lists to the dashboard.
  watch([() => visible.value && page.value !== 'chrome', stopping], ([shown, pending], _, clean) => {
    if (!windows || !shown || pending) return
    let abandoned = false
    let timer: ReturnType<typeof setTimeout>
    clean(() => {
      abandoned = true
      clearTimeout(timer)
    })
    async function refresh() {
      try {
        const value = await invoke<number | null>('chrome_schedule_status')
        if (!abandoned) updateSchedule(value)
      } catch (error) {
        // Native visibility may change before the WebView receives its event.
        // Resume via the visibility watcher, without a timer while hidden.
        if (error === 'hidden') return
        if (!abandoned) uncertain.value = true
      }
      if (!abandoned && (schedule.value != null || uncertain.value)) timer = setTimeout(refresh, 30_000)
    }
    void refresh()
  }, { immediate: true })

  async function stopSchedule() {
    const token = schedule.value
    if (token == null || stopping.value) return
    stopping.value = true
    try {
      await invoke('chrome_schedule', { change: { kind: 'stop', token } })
      if (schedule.value === token) updateSchedule(null)
    } catch {
      uncertain.value = true
    } finally {
      stopping.value = false
    }
  }

  return { schedule, stopping, uncertain, updateSchedule, stopSchedule }
}
