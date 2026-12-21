<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { Minus, Square, X } from 'lucide-vue-next'

defineProps<{
  title: string
}>()

defineEmits<{
  (e: 'window-action', action: 'minimize_window' | 'toggle_maximize' | 'hide_window'): void
}>()
</script>

<template>
  <header class="titlebar" data-tauri-drag-region @dblclick="$emit('window-action', 'toggle_maximize')">
    <div class="title-inner" data-tauri-drag-region>
      <h1 class="page-title" data-tauri-drag-region>{{ title }}</h1>
      <div class="title-details" @dblclick.stop><slot /></div>
    </div>

    <div class="win-controls" @dblclick.stop>
      <button class="win-btn" title="最小化" @click.stop="$emit('window-action', 'minimize_window')">
        <Minus :size="14" />
      </button>
      <button class="win-btn" title="最大化" @click.stop="$emit('window-action', 'toggle_maximize')">
        <Square :size="11" />
      </button>
      <button class="win-btn close" title="托盘可用时隐藏，不可用时退出" @click.stop="$emit('window-action', 'hide_window')">
        <X :size="15" />
      </button>
    </div>
  </header>
</template>

<style scoped>
.titlebar {
  position: relative;
  flex: none;
  padding: 0 var(--gutter);
  background: var(--glass-bar-bg);
  backdrop-filter: blur(var(--glass-blur)) saturate(135%);
  -webkit-backdrop-filter: blur(var(--glass-blur)) saturate(135%);
  border-bottom: 1px solid var(--glass-divider);
}
.title-inner, .title-details, .win-controls { display: flex; align-items: center; }
.title-inner { max-width: var(--content-width); height: var(--bar-height); margin: auto; justify-content: space-between; gap: 10px; }
.page-title { font-size: 18px; font-weight: 700; flex-shrink: 0; }
.title-details :slotted(button) { max-width: 24vw; text-overflow: ellipsis; white-space: nowrap; overflow: hidden; }
.title-details { min-width: 0; margin-right: 105px; gap: 16px; color: var(--text-secondary); font-size: 12px; }
.win-controls { position: absolute; top: 50%; transform: translateY(-50%); right: 12px; gap: 3px; }
.win-btn {
  width: 30px;
  height: 30px;
  display: grid;
  place-items: center;
  border-radius: 8px;
  color: var(--text-secondary);
}

.win-btn:hover {
  background: var(--pill-bg);
  color: var(--text-primary);
}

.win-btn.close:hover {
  background: rgba(239, 68, 68, 0.85);
  color: #ffffff;
}
</style>
