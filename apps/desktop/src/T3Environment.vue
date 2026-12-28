<script setup lang="ts">
import { codexName } from './session'

defineProps<{ endpoint: string, codex?: boolean }>()
</script>

<template>
  <p>仅本次 {{ codex ? codexName : 'T3 Code' }} 进程树 · <code>NODE_USE_ENV_PROXY=1</code></p>
  <p><code>HTTP_PROXY</code> 和 <code>HTTPS_PROXY</code> 均为 <code>{{ endpoint }}</code></p>
  <p>保留 <code>NO_PROXY</code> 原有条目，补充本机回环地址。</p>
</template>
