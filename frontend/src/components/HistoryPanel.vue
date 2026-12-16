<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { X, History } from 'lucide-vue-next'
import type { HistoryItem } from '../types'
import ModalFrame from './ModalFrame.vue'
defineProps<{ history: HistoryItem[] }>()
defineEmits<{ close: [] }>()
</script>
<template>
  <ModalFrame label="操作记录" @close="$emit('close')">
    <section class="log dialog-surface">
      <div class="card-head"><strong><History :size="18" />本次操作记录</strong><button class="close-btn" aria-label="关闭" @click="$emit('close')"><X :size="16" /></button></div>
      <p v-if="!history.length" class="muted">本次启动后还没有操作记录</p>
      <article v-for="(item, i) in history" :key="i" class="copyable">
        <time class="muted">{{ item.time }}</time><span :class="item.level">{{ item.message }}</span>
      </article>
    </section>
  </ModalFrame>
</template>
<style scoped>
.log { width: min(560px,90vw); padding: 22px; max-height: 85vh; overflow: auto; border-radius: 18px; }
article { display: flex; gap: 16px; padding: 12px 0; border-top: 1px solid var(--glass-divider); font-size: 13px; }
.error { color: var(--color-danger); }
.warning { color: var(--color-warning); }
</style>
