<script setup lang="ts">
import { aiDuration } from './ai'
import { aiUsage, clearAiUsage } from './aiUsage'

function tokens(total: number | null, reports: number) {
  const amount = total === null ? '未知' : total.toLocaleString('zh-CN')
  return `${amount}（已报告 ${reports}/${aiUsage.value.calls} 次）`
}
</script>

<template>
  <details id="ai-usage" class="panel">
    <summary>AI 调用统计 · 本次运行 {{ aiUsage.calls }} 次</summary>
    <dl v-if="aiUsage.successRate !== null && aiUsage.averageMs !== null">
      <dt>成功率</dt>
      <dd>{{ +aiUsage.successRate.toFixed(1) }}%（成功 {{ aiUsage.succeeded }} 次，失败 {{ aiUsage.calls - aiUsage.succeeded }} 次）</dd>
      <dt>平均耗时</dt><dd>{{ aiDuration(Math.round(aiUsage.averageMs)) }}</dd>
      <dt>输入 token</dt><dd>{{ tokens(aiUsage.inputTokens, aiUsage.inputReports) }}</dd>
      <dt>输出 token</dt><dd>{{ tokens(aiUsage.outputTokens, aiUsage.outputReports) }}</dd>
    </dl>
    <footer>
      <p>每次生成尝试计 1 次，含模型测试。取消或回复未通过校验计为失败。读取列表和本地配置错误不计。<br>
        只合计已报告的 token，未报告不代表用量为零。统计仅保留在内存中，退出后清空。</p>
      <button type="button" :disabled="!aiUsage.calls" @click="clearAiUsage">清空统计</button>
    </footer>
  </details>
</template>

<style scoped>
details { min-width: 0; overflow-wrap: anywhere; font-variant-numeric: tabular-nums; }
dl { margin-block: 10px 0; }
footer { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; margin-top: 10px; }
p { flex: 1 1 320px; min-width: 0; }
button { min-height: 32px; padding: 4px 10px; margin-left: auto; }
</style>
