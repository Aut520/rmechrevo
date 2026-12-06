<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { ref, watch } from 'vue'
import { Lock, Unlock, Undo2, Check } from 'lucide-vue-next'
import type { CustomTuningConfig } from '../../types'

const props = defineProps<{
  tuning: CustomTuningConfig
  cpuUnlocked: boolean
  tuningDirty: boolean
  cpuMaxPl1: number
  cpuMaxPl2: number
  validation: string | null
  busy: boolean
}>()

const emit = defineEmits<{
  (e: 'toggle-cpu-unlock'): void
  (e: 'edit-tuning'): void
  (e: 'restore-tuning'): void
  (e: 'apply-tuning'): void
}>()

const restoredHint = ref(false)

watch(
  () => props.tuningDirty,
  dirty => {
    if (!dirty) restoredHint.value = false
  }
)

function handleEdit() {
  restoredHint.value = false
  emit('edit-tuning')
}

function handleRestore() {
  restoredHint.value = true
  emit('restore-tuning')
}

function handleApply() {
  restoredHint.value = false
  emit('apply-tuning')
}
</script>

<template>
  <section class="glass-card custom-panel">
    <div class="card-head">
      <div class="title-wrap">
        <span class="white-dot" />
        <strong>自定义参数</strong>
      </div>

      <div class="head-actions">
        <div class="pill-switch">
          <button :class="{ active: !cpuUnlocked }" @click="cpuUnlocked && $emit('toggle-cpu-unlock')">
            <Lock :size="11" />
            <span>120W</span>
          </button>
          <button class="danger" :class="{ active: cpuUnlocked }" @click="!cpuUnlocked && $emit('toggle-cpu-unlock')">
            <Unlock :size="11" />
            <span>140W</span>
          </button>
        </div>
        <button class="btn btn-secondary btn-sm" @click="handleRestore">
          <Undo2 :size="12" />
          <span>默认</span>
        </button>
        <button class="btn btn-primary btn-sm" :disabled="busy || !!validation" @click="handleApply">
          <Check :size="12" />
          <span>{{ tuningDirty ? '应用 *' : '应用' }}</span>
        </button>
      </div>
    </div>

    <p v-if="validation" class="val-msg status-err">{{ validation }}</p>
    <p v-else-if="restoredHint && tuningDirty" class="val-msg status-accent">已重置为默认参数，需点击应用生效</p>

    <div class="tuning-grid">
      <div class="tuning-col">
        <div class="col-title">CPU 功耗</div>
        <label class="slider-item" :class="{ alert: cpuUnlocked }">
          <div class="slider-top">
            <span>SPL 持续</span>
            <div class="num-wrap">
              <input type="number" min="35" :max="cpuMaxPl1" v-model.number="tuning.cpu_pl1" @input="handleEdit" />
              <em>W</em>
            </div>
          </div>
          <input type="range" min="35" :max="cpuMaxPl1" v-model.number="tuning.cpu_pl1" class="glass-range" @input="handleEdit" />
        </label>

        <label class="slider-item" :class="{ alert: cpuUnlocked }">
          <div class="slider-top">
            <span>sPPT 短时</span>
            <div class="num-wrap">
              <input type="number" min="35" :max="cpuMaxPl2" v-model.number="tuning.cpu_pl2" @input="handleEdit" />
              <em>W</em>
            </div>
          </div>
          <input type="range" min="35" :max="cpuMaxPl2" v-model.number="tuning.cpu_pl2" class="glass-range" @input="handleEdit" />
        </label>

        <label class="slider-item">
          <div class="slider-top">
            <span>fPPT 峰值</span>
            <div class="num-wrap">
              <input type="number" min="35" max="215" v-model.number="tuning.cpu_pl4" @input="handleEdit" />
              <em>W</em>
            </div>
          </div>
          <input type="range" min="35" max="215" v-model.number="tuning.cpu_pl4" class="glass-range" @input="handleEdit" />
        </label>
      </div>

      <div class="tuning-col">
        <div class="col-title">GPU 偏移</div>
        <label class="slider-item">
          <div class="slider-top">
            <span>核心频率</span>
            <div class="num-wrap">
              <input type="number" min="-500" max="500" step="1" v-model.number="tuning.gpu_core_offset" @input="handleEdit" />
              <em>MHz</em>
            </div>
          </div>
          <input type="range" min="-500" max="500" step="5" v-model.number="tuning.gpu_core_offset" class="glass-range" @input="handleEdit" />
        </label>

        <label class="slider-item">
          <div class="slider-top">
            <span>显存频率</span>
            <div class="num-wrap">
              <input type="number" min="-1000" max="1500" step="1" v-model.number="tuning.gpu_mem_offset" @input="handleEdit" />
              <em>MHz</em>
            </div>
          </div>
          <input type="range" min="-1000" max="1500" step="25" v-model.number="tuning.gpu_mem_offset" class="glass-range" @input="handleEdit" />
        </label>

        <label class="slider-item">
          <div class="slider-top">
            <span>Dynamic Boost</span>
            <div class="num-wrap">
              <input type="number" min="0" max="25" v-model.number="tuning.gpu_dynamic_boost" @input="handleEdit" />
              <em>W</em>
            </div>
          </div>
          <input type="range" min="0" max="25" step="1" v-model.number="tuning.gpu_dynamic_boost" class="glass-range" @input="handleEdit" />
        </label>
      </div>

      <div class="tuning-col tuning-fan-col">
        <div class="col-title">自定义风扇转速</div>
        <div class="fan-grid">
          <label class="slider-item">
            <div class="slider-top">
              <span>左风扇 (CPU)</span>
              <div class="num-wrap">
                <input type="number" min="20" max="100" step="1" v-model.number="tuning.fan_left_duty" @input="handleEdit" />
                <em>%</em>
              </div>
            </div>
            <input type="range" min="20" max="100" step="1" v-model.number="tuning.fan_left_duty" class="glass-range" @input="handleEdit" />
          </label>

          <label class="slider-item">
            <div class="slider-top">
              <span>右风扇 (GPU)</span>
              <div class="num-wrap">
                <input type="number" min="20" max="100" step="1" v-model.number="tuning.fan_right_duty" @input="handleEdit" />
                <em>%</em>
              </div>
            </div>
            <input type="range" min="20" max="100" step="1" v-model.number="tuning.fan_right_duty" class="glass-range" @input="handleEdit" />
          </label>
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
.custom-panel {
  border-color: var(--custom-border);
  box-shadow: 0 6px 22px var(--custom-glow);
  animation: fade-in 0.2s ease;
}

.title-wrap {
  display: flex;
  align-items: center;
  gap: 8px;
}

.white-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--custom-accent);
  box-shadow: 0 0 8px var(--custom-border);
}

.head-actions {
  display: flex;
  align-items: center;
  gap: 8px;
}

.val-msg {
  margin-bottom: 10px;
  font-size: 12px;
}

.tuning-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 14px;
}

.tuning-col {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.col-title {
  font-size: 11.5px;
  color: var(--text-muted);
  padding-left: 2px;
}

.slider-item {
  padding: 9px 12px;
  border-radius: var(--radius-sm);
  background: var(--glass-sub-bg);
  border: 1px solid var(--glass-divider);
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.slider-item.alert {
  border-color: rgba(248, 113, 113, 0.4);
}

.slider-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 12px;
  color: var(--text-secondary);
}

.num-wrap {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  padding: 1px 7px;
  border-radius: 5px;
  background: var(--glass-input-bg);
  border: 1px solid var(--glass-border);
}

.num-wrap input {
  width: 46px;
  border: 0;
  background: transparent;
  outline: none;
  text-align: right;
  font-weight: 700;
  font-variant-numeric: tabular-nums;
  font-family: var(--font-sans);
}

.num-wrap em {
  font-style: normal;
  font-size: 10.5px;
  color: var(--text-muted);
}

.tuning-fan-col {
  grid-column: 1 / -1;
}

.fan-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 14px;
}

@media (max-width: 880px) {
  .tuning-grid,
  .fan-grid {
    grid-template-columns: 1fr;
  }
}
</style>
