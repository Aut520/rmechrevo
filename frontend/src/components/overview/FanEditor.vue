<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { computed, ref } from 'vue'
import { automaticCurve } from '../../tuning'
const props = defineProps<{ label: string; duty: number; curve?: number[]; original: number; originalCurve?: number[] }>()
const emit = defineEmits<{ edit: [duty: number, curve?: number[]] }>()
const expanded = ref(false)
const steps = computed(() => props.curve ?? automaticCurve(props.duty))
const previous = computed(() => props.originalCurve ?? automaticCurve(props.original))
const changed = computed(() => props.duty !== props.original || JSON.stringify(props.curve) !== JSON.stringify(props.originalCurve))
function setLimit(limit: number) {
  const points = props.curve?.map((step, i) => i === 9 ? limit * 2 : Math.min(step, limit * 2))
  emit('edit', limit, points)
}
function setStep(index: number, event: Event) {
  const input = event.target as HTMLInputElement
  const next = [...steps.value]
  const value = Number(input.value)
  if (input.value && input.validity.valid) {
    next[index] = value * 2
    emit('edit', next[9] / 2, next)
  }
  input.value = String(next[index] / 2)
}
</script>

<template>
  <div class="fan-editor">
    <div class="fan-top"><strong>{{ label }}</strong><span v-if="changed" class="muted">原 {{ original }}%</span><b>{{ duty }}%</b></div>
    <input class="glass-range" :aria-label="label + '上限'" type="range" min="20" max="100" :value="duty"
      :style="{ '--fill': (duty - 20) * 1.25 + '%' }" @input="setLimit(+($event.target as HTMLInputElement).value)" />
    <div class="steps">
      <label v-for="(n, i) in steps" :key="i" :title="'第 ' + (i + 1) + ' 阶 · ' + n / 2 + '%'">
        <span><i :style="{height: n / 2 + '%'}" :class="{ changed: previous[i] !== n }" /></span>
        <input v-if="expanded" type="number" :aria-label="label + '第' + (i + 1) + '阶百分比'" :min="i === 9 ? 20 : 15" max="100"
          :step="i === 9 ? 1 : .5" :value="n / 2" @change="setStep(i, $event)" />
      </label>
    </div>
    <div class="actions">
      <button class="text-btn" :aria-expanded="expanded" @click="expanded = !expanded">{{ expanded ? '收起' : '编辑十阶' }} · {{ curve ? '手动' : '自动' }}</button>
      <button v-if="curve" class="text-btn" @click="emit('edit', duty)">自动曲线</button>
      <button v-if="changed" class="text-btn" @click="emit('edit', original, originalCurve?.slice())">撤销</button>
    </div>
  </div>
</template>
<style scoped>
.fan-editor { display: grid; gap: 10px; min-width: 0; }
.fan-top, .actions { display: flex; align-items: center; gap: 8px; font-size: 13px; }
b { margin-left: auto; color: var(--accent); }
.actions { justify-content: space-between; }
.actions button { font-size: 12px; }
.steps { display: grid; grid-template-columns: repeat(10, minmax(0,1fr)); gap: 3px; }
.steps span { display: flex; align-items: end; height: 52px; background: var(--glass-sub-bg); border-radius: 4px; }
.steps i { width: 100%; background: var(--accent-secondary); border-radius: 4px; }
.steps .changed { background: var(--accent); }
.steps input { font-size: 11px; width: 100%; height: 26px; text-align: center; background: var(--glass-input-bg); margin-top: 4px; border-radius: 4px; }
input::-webkit-inner-spin-button { appearance: none; }
</style>
