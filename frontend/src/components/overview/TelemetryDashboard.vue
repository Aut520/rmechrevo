<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { Activity, Cpu, Monitor, Fan } from 'lucide-vue-next'
import TelemetryCard from './TelemetryCard.vue'
import type { Telemetry, Sample } from '../../types'
defineProps<{ telemetry: Telemetry; samples: Sample[] }>()
const metrics = [
  { label: 'CPU 温度', field: 'cpu_temp', icon: Cpu, color: 'var(--color-danger)' },
  { label: 'GPU 温度', field: 'gpu_temp', icon: Monitor, color: 'var(--color-success)' },
  { label: '左风扇', field: 'fan_cpu_rpm', icon: Fan, color: 'var(--accent-secondary)' },
  { label: '右风扇', field: 'fan_gpu_rpm', icon: Fan, color: 'var(--accent-secondary)' }
] as const
</script>

<template>
  <section class="glass-card telemetry-panel">
    <div class="card-head"><strong><Activity :size="18" />实时监测</strong><span class="card-head-sub">最近 60 秒</span></div>
    <div class="telemetry-matrix">
      <TelemetryCard v-for="m in metrics" :key="m.field" :metric="m" :samples="samples" :value="telemetry[m.field]" />
    </div>
  </section>
</template>

<style scoped>
.telemetry-panel { display: flex; flex-direction: column; }
.telemetry-matrix { flex: 1; display: grid; grid-template-columns: repeat(2,minmax(0,1fr)); gap: 10px; }
</style>
