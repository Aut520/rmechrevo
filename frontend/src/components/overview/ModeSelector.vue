<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { Gauge, Check, SlidersHorizontal } from 'lucide-vue-next'
import { modes } from '../../constants'
defineProps<{ currentMode: number; silentTurbo: boolean; busy: boolean; info: string; synced: boolean }>()
defineEmits<{ 'select-mode': [id: number]; 'toggle-silent-turbo': []; tune: [] }>()
</script>

<template>
  <section class="glass-card mode-hero">
    <div class="card-head">
      <strong><Gauge :size="18" />性能模式</strong>
      <div v-if="currentMode === 0" class="pill-switch">
        <button v-for="(name, i) in ['满血', '静音 80%']" :key="name" :aria-pressed="silentTurbo === !!i"
          :class="{ active: silentTurbo === !!i }" :disabled="busy" @click="silentTurbo !== !!i && $emit('toggle-silent-turbo')">{{ name }}</button>
      </div>
      <button v-else class="text-btn" :disabled="!synced" @click="$emit('tune')"><SlidersHorizontal :size="14" />调校参数</button>
    </div>
    <div class="modes-grid">
      <button v-for="mode in modes" :key="mode.id" :class="['mode-tile', mode.color, { selected: currentMode === mode.id && synced }]"
        :disabled="busy" :aria-pressed="currentMode === mode.id && synced" :title="mode.desc" @click="$emit('select-mode', mode.id)">
        <span class="mode-icon"><component :is="mode.icon" :size="20" /></span>
        <Check v-if="currentMode === mode.id && synced" class="check" :size="16" />
        <span class="mode-copy"><strong>{{ mode.name }}</strong><small>{{ mode.desc }}</small></span>
      </button>
    </div>
    <p v-if="currentMode === 3 && info" class="muted status-warn">{{ info }}</p>
  </section>
</template>

<style scoped>
.mode-hero { display: flex; flex-direction: column; }
.modes-grid { display: grid; flex: 1; grid-template-columns: repeat(2,minmax(0,1fr)); gap: 10px; }
.mode-tile {
  position: relative;
  display: flex;
  align-items: center;
  text-align: left;
  gap: 11px;
  min-height: 88px;
  padding: 14px 12px;
  border-radius: 10px;
  background: var(--glass-sub-bg);
  border: 1px solid var(--glass-divider);
  --mode: var(--accent);
}
.red { --mode: var(--color-danger); }
.cyan { --mode: var(--color-info); }
.green { --mode: var(--color-success); }
.mode-icon { display: grid; place-items: center; flex: none; width: 34px; height: 34px; border-radius: 9px; color: var(--mode); background: color-mix(in srgb, var(--mode) 12%, transparent); }
.mode-copy { display: grid; gap: 5px; min-width: 0; }
.mode-tile strong { font-size: 14px; font-weight: 600; }
.mode-tile small { color: var(--text-secondary); font-size: 11px; line-height: 1.5; }
.mode-tile:hover:enabled { border-color: color-mix(in srgb, var(--mode) 55%, transparent); }
.mode-tile.selected { background: color-mix(in srgb, var(--mode) 10%, var(--glass-sub-bg)); border-color: color-mix(in srgb, var(--mode) 60%, transparent); }
.check { position: absolute; right: 7px; top: 7px; color: var(--mode); }
.mode-hero p { margin-top: 8px; color: var(--color-warning); }
@container (max-width: 845px) { .mode-tile { padding-inline: 10px; gap: 8px; } .mode-tile small { font-size: 10.5px; } }
@media (max-height: 680px) { .mode-tile { min-height: 80px; padding-block: 10px; } }
</style>
