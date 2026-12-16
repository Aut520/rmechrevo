<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { BatteryCharging, ChevronRight, Monitor, Plug, BatteryMedium } from 'lucide-vue-next'
import type { BatteryInfo, GpuModeCode } from '../../types'
defineProps<{ battery: BatteryInfo; hasBattery: boolean; gpuModeCode: GpuModeCode; pendingGpuMode: string | null; synced: boolean }>()
defineEmits<{ power: [] }>()
const gpuText = { direct: '独显直连', hybrid: '混合输出', integrated_only: '纯核显 · 独显已断电', unknown: '未识别' }
</script>

<template>
  <section class="glass-card summary">
    <div class="card-head">
      <strong><BatteryCharging :size="19" />电源与显卡</strong>
      <button class="text-btn" @click="$emit('power')">管理<ChevronRight :size="15" /></button>
    </div>
    <div class="charge"><b class="tabular">{{ hasBattery ? battery.capacity + '%' : '—' }}</b><span>{{ battery.status }}</span></div>
    <div class="track"><div :style="{width: (hasBattery ? battery.capacity : 0) + '%'}" /></div>
    <div class="row"><BatteryMedium :size="16" />充电上限<strong>{{ synced && battery.limit_up ? battery.limit_up + '%' : '—' }}</strong></div>
    <div class="row"><Monitor :size="16" />当前显卡<strong>{{ synced ? gpuText[gpuModeCode] : '—' }}</strong></div>
    <div v-if="pendingGpuMode" class="row status-warn"><Plug :size="16" />重启后<strong>{{ pendingGpuMode }}</strong></div>
  </section>
</template>

<style scoped>
.summary { display: flex; flex-direction: column; }
.charge, .row { display: flex; align-items: center; gap: 10px; }
.charge { justify-content: space-between; font-size: 12px; color: var(--text-secondary); }
.charge b { font-size: 30px; line-height: 1.25; color: var(--text-primary); }
.track { height: 7px; margin: 12px 0; border-radius: 10px; background: var(--track-bg); }
.track div { height: 100%; border-radius: inherit; background: linear-gradient(90deg, var(--color-success),var(--accent-secondary)); }
.row { min-height: 43px; font-size: 13px; }
.row + .row { border-top: 1px solid var(--glass-divider); }
.row svg { color: var(--text-secondary); }
.row strong { margin-left: auto; }
</style>
