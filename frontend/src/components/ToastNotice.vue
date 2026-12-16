<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { watch } from 'vue'
import { AlertTriangle, CheckCircle2, X } from 'lucide-vue-next'
import type { NoticeInfo } from '../types'
const props = defineProps<{ notice: NoticeInfo | null }>()
const emit = defineEmits<{ close: [] }>()
watch(() => props.notice, (notice, _, onCleanup) => {
  if (!notice) return
  const timer = setTimeout(() => emit('close'), notice.level === 'success' ? 3500 : 7000)
  onCleanup(() => clearTimeout(timer))
})
</script>
<template>
  <div v-if="notice" class="toast dialog-surface" role="alert" :class="notice.level">
    <CheckCircle2 v-if="notice.level === 'success'" :size="18" /><AlertTriangle v-else :size="18" />
    <span class="copyable toast-msg">{{ notice.message }}</span>
    <button title="关闭" @click="$emit('close')"><X :size="16" /></button>
  </div>
</template>
<style scoped>
.toast { position: fixed; right: 20px; bottom: 20px; z-index: 300; display: flex; gap: 12px; align-items: center; max-width: min(445px,90vw); padding: 14px 16px; font-size: 13px; border-radius: 13px; animation: fade-in .15s ease; }
.toast > svg { flex: none; color: var(--color-success); }
.error > svg { color: var(--color-danger); }
.warning > svg { color: var(--color-warning); }
.toast-msg { max-height: 24vh; overflow: auto; white-space: pre-line; }
</style>
