<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { ref, computed, watch } from 'vue'
import { X, Cpu, Monitor, Fan, RotateCcw, Save, Trash2, SlidersHorizontal } from 'lucide-vue-next'
import type { CustomTuningConfig } from '../../types'
import { defaultTuningConfig } from '../../constants'
import { cloneConfig, differences, validateTuning } from '../../tuning'
import ModalFrame from '../ModalFrame.vue'
import FanEditor from './FanEditor.vue'

const props = defineProps<{ applied: CustomTuningConfig; currentMode: number; busy: boolean; applying: boolean; synced: boolean; info: string }>()
const tuning = defineModel<CustomTuningConfig>({ required: true })
const emit = defineEmits<{ close: []; apply: [] }>()
const unlocked = ref(tuning.value.cpu_pl1 > 120)
watch(() => tuning.value.cpu_pl1, value => {
  if (value > 120 && value === props.applied.cpu_pl1) unlocked.value = true
})
const changed = computed(() => differences(tuning.value, props.applied))
const validation = computed(() => validateTuning(tuning.value, unlocked.value))
const groups = computed(() => [
  { title: 'CPU 功耗', icon: Cpu, items: [
    { key: 'cpu_pl1', label: 'SPL 持续', min: 35, max: unlocked.value ? 140 : 120, unit: 'W' },
    { key: 'cpu_pl2', label: 'sPPT 短时', min: 35, max: 140, unit: 'W' },
    { key: 'cpu_pl4', label: 'fPPT 峰值', min: 35, max: 215, unit: 'W' }
  ] },
  { title: 'GPU 性能', icon: Monitor, items: [
    { key: 'gpu_core_offset', label: '核心偏移', min: -500, max: 500, unit: 'MHz' },
    { key: 'gpu_mem_offset', label: '显存偏移', min: -1000, max: 1500, unit: 'MHz' },
    { key: 'gpu_dynamic_boost', label: 'Dynamic Boost', min: 0, max: 25, unit: 'W' }
  ] }
] as const)
function setUnlock(enabled: boolean) {
  unlocked.value = enabled
  if (!enabled && tuning.value.cpu_pl1 > 120) tuning.value.cpu_pl1 = 120
}
function restore(config: CustomTuningConfig) {
  tuning.value = cloneConfig(config)
  unlocked.value = config.cpu_pl1 > 120
}
function setFan(side: 'left' | 'right', duty: number, curve?: number[]) {
  if (side === 'left') {
    tuning.value.fan_left_duty = duty
    tuning.value.fan_left_curve = curve
  } else {
    tuning.value.fan_right_duty = duty
    tuning.value.fan_right_curve = curve
  }
}
const presets = ref<{name: string; config: CustomTuningConfig}[]>([])
const presetName = ref('')
const selected = ref('')
const saving = ref(false)
const error = ref('')
const storageKey = 'rmechrevo_tuning_presets'
try {
  const saved = JSON.parse(localStorage.getItem(storageKey) || '[]')
  presets.value = saved.filter((item: any) => item?.name && item.config && !validateTuning(item.config, true))
} catch { error.value = '读取预设失败' }
function updatePresets(remove: boolean) {
  const name = remove ? selected.value : presetName.value.trim()
  if (!name) return
  if (!remove && presets.value.some(item => item.name === name)) { error.value = '已有同名预设，请更换名称'; return }
  const next = presets.value.filter(item => item.name !== name)
  if (!remove) next.push({ name, config: cloneConfig(tuning.value) })
  try {
    localStorage.setItem(storageKey, JSON.stringify(next))
    presets.value = next
    selected.value = remove ? '' : name
    saving.value = false
    presetName.value = error.value = ''
  } catch { error.value = '保存预设失败，请检查本地存储空间' }
}
function loadSelected() {
  const item = presets.value.find(item => item.name === selected.value)
  if (item) restore(item.config)
}
</script>

<template>
  <ModalFrame label="自定义性能调校" @close="emit('close')">
    <section class="dialog-surface custom-panel">
      <header>
        <strong><SlidersHorizontal :size="19" />自定义性能调校</strong>
        <button class="close-btn" title="关闭并保留草稿" @click="emit('close')"><X :size="16" /></button>
      </header>
      <div class="editor-scroll">
        <div class="presets">
          <select v-model="selected" aria-label="选择预设" class="glass-input" @change="loadSelected">
            <option value="" disabled>我的预设</option><option v-for="item in presets" :key="item.name">{{ item.name }}</option>
          </select>
          <button v-if="selected" class="text-btn" @click="loadSelected">重新载入</button>
          <button v-if="selected" class="close-btn" title="删除选中的预设" @click="updatePresets(true)"><Trash2 :size="15" /></button>
          <input v-if="saving" v-model="presetName" maxlength="24" class="glass-input" placeholder="预设名称" aria-label="预设名称" @keyup.enter="!validation && updatePresets(false)" />
          <button class="btn btn-secondary btn-sm" :disabled="!!validation" @click="saving ? updatePresets(false) : saving = true"><Save :size="14" />{{ saving ? '保存' : '另存预设' }}</button>
          <button class="text-btn" @click="restore(defaultTuningConfig()); selected = ''">恢复默认</button>
        </div>
        <p v-if="error" class="status-err">{{ error }}</p>
        <div class="editor-grid">
          <section v-for="group in groups" :key="group.title" class="subpanel">
            <div class="card-head">
              <strong><component :is="group.icon" :size="17" />{{ group.title }}</strong>
              <div v-if="group.icon === Cpu" class="pill-switch">
                <button v-for="(name,i) in ['120 W','140 W']" :key="name" :aria-pressed="unlocked === !!i" :class="{active: unlocked === !!i, danger: i}" @click="setUnlock(!!i)">{{ name }}</button>
              </div>
            </div>
            <div v-for="item in group.items" :key="item.key" class="slider-item">
              <div class="slider-top">
                <span>{{ item.label }}</span>
                <button v-if="changed.includes(item.key)" class="text-btn" title="恢复已应用值" @click="tuning[item.key] = applied[item.key]">
                  <RotateCcw :size="12" />{{ applied[item.key] }}
                </button>
                <input type="number" v-model.number="tuning[item.key]" :aria-label="item.label" :min="item.min" :max="item.max" />{{ item.unit }}
              </div>
              <input type="range" class="glass-range" v-model.number="tuning[item.key]" :aria-label="item.label + '调节'" :min="item.min" :max="item.max"
                :style="{ '--fill': Math.max(0, Math.min(100, (tuning[item.key] - item.min) / (item.max - item.min) * 100)) + '%' }" />
              <div class="scale"><span>{{ item.min }}</span><span>{{ item.max }}</span></div>
            </div>
          </section>
          <section class="subpanel fans">
            <div class="card-head"><strong><Fan :size="17" />风扇上限与曲线</strong><span class="muted">从左到右为第 1 至 10 阶 · 单位 %</span></div>
            <div class="editor-grid">
              <FanEditor label="左风扇 · CPU" :duty="tuning.fan_left_duty" :curve="tuning.fan_left_curve" :original="applied.fan_left_duty" :original-curve="applied.fan_left_curve" @edit="(n,c) => setFan('left',n,c)" />
              <FanEditor label="右风扇 · GPU" :duty="tuning.fan_right_duty" :curve="tuning.fan_right_curve" :original="applied.fan_right_duty" :original-curve="applied.fan_right_curve" @edit="(n,c) => setFan('right',n,c)" />
            </div>
          </section>
        </div>
      </div>
      <footer>
        <div aria-live="polite"><p :class="{ 'status-err': validation }">{{ !synced ? '等待重新连接' : validation || (changed.length ? changed.length + ' 项修改待应用' : '参数已同步') }}</p>
          <p v-if="info" class="status-warn">{{ info }}</p></div>
        <button class="btn btn-secondary" :disabled="!changed.length || applying" @click="restore(applied); selected = ''">放弃更改</button>
        <button class="btn btn-primary" :disabled="busy || !!validation" @click="emit('apply')">{{ applying ? '正在应用…' : currentMode === 3 ? '应用参数' : '应用并切入自定义' }}</button>
      </footer>
    </section>
  </ModalFrame>
</template>

<style scoped>
.custom-panel { display: flex; flex-direction: column; width: min(1040px, 96vw); max-height: 94vh; border-radius: 20px; overflow: hidden; }
header, footer, .presets, .slider-top, header strong { display: flex; align-items: center; gap: 10px; }
header, footer { padding: 14px 22px; justify-content: space-between; }
header { border-bottom: 1px solid var(--glass-divider); font-size: 17px; }
footer { border-top: 1px solid var(--glass-divider); font-size: 13px; }
footer > div { margin-right: auto; }
.editor-scroll { overflow: auto; padding: 14px 22px; }
.presets { margin-bottom: 14px; flex-wrap: wrap; }
.presets .glass-input { width: 165px; }
.presets .text-btn { margin-left: auto; }
.editor-grid { display: grid; grid-template-columns: repeat(2, minmax(0,1fr)); gap: var(--gap); }
.subpanel { background: var(--glass-sub-bg); border: 1px solid var(--glass-divider); padding: 14px 18px; border-radius: 13px; }
.card-head { min-height: 32px; margin-bottom: 8px; }
.card-head strong { font-size: 14px; }
.slider-item { display: grid; gap: 5px; }
.slider-item + .slider-item { margin-top: 7px; }
.slider-top { font-size: 12px; gap: 6px; }
.slider-top span { margin-right: auto; }
.slider-top input { width: 69px; text-align: right; background: var(--glass-input-bg); padding: 3px 5px; border-radius: 6px; border: 1px solid var(--glass-border); }
.scale { font-size: 11px; color: var(--text-muted); display: flex; justify-content: space-between; }
.fans { grid-column: 1 / -1; }
.fans .editor-grid { gap: 36px; }
@media (max-width: 850px) { .fans .editor-grid { grid-template-columns: 1fr; gap: 20px; } }
@media (max-width: 720px) { .editor-grid { grid-template-columns: 1fr; } }
</style>
