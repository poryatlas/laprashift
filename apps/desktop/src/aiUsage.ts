import { computed, shallowRef } from 'vue'

interface AiCall {
  ok: boolean
  ms: number
  inputTokens?: number
  outputTokens?: number
}

const empty = {
  calls: 0, succeeded: 0, totalMs: 0,
  inputTokens: 0, inputReports: 0, outputTokens: 0, outputReports: 0,
}
const totals = shallowRef(empty)

function reported(value: number | undefined) {
  return value !== undefined && Number.isSafeInteger(value) && value >= 0 ? value : null
}

// Keep only session totals. A provider may report either token count independently.
export function recordAiUsage({ ok, ms, inputTokens, outputTokens }: AiCall): void {
  const previous = totals.value
  const input = reported(inputTokens)
  const output = reported(outputTokens)
  totals.value = {
    calls: previous.calls + 1,
    succeeded: previous.succeeded + (ok ? 1 : 0),
    totalMs: previous.totalMs + (Number.isFinite(ms) && ms >= 0 ? ms : 0),
    inputTokens: previous.inputTokens + (input ?? 0),
    inputReports: previous.inputReports + (input === null ? 0 : 1),
    outputTokens: previous.outputTokens + (output ?? 0),
    outputReports: previous.outputReports + (output === null ? 0 : 1),
  }
}

export const aiUsage = computed(() => {
  const { calls, succeeded, totalMs, inputTokens, inputReports, outputTokens, outputReports } = totals.value
  return {
    calls, succeeded,
    successRate: calls ? succeeded * 100 / calls : null,
    averageMs: calls ? totalMs / calls : null,
    inputTokens: inputReports ? inputTokens : null, inputReports,
    outputTokens: outputReports ? outputTokens : null, outputReports,
  }
})

export function clearAiUsage() {
  totals.value = empty
}
