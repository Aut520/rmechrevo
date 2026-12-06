<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { computed } from 'vue'
import { Monitor, Cpu, Check } from 'lucide-vue-next'

const props = defineProps<{
  gpuMode: string
  gpuModeCode: string
  pendingGpuMode: string | null
  busy: boolean
}>()

defineEmits<{
  (e: 'confirm-action', title: string, detail: string, action: string, payload?: Record<string, any>): void
}>()

const isDirect = computed(() => props.gpuModeCode === 'direct')
const isHybrid = computed(() => props.gpuModeCode === 'hybrid' || props.gpuModeCode === 'integrated_only')
const directDisabled = computed(() => props.busy || (isDirect.value && !props.pendingGpuMode))
const hybridDisabled = computed(() => props.busy || (isHybrid.value && !props.pendingGpuMode))
const gpuTagClass = computed(() => {
  if (isDirect.value) return 'direct'
  if (isHybrid.value) return 'hybrid'
  return 'unknown'
})
const gpuTagText = computed(() => {
  if (isDirect.value) return '独显直连'
  if (props.gpuModeCode === 'integrated_only') return '纯核显'
  if (props.gpuModeCode === 'hybrid') return '混合输出'
  return props.gpuMode || '检测中...'
})
</script>

<template>
  <section class="glass-card gpu-card">
    <div class="card-head">
      <strong>显卡输出 (MUX)</strong>
      <div class="gpu-tags">
        <span v-if="pendingGpuMode" class="pending-badge">
          待重启切换至 {{ pendingGpuMode }}
        </span>
        <span class="gpu-tag" :class="gpuTagClass">
          <i />
          {{ gpuTagText }}
        </span>
      </div>
    </div>

    <div class="mux-grid">
      <button
        class="mux-option"
        :class="{ active: isDirect }"
        :disabled="directDisabled"
        @click="
          $emit(
            'confirm-action',
            '切换为独显直连 (Direct)',
            '写入 MUX NVRAM，重启后生效。确定切换？',
            'SwitchGpuMode',
            { to_direct: true }
          )
        "
      >
        <div class="mux-top">
          <div class="mux-icon direct">
            <Monitor :size="18" />
          </div>
          <Check v-if="isDirect" :size="15" class="mux-check" />
        </div>
        <strong>独显直连</strong>
        <small>dGPU Only</small>
      </button>

      <button
        class="mux-option"
        :class="{ active: isHybrid }"
        :disabled="hybridDisabled"
        @click="
          $emit(
            'confirm-action',
            '切换为混合输出 (Hybrid)',
            '写入 MUX NVRAM，重启后生效。确定切换？',
            'SwitchGpuMode',
            { to_direct: false }
          )
        "
      >
        <div class="mux-top">
          <div class="mux-icon hybrid">
            <Cpu :size="18" />
          </div>
          <Check v-if="isHybrid" :size="15" class="mux-check" />
        </div>
        <strong>混合输出</strong>
        <small>Hybrid Optimus</small>
      </button>
    </div>
  </section>
</template>

<style scoped>
.gpu-card {
  display: flex;
  flex-direction: column;
}

.gpu-tag {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 2px 9px;
  border-radius: var(--radius-pill);
  font-size: 11px;
}

.gpu-tag i {
  width: 6px;
  height: 6px;
  border-radius: 50%;
}

.gpu-tag.direct {
  background: var(--tag-info-bg);
  border: 1px solid var(--tag-info-border);
  color: var(--tag-info-text);
}

.gpu-tag.direct i {
  background: var(--color-info);
}

.gpu-tag.hybrid {
  background: var(--tag-success-bg);
  border: 1px solid var(--tag-success-border);
  color: var(--tag-success-text);
}

.gpu-tags {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.pending-badge {
  display: inline-flex;
  align-items: center;
  padding: 2px 9px;
  border-radius: var(--radius-pill);
  font-size: 11px;
  font-weight: 600;
  background: var(--tag-warning-bg);
  border: 1px solid var(--tag-warning-border);
  color: var(--tag-warning-text);
}

.gpu-tag.unknown {
  background: var(--tag-muted-bg);
  border: 1px solid var(--tag-muted-border);
  color: var(--tag-muted-text);
}

.gpu-tag.unknown i {
  background: var(--tag-muted-text);
}

.gpu-tag.hybrid i {
  background: var(--color-success);
}

.mux-grid {
  flex: 1;
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
}

.mux-option {
  text-align: left;
  padding: 13px 14px;
  border-radius: var(--radius-md);
  background: var(--glass-sub-bg);
  border: 1px solid var(--glass-border);
  display: flex;
  flex-direction: column;
  justify-content: center;
  gap: 6px;
}

.mux-option:disabled {
  opacity: 1;
  cursor: default;
}

.mux-option:not(:disabled):hover {
  background: var(--pill-hover);
  border-color: var(--glass-border-hover);
  transform: translateY(-1px);
}

.mux-option.active {
  background: var(--accent-soft);
  border-color: var(--accent-border);
  box-shadow: 0 4px 14px var(--accent-glow);
}

.mux-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 4px;
}

.mux-icon {
  width: 34px;
  height: 34px;
  border-radius: 9px;
  display: grid;
  place-items: center;
}

.mux-icon.direct {
  background: var(--tag-info-bg);
  color: var(--color-info);
}

.mux-icon.hybrid {
  background: var(--tag-success-bg);
  color: var(--color-success);
}

.mux-check {
  color: var(--accent);
}

.mux-option strong {
  font-size: 13.5px;
  font-weight: 700;
}

.mux-option small {
  font-size: 11px;
  color: var(--text-muted);
}
</style>
