<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { computed, type Component } from 'vue'
import type { Sample, Telemetry } from '../../types'
const props = defineProps<{
  metric: { label: string; field: keyof Telemetry; icon: Component; color: string }
  samples: Sample[]
  value: number | null
}>()
const fan = computed(() => props.metric.field.endsWith('rpm'))
const unit = computed(() => fan.value ? 'RPM' : '°C')
const peak = computed(() => {
  const values = props.samples.map(s => s[props.metric.field]).filter((n): n is number => n !== null)
  return values.length ? Math.max(...values) : null
})
const trace = computed(() => {
  const path: string[] = []
  const now = props.samples.at(-1)?.time ?? 0
  let previous = 0
  const maximum = Math.max(fan.value ? 6000 : 100, peak.value || 0)
  for (const sample of props.samples) {
    const n = sample[props.metric.field]
    if (n === null) { previous = 0; continue }
    const x = 200 - (now - sample.time) / 300
    const y = 37 - Math.max(n, 0) / maximum * 34
    path.push((sample.time - previous > 2300 ? 'M' : 'L') + x.toFixed(1) + ',' + y.toFixed(1))
    previous = sample.time
  }
  return path.join(' ')
})
</script>

<template>
  <div class="metric-cell" :style="{ '--metric': metric.color }">
    <div class="metric-name"><component :is="metric.icon" :size="14" />{{ metric.label }}</div>
    <div class="reading tabular"><strong>{{ value == null ? '—' : value.toFixed(fan ? 0 : 1) }}</strong><small>{{ unit }}</small></div>
    <svg class="trace" viewBox="0 0 200 40" preserveAspectRatio="none" aria-hidden="true">
      <path d="M0,20 H200" stroke="var(--glass-border)" stroke-dasharray="4 6" />
      <path :d="trace" fill="none" stroke="currentColor" stroke-width="2" vector-effect="non-scaling-stroke" stroke-linejoin="round" stroke-linecap="round" />
    </svg>
    <span class="peak tabular">峰值 {{ peak === null ? '—' : peak.toFixed(fan ? 0 : 1) }}</span>
  </div>
</template>

<style scoped>
.metric-cell { display: flex; flex-direction: column; min-height: 106px; padding: 11px 0 0; background: var(--glass-sub-bg); border: 1px solid var(--glass-divider); border-radius: 10px; position: relative; overflow: hidden; }
.metric-name, .reading { margin-inline: 13px; }
.metric-name { display: flex; align-items: center; gap: 6px; font-size: 12px; color: var(--text-secondary); }
.metric-name svg, .trace { color: var(--metric); }
.reading { display: flex; align-items: baseline; gap: 4px; margin-top: 4px; }
.reading strong { font-size: 27px; line-height: 1.2; font-weight: 600; letter-spacing: -.5px; }
.reading small, .peak { font-size: 11px; color: var(--text-secondary); }
.peak { position: absolute; top: 12px; right: 11px; }
.trace { display: block; width: 100%; height: 30px; margin-top: auto; flex: none; background: linear-gradient(transparent, color-mix(in srgb, var(--metric) 5%, transparent)); }
@container (max-width: 865px) { .peak { top: 14px; right: 9px; font-size: 10px; } .metric-cell { min-height: 98px; padding-top: 9px; } .metric-name, .reading { margin-inline: 10px; } .metric-name { font-size: 11px; } .reading strong { font-size: 25px; } .trace { height: 27px; } }
</style>
