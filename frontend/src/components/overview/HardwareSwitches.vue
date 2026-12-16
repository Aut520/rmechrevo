<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { computed } from 'vue'
import { Fan, LockKeyhole, MousePointer2, Keyboard, ToggleRight } from 'lucide-vue-next'
const props = defineProps<{ fanBoost: boolean; winLock: boolean; touchpadDisabled: boolean; fnLock: boolean; busy: boolean }>()
const emit = defineEmits<{ 'toggle-fan-boost': []; 'toggle-win-lock': []; 'toggle-touchpad': []; 'toggle-fn-lock': [] }>()
const switches = computed(() => [
  { icon: Fan, label: '暴风强冷', state: props.fanBoost, toggle: () => emit('toggle-fan-boost') },
  { icon: LockKeyhole, label: 'Win 键锁定', state: props.winLock, toggle: () => emit('toggle-win-lock') },
  { icon: MousePointer2, label: '触控板', state: !props.touchpadDisabled, toggle: () => emit('toggle-touchpad') },
  { icon: Keyboard, label: 'Fn 键翻转', state: props.fnLock, toggle: () => emit('toggle-fn-lock') }
])
</script>

<template>
  <section class="glass-card switches-panel">
    <div class="card-head"><strong><ToggleRight :size="19" />快捷控制</strong></div>
    <button v-for="item in switches" :key="item.label" role="switch" :aria-checked="item.state" :disabled="busy" class="switch-row" @click="item.toggle">
      <component :is="item.icon" :size="17" :class="{ spinning: item.icon === Fan && item.state }" />
      <span>{{ item.label }}</span><span class="ios-toggle" :class="{ on: item.state }"><i /></span>
    </button>
  </section>
</template>

<style scoped>
.switches-panel { display: flex; flex-direction: column; }
.card-head { margin-bottom: 6px; }
.switch-row { display: flex; min-height: 43px; align-items: center; gap: 12px; padding: 8px 2px; font-size: 13px; }
.switch-row + .switch-row { border-top: 1px solid var(--glass-divider); }
.switch-row:hover:enabled { color: var(--accent); }
.switch-row svg { color: var(--text-secondary); }
.switch-row[aria-checked=true] svg { color: var(--accent); }
.ios-toggle { margin-left: auto; }
</style>
