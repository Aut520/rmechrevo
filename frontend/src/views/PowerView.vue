<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { computed } from 'vue'
import { BatteryCharging, BatteryMedium, Check, RefreshCw, Monitor, Zap, ZapOff, Power, Cpu } from 'lucide-vue-next'
import { batteryModes } from '../constants'
import type { Action } from '../composables/useCommands'
import type { BatteryInfo, GpuModeCode } from '../types'

const props = defineProps<{
  batteryInfo: BatteryInfo
  hasBattery: boolean
  batteryLimitMode: number
  gpuMode: string
  gpuModeCode: GpuModeCode
  powerUnknown: boolean
  pendingGpuMode: string | null
  busy: boolean
  pending: Action | null
}>()
const emit = defineEmits<{
  'refresh-status': []
  'select-battery-limit': [mode: number]
  'confirm-action': [title: string, detail: string, action: Action, payload?: Record<string, any>]
}>()
const direct = computed(() => props.gpuModeCode === 'direct')
const off = computed(() => props.powerUnknown || props.gpuModeCode === 'integrated_only')
const unknown = computed(() => props.gpuModeCode === 'unknown')
const output = computed(() => unknown.value ? props.gpuMode : direct.value ? '独显直连' : '混合输出')
const powerState = computed(() => {
  if (props.powerUnknown) return '供电状态未知，请先恢复独显供电'
  if (unknown.value) return '等待检测显示模式'
  if (direct.value) return '已接通 · 直连模式锁定'
  return off.value ? '已断开 · 当前仅使用核显' : '已接通 · 按需调用独显'
})
const plan = computed(() => batteryModes.find(b => b.mode === props.batteryLimitMode))
const batteryNote = computed(() => {
  const b = props.batteryInfo
  if (!props.hasBattery) return '等待电池信息'
  if (b.is_ac_online && b.status.includes('直通')) return '电量已达到养护上限，适配器正在直接供电。'
  return b.hardware_status_msg || plan.value?.desc || b.status
})
function capacity(value: number) {
  return value > 0 ? (value / 1000).toFixed(2) + ' Ah' : '—'
}
const metrics = computed(() => {
  const b = props.batteryInfo
  const known = b.charge_full_mah > 0 && b.charge_design_mah > 0
  return [
    ['电压', b.voltage > 0 ? b.voltage.toFixed(2) + ' V' : '—'],
    ['电流', b.current_ma + ' mA'], ['功率', b.power_w.toFixed(1) + ' W'],
    ['健康度', known ? b.health_percent + '%' : '—'], ['循环次数', b.cycle_count ? b.cycle_count + ' 次' : '—'],
    ['剩余容量', b.charge_now_mah || b.capacity === 0 ? (b.charge_now_mah / 1000).toFixed(2) + ' Ah' : '—'],
    ['满充容量', capacity(b.charge_full_mah)], ['设计容量', capacity(b.charge_design_mah)]
  ]
})
function changeMux(target: boolean) {
  const name = target ? '独显直连' : '混合输出'
  const cancel = props.pendingGpuMode && target === direct.value
  emit('confirm-action', cancel ? '取消待重启切换' : '切换为' + name,
    cancel ? '将启动配置恢复为当前的' + name + '。' : '将下次启动的显示输出设为' + name + '，重启后生效。', 'SwitchGpuMode', { to_direct: target })
}
</script>

<template>
  <div class="bento-page power-grid">
    <section class="glass-card bat-hero">
      <div class="card-head">
        <strong><BatteryCharging :size="19" />电池状态</strong>
        <button class="text-btn" :disabled="busy" @click="emit('refresh-status')"><RefreshCw :size="14" :class="{ spinning: pending === 'GetStatus' }" />刷新</button>
      </div>
      <div class="bat-main">
        <div class="battery-ring" :style="{ '--charge': (hasBattery ? batteryInfo.capacity : 0) + '%' }">
          <strong class="tabular">{{ hasBattery ? batteryInfo.capacity + '%' : '—' }}</strong>
        </div>
        <div><strong>{{ batteryInfo.status }}</strong><p class="muted">{{ hasBattery ? !batteryInfo.ac_known ? '电源状态未知' : batteryInfo.is_ac_online ? '外接适配器' : '使用电池' : '等待检测' }}</p></div>
      </div>
      <div class="metrics">
        <div v-for="[key, value] in metrics" :key="key"><span>{{ key }}</span><b class="tabular">{{ hasBattery ? value : '—' }}</b></div>
      </div>
    </section>
    <section class="glass-card limits">
      <div class="card-head"><strong><BatteryMedium :size="19" />电池养护</strong><span class="card-head-sub">充电上限</span></div>
      <div class="limit-grid">
        <button v-for="b in batteryModes" :key="b.mode" :class="['limit-card', { selected: batteryLimitMode === b.mode }]" :aria-pressed="batteryLimitMode === b.mode"
          :disabled="busy || !hasBattery" :title="b.desc" @click="batteryLimitMode !== b.mode && emit('select-battery-limit', b.mode)">
          <Check v-if="batteryLimitMode === b.mode" class="limit-check" :size="15" />
          <strong class="tabular">{{ b.percent }}<small>%</small></strong><span>{{ b.label }}</span>
        </button>
      </div>
      <p class="plan">{{ plan?.desc || '等待守护服务同步充电上限' }}</p>
      <div class="thresholds">
        <div class="line"><span>充电区间</span><strong class="tabular">{{ batteryInfo.limit_up ? batteryInfo.limit_down + '% – ' + batteryInfo.limit_up + '%' : '—' }}</strong></div>
        <div class="track"><i :style="{ left: batteryInfo.limit_down + '%', right: (100 - batteryInfo.limit_up) + '%' }" /></div>
        <p>{{ batteryNote }}</p>
      </div>
    </section>
    <section class="glass-card gpu-controls">
      <div class="card-head"><strong><Monitor :size="19" />显卡管理</strong>
        <span v-if="pendingGpuMode" class="status-warn">重启后切换至 {{ pendingGpuMode }}</span>
        <span v-else class="card-head-sub">{{ unknown ? '正在检测' : '当前输出 · ' + output }}</span>
      </div>
      <div class="gpu-row">
        <div><strong>显示输出模式 · MUX</strong><p>{{ pending === 'SwitchGpuMode' ? '正在设置显示输出…' : '切换后需重启电脑' }}</p></div>
        <div class="mux-options">
          <button v-for="(name,i) in ['混合输出', '独显直连']" :key="name" :aria-pressed="!unknown && direct === !!i"
            :class="['btn', !unknown && direct === !!i ? 'current' : 'btn-secondary']"
            :disabled="busy || unknown || (pendingGpuMode ? direct !== !!i : direct === !!i)" @click="changeMux(!!i)">
            <component :is="i ? Monitor : Cpu" :size="15" />{{ name }}
            <small v-if="pendingGpuMode && direct === !!i">取消切换</small>
          </button>
        </div>
      </div>
      <div class="gpu-row">
        <div><strong>运行时独显供电</strong><p>{{ pending === 'SetDgpuRuntimePower' ? '正在切换供电…' : powerState }}</p></div>
        <button v-if="powerUnknown || (!direct && !unknown)" class="btn" :class="off ? 'btn-primary' : 'btn-danger'" :disabled="busy"
          @click="emit('confirm-action', off ? '恢复独显供电' : '切断独显供电', off ? '重新接通独立显卡供电。' : '请先保存工作并关闭使用独显的应用。切断后将仅使用核显。', 'SetDgpuRuntimePower', { power_on: off })">
          <component :is="off ? Zap : ZapOff" :size="15" />{{ off ? '恢复供电' : '切断供电' }}
        </button>
        <span v-else class="lock"><Power :size="16" />{{ direct ? '直连锁定' : '不可用' }}</span>
      </div>
    </section>
  </div>
</template>

<style scoped>
.power-grid { display: grid; grid-template-columns: repeat(2,minmax(0,1fr)); }
.power-grid section { display: flex; flex-direction: column; }
.bat-main, .line, .gpu-row, .mux-options, .lock { display: flex; align-items: center; gap: 10px; }
.bat-main { gap: 20px; margin-bottom: var(--gap); }
.bat-main strong { font-size: 15px; }
.battery-ring { position: relative; width: clamp(74px, 12vh, 110px); aspect-ratio: 1; display: grid; place-items: center; }
.battery-ring::before { content: ''; position: absolute; inset: 0; border-radius: 100%; background: conic-gradient(var(--color-success) var(--charge), var(--track-bg) 0); mask: radial-gradient(closest-side,transparent 84%, black 87%); }
.battery-ring strong { font-size: clamp(18px, 2vw, 24px); }
.metrics, .limit-grid { display: grid; gap: 8px; }
.metrics { grid-template-columns: 1fr 1fr; flex: 1; gap: 0 18px; font-size: 12px; }
.metrics div { display: flex; justify-content: space-between; align-items: center; gap: 6px; border-top: 1px solid var(--glass-divider); min-height: 35px; }
.metrics span, .plan, .thresholds p, .gpu-row p, .lock { color: var(--text-secondary); font-size: 13px; }
.metrics b { font-size: 13px; white-space: nowrap; }
.limit-grid { grid-template-columns: repeat(3,1fr); }
.limit-card { position: relative; display: grid; gap: 6px; text-align: left; padding: 18px 12px; border: 1px solid var(--glass-border); border-radius: 12px; background: var(--glass-sub-bg); font-size: 13px; }
.limit-card.selected { border-color: var(--accent-border); background: var(--accent-soft); }
.limit-card:hover:enabled { border-color: var(--accent); }
.limit-card strong { font-size: 24px; }
.limit-card small { font-size: 14px; }
.limit-check { position: absolute; right: 8px; top: 8px; color: var(--accent); }
.plan { margin: var(--gap) 0; }
.thresholds { margin-top: auto; background: var(--glass-sub-bg); border-radius: 12px; padding: var(--pad); }
.thresholds p { line-height: 1.6; }
.line, .gpu-row { justify-content: space-between; }
.track { position: relative; height: 7px; background: var(--track-bg); border-radius: 10px; margin: 14px 0; }
.track i { position: absolute; inset-block: 0; background: var(--accent); border-radius: 10px; }
.gpu-controls { grid-column: 1/-1; }
.gpu-row { min-height: 75px; flex: 1; padding: 10px 0; }
.gpu-row + .gpu-row { border-top: 1px solid var(--glass-divider); }
.gpu-row p { margin-top: 4px; }
.current, .current:disabled { opacity: 1; color: var(--accent); background: var(--accent-soft); border: 1px solid var(--accent-border); }
@container (max-width: 800px) {
  .metrics { gap: 0 12px; }
  .metrics span, .metrics b { font-size: 12px; }
  .limit-card { padding: 18px 8px 10px; }
  .limit-card strong { font-size: 20px; }
}
@container (max-width: 675px) { .power-grid { grid-template-columns: 1fr; } .gpu-row { flex-wrap: wrap; } }
</style>
