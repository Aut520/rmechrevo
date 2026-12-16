<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import TelemetryDashboard from '../components/overview/TelemetryDashboard.vue'
import ModeSelector from '../components/overview/ModeSelector.vue'
import HardwareSwitches from '../components/overview/HardwareSwitches.vue'
import TopologyBanner from '../components/overview/TopologyBanner.vue'
import type { Telemetry, BatteryInfo, Sample, GpuModeCode } from '../types'

defineProps<{
  telemetry: Telemetry
  samples: Sample[]
  currentMode: number
  silentTurbo: boolean
  fanBoost: boolean
  winLock: boolean
  touchpadDisabled: boolean
  fnLock: boolean
  gpuModeCode: GpuModeCode
  pendingGpuMode: string | null
  battery: BatteryInfo
  hasBattery: boolean
  busy: boolean
  synced: boolean
  tuningInfo: string
}>()
defineEmits<{
  'select-mode': [id: number]
  'toggle-silent-turbo': []
  'toggle-fan-boost': []
  'toggle-win-lock': []
  'toggle-touchpad': []
  'toggle-fn-lock': []
  power: []
  tune: []
}>()
</script>

<template>
  <div class="bento-page overview">
    <ModeSelector :current-mode="currentMode" :silent-turbo="silentTurbo" :busy="busy" :info="tuningInfo" :synced="synced"
      @select-mode="$emit('select-mode', $event)" @toggle-silent-turbo="$emit('toggle-silent-turbo')" @tune="$emit('tune')" />
    <TelemetryDashboard :telemetry="telemetry" :samples="samples" />
    <HardwareSwitches :fn-lock="fnLock" :fan-boost="fanBoost" :win-lock="winLock" :touchpad-disabled="touchpadDisabled" :busy="busy"
      @toggle-fan-boost="$emit('toggle-fan-boost')" @toggle-win-lock="$emit('toggle-win-lock')"
      @toggle-touchpad="$emit('toggle-touchpad')" @toggle-fn-lock="$emit('toggle-fn-lock')" />
    <TopologyBanner :gpu-mode-code="gpuModeCode" :pending-gpu-mode="pendingGpuMode" :battery="battery" :has-battery="hasBattery" :synced="synced" @power="$emit('power')" />
  </div>
</template>

<style scoped>
.overview { display: grid; grid-template-columns: minmax(0, 1.08fr) minmax(0, 1fr); align-content: start; align-items: stretch; }
@container (max-width: 695px) {
  .overview { grid-template-columns: minmax(0, 1fr); }
}
</style>
