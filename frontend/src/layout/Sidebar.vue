<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { ref } from 'vue'
import { History, PanelLeft, Settings2, Shuffle } from 'lucide-vue-next'
import { tabs } from '../constants'
import { useAppearance } from '../composables/useAppearance'
import type { Tab } from '../types'

defineProps<{ active: Tab; product: string; status: string; connected: boolean }>()
defineEmits<{ select: [tab: Tab]; 'open-settings': []; history: [] }>()
const { appearance, refreshRandomWallpaper } = useAppearance()
const collapsed = ref(false)
</script>

<template>
  <aside class="sidebar" :class="{ collapsed }">
    <div class="brand" data-tauri-drag-region>
      <img src="/icon.svg" width="36" height="36" alt="" />
      <div><strong>RMechrevo</strong><span :title="product">{{ product }}</span></div>
    </div>
    <nav aria-label="主导航">
      <button v-for="tab in tabs" :key="tab.id" class="nav-item" :title="tab.name" :aria-label="tab.name"
        :aria-current="active === tab.id ? 'page' : undefined" :class="{ active: active === tab.id }" @click="$emit('select', tab.id)">
        <component :is="tab.icon" :size="18" /><span>{{ tab.name }}</span>
      </button>
    </nav>
    <div class="sidebar-foot">
      <button v-if="appearance.bgMode === 'api'" class="nav-item" title="换一张壁纸" @click="refreshRandomWallpaper"><Shuffle :size="17" /><span>换一张壁纸</span></button>
      <button class="nav-item" title="操作记录" @click="$emit('history')"><History :size="17" /><span>操作记录</span></button>
      <button class="nav-item" title="外观与设置" @click="$emit('open-settings')"><Settings2 :size="17" /><span>外观与设置</span></button>
      <div class="daemon-state" :title="status" :class="{ online: connected }"><i /><span>{{ status }}</span>
        <button class="collapse-button" :aria-label="collapsed ? '展开侧栏' : '收起侧栏'" @click="collapsed = !collapsed"><PanelLeft :size="16" /></button>
      </div>
    </div>
  </aside>
</template>

<style scoped>
.sidebar {
  flex: none;
  width: clamp(170px, 15vw, 202px);
  display: flex;
  flex-direction: column;
  padding: 20px 12px 12px;
  gap: 24px;
  background: var(--glass-sidebar-bg);
  border-right: 1px solid var(--glass-divider);
  backdrop-filter: blur(var(--glass-blur)) saturate(135%);
  -webkit-backdrop-filter: blur(var(--glass-blur)) saturate(135%);
  overflow: auto;
}
.brand, .daemon-state, .nav-item { display: flex; align-items: center; gap: 10px; }
.brand { padding: 0 5px; }
.brand img { flex: none; }
.brand div { min-width: 0; }
.brand strong { font-size: 16px; letter-spacing: -.4px; }
.brand span { display: block; font-size: 11px; color: var(--text-secondary); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
nav, .sidebar-foot { display: grid; gap: 6px; }
.sidebar-foot { margin-top: auto; gap: 2px; }
.nav-item { height: 44px; padding: 0 14px; font-size: 14px; color: var(--text-secondary); border-radius: 11px; white-space: nowrap; }
.sidebar-foot .nav-item { font-size: 13px; height: 36px; }
.nav-item:hover, .collapse-button:hover { color: var(--text-primary); background: var(--pill-hover); }
.nav-item.active { background: var(--accent-soft); box-shadow: inset 0 0 0 1px var(--accent-border); color: var(--accent); font-weight: 700; }
.daemon-state { padding: 12px 6px 0; border-top: 1px solid var(--glass-divider); margin-top: 12px; color: var(--text-secondary); font-size: 12px; gap: 7px; }
.daemon-state i { width: 7px; height: 7px; border-radius: 50%; background: var(--color-warning); flex: none; }
.online i { background: var(--color-success); box-shadow: 0 0 9px var(--color-success); }
.collapse-button { padding: 5px; border-radius: 6px; margin-left: auto; }
.collapsed { width: 68px; padding-inline: 10px; }
.collapsed :is(.brand div, span) { display: none; }
.collapsed :is(.nav-item,.brand) { justify-content: center; padding: 0; }
@media (max-width: 1010px) {
  .sidebar { width: 66px; padding-inline: 10px; }
  .sidebar :is(.brand div,span,.collapse-button) { display: none; }
  .sidebar :is(.nav-item,.brand,.daemon-state) { justify-content: center; padding-inline: 0; }
}
@media (max-height: 550px) {
  .sidebar { gap: 12px; padding-block: 10px; }
  .nav-item { height: 37px; }
}
</style>
