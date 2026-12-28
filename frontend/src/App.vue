<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { ref, reactive, computed, onMounted, onUnmounted, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'

import type {
  Tab,
  GpuModeCode,
  Telemetry,
  CustomTuningConfig,
  BatteryInfo,
  DriverStatus,
  ConfirmationInfo,
  RgbState,
  Sample
} from './types'

import { defaultTuningConfig, tabs, modes } from './constants'

import TitleBar from './layout/TitleBar.vue'
import Sidebar from './layout/Sidebar.vue'
import ToastNotice from './components/ToastNotice.vue'
import ConfirmModal from './components/ConfirmModal.vue'
import BackgroundSettings from './components/BackgroundSettings.vue'

import OverviewView from './views/OverviewView.vue'
import KeyboardView from './views/KeyboardView.vue'
import PowerView from './views/PowerView.vue'
import SystemView from './views/SystemView.vue'

import { useCommands, type Action } from './composables/useCommands'
import { useAutomation } from './composables/useAutomation'
import { cloneConfig, differences } from './tuning'
import CustomTuningPanel from './components/overview/CustomTuningPanel.vue'
import HistoryPanel from './components/HistoryPanel.vue'
import { Battery, PlugZap, LoaderCircle } from 'lucide-vue-next'

const active = ref<Tab>('overview')
const overlay = ref<'settings' | 'history' | 'tuning' | null>(null)
const confirmation = ref<ConfirmationInfo | null>(null)
const { online, synced, pending, pendingLabel, busy, notice, history, notify, disconnect, refresh, command, receipt, submittedTuning } = useCommands()
const { rules, evaluate, resetAutomation } = useAutomation(message => notify(message, 'error'))
const samples = ref<Sample[]>([])
const hasBattery = computed(() => batteryInfo.charge_full_mah > 0 || batteryInfo.capacity > 0 || batteryInfo.voltage > 0)
const linkState = computed(() => online.value ? (synced.value ? '守护服务在线' : '同步设备中') : '离线 · 自动重连中')
const activeTitle = computed(() => tabs.find(tab => tab.id === active.value)!.name)
const tuning = ref(defaultTuningConfig())
const applied = ref(defaultTuningConfig())
const dirty = computed(() => differences(tuning.value, applied.value).length > 0)
const tuningInfo = ref('')
const main = ref<HTMLElement>()
watch(active, () => main.value?.scrollTo(0, 0), { flush: 'post' })

const syncWarnings = ref<string[]>([])
const gpuPowerUnknown = ref(false)

const telemetry = reactive<Telemetry>({
  cpu_temp: null,
  gpu_temp: null,
  fan_cpu_rpm: null,
  fan_gpu_rpm: null
})

const currentMode = ref(-1)
const fanBoost = ref<boolean>(false)
const turboSubMode = ref<number>(1)
const fnLock = ref<boolean>(false)
const winLock = ref<boolean>(false)
const touchpadDisabled = ref<boolean>(false)
const batteryLimitMode = ref(-1)
const gpuMode = ref<string>('检测中...')
const gpuModeCode = ref<GpuModeCode>('unknown')
const pendingGpuMode = ref<string | null>(null)


const rgb = reactive<RgbState>({
  enabled: false,
  r: 255,
  g: 255,
  b: 255,
  brightness: 100,
  effect_mode: 0
})
const lastStaticRgb = ref<[number, number, number]>([255, 255, 255])

const batteryInfo = reactive<BatteryInfo>({
  capacity: 0,
  status: '读取中...',
  is_ac_online: false,
  voltage: 0,
  current_ma: 0,
  power_w: 0.0,
  health_percent: 0,
  cycle_count: 0,
  charge_now_mah: 0,
  charge_full_mah: 0,
  charge_design_mah: 0,
  limit_mode: -1,
  limit_mode_reg: 0,
  limit_up: 0,
  limit_down: 0,
  hardware_status_msg: '正在读取电池信息...'
})

const driverStatus = reactive<DriverStatus>({
  ready: false,
  acpi_call_loaded: false,
  acpi_call_installed: false,
  uniwill_loaded: false,
  hotkey_ready: false,
  hotkey_device: null,
  hotkey_name: null,
  message: '正在检测硬件通道...',
  hardware_info: {
    product_name: '--',
    board_name: '--',
    bios_version: '--',
    bios_date: '--',
    ec_version: '--',
    cpu_model: '--',
    gpu_model: '--',
    kernel_version: '--'
  }
})

function syncTuning(config: CustomTuningConfig, submitted?: CustomTuningConfig) {
  const replace = !dirty.value || (submitted && !differences(tuning.value, submitted).length)
  applied.value = cloneConfig(config)
  if (replace) tuning.value = cloneConfig(config)
}

function applyFullStatus(p: any) {
  syncWarnings.value = p.sync_warnings || []
  gpuPowerUnknown.value = !!p.dgpu_power_unknown
  if (p.mode !== undefined) currentMode.value = p.mode
  if (p.turbo_sub_mode !== undefined) turboSubMode.value = p.turbo_sub_mode
  if (p.fan_boost !== undefined) fanBoost.value = p.fan_boost
  if (p.win_lock !== undefined) winLock.value = p.win_lock
  if (p.touchpad_disabled !== undefined) touchpadDisabled.value = p.touchpad_disabled
  if (p.fn_lock !== undefined) fnLock.value = p.fn_lock
  if (p.rgb_power !== undefined) rgb.enabled = p.rgb_power
  if (p.rgb_r !== undefined) rgb.r = p.rgb_r
  if (p.rgb_g !== undefined) rgb.g = p.rgb_g
  if (p.rgb_b !== undefined) rgb.b = p.rgb_b
  if (p.rgb_brightness !== undefined) rgb.brightness = p.rgb_brightness
  if (p.rgb_effect_mode !== undefined) rgb.effect_mode = p.rgb_effect_mode
  if (rgb.effect_mode === 0) lastStaticRgb.value = [rgb.r, rgb.g, rgb.b]
  if (p.battery_limit_mode !== undefined) batteryLimitMode.value = p.battery_limit_mode
  if (p.battery_info) Object.assign(batteryInfo, p.battery_info)
  if (p.tuning) syncTuning(p.tuning)
  if (p.gpu_mode) gpuMode.value = p.gpu_mode
  if (p.gpu_mode_code) gpuModeCode.value = p.gpu_mode_code
  if ('pending_gpu_mode' in p) pendingGpuMode.value = p.pending_gpu_mode ?? null
  if (p.driver_status) Object.assign(driverStatus, p.driver_status)
}

function describeTuning(message: string) {
  const warnings = []
  if (message.includes('已缓存')) warnings.push('GPU 频率偏移仅缓存，请检查 X11 / Coolbits')
  if (message.includes('归零未确认')) warnings.push('GPU 偏移归零未确认，请检查 X11 / Coolbits')
  if (message.includes('接口不可用')) warnings.push('Dynamic Boost 接口不可用，设置仅保存')
  tuningInfo.value = warnings.join('。')
  return tuningInfo.value
}

function handleIpcEvent(event: any) {
  if (!event) return
  const type = event.type || Object.keys(event)[0]
  const p = event.payload || event[type] || event
  const submitted = submittedTuning(event.request_id)
  const mine = receipt(type, p, event.request_id)
  if (event.request_id && !mine) return
  if (p.success === false || type === 'Error') {
    notify(p.message || p.result || '设备操作失败', 'error')
    if (p.action !== 'Version' && p.action !== 'Tray') refresh()
    return
  }
  switch (type) {
    case 'FullStatus':
      applyFullStatus(p)
      synced.value = true
      break
    case 'ModeChanged':
      currentMode.value = p.mode
      turboSubMode.value = p.turbo_sub_mode ?? (p.mode === 0 ? turboSubMode.value : 1)
      fanBoost.value = p.fan_boost ?? false
      if (p.mode === 3 && !submitted && describeTuning(p.result || '')) notify(tuningInfo.value, 'warning')
      break
    case 'TurboSubModeChanged': turboSubMode.value = p.sub_mode; break
    case 'FanBoostChanged':
      fanBoost.value = p.enabled
      if (!mine && p.message) notify(p.message, 'success', false)
      break
    case 'SwitchChanged':
      if (p.switch_name === 'win_lock') winLock.value = p.state
      if (['touchpad', 'touchpad_disabled'].includes(p.switch_name)) touchpadDisabled.value = p.state
      if (p.switch_name === 'fn_lock') fnLock.value = p.state
      break
    case 'RgbChanged':
      for (const key of Object.keys(rgb) as (keyof RgbState)[]) {
        if (p[key] !== undefined) Object.assign(rgb, { [key]: p[key] })
      }
      if (rgb.effect_mode === 0) lastStaticRgb.value = [rgb.r, rgb.g, rgb.b]
      break
    case 'BatteryLimitChanged':
      batteryLimitMode.value = p.mode
      Object.assign(batteryInfo, p.battery_info)
      break
    case 'TuningResult': {
      const config = p.config || submitted
      if (config) {
        const sameRequest = submitted && !differences(config, submitted).length
        syncTuning(config, sameRequest ? submitted : undefined)
      }
      else refresh()
      const warning = describeTuning(p.message || '')
      if (mine) notify(warning || '自定义参数已应用', warning ? 'warning' : 'success')
      break
    }
    case 'GpuModeResult':
      gpuPowerUnknown.value = !!p.dgpu_power_unknown
      gpuMode.value = p.current_mode
      gpuModeCode.value = p.gpu_mode_code || 'unknown'
      pendingGpuMode.value = p.pending_gpu_mode ?? null
      break
    case 'DriverInstallResult': Object.assign(driverStatus, p.status); break
  }
  if (syncWarnings.value.length && ['ModeChanged', 'TuningResult', 'RgbChanged', 'SwitchChanged', 'BatteryLimitChanged'].includes(type)) {
    refresh()
  }
}

async function selectMode(mode: number) {
  if (mode !== currentMode.value && !await command('SetMode', { mode })) return
  if (mode === 3) overlay.value = 'tuning'
}

async function selectEffect(effect: number) {
  const restore = effect === 0 && rgb.effect_mode === 2
  const [r, g, b] = lastStaticRgb.value
  if (await command('SetRgbEffect', { effect_mode: effect }) && restore) {
    await command('SetRgbColor', { r, g, b })
  }
}

function confirmAction(title: string, detail: string, action: Action, payload = {}) {
  if (!busy.value) confirmation.value = { title, detail, action, payload }
}

function confirmed() {
  const item = confirmation.value
  confirmation.value = null
  if (item) command(item.action as Action, item.payload)
}

async function windowAction(action: string) {
  try { await invoke(action) }
  catch (err) { notify('窗口操作失败，' + err, 'error') }
}

function connection(connected: boolean) {
  if (!connected) {
    if (online.value) resetAutomation()
    disconnect()
    confirmation.value = null
  } else if (!online.value) {
    online.value = true
  }
}

let ecFans: [number | null, number | null] = [null, null]
let ecFansAt = 0
function onTelemetry(readings: Telemetry) {
  const now = Date.now()
  Object.assign(telemetry, readings)
  if (online.value && now - ecFansAt < 3000) {
    telemetry.fan_cpu_rpm ??= ecFans[0]
    telemetry.fan_gpu_rpm ??= ecFans[1]
  }
  samples.value = [...samples.value.filter(sample => now - sample.time < 60000), { ...telemetry, time: now }].slice(-60)
}

function onPower(battery: BatteryInfo | null) {
  if (!battery) {
    batteryInfo.ac_known = false
    return
  }
  const { limit_mode, limit_down, limit_up, hardware_status_msg, limit_mode_reg, ...live } = battery
  if (!live.cycle_count && batteryInfo.cycle_count) live.cycle_count = batteryInfo.cycle_count
  if (live.status === '未充电 (电源接通)' && live.is_ac_online && batteryInfo.limit_up > 0 && batteryInfo.limit_up < 100 && live.capacity >= batteryInfo.limit_up) {
    live.status = '未充电 (适配器直通)'
  }
  if (live.status !== batteryInfo.status || batteryInfo.hardware_status_msg.startsWith('正在读取')) batteryInfo.hardware_status_msg = ''
  Object.assign(batteryInfo, live)
  if (limit_mode >= 0) {
    Object.assign(batteryInfo, { limit_mode, limit_down, limit_up, hardware_status_msg, limit_mode_reg })
    batteryLimitMode.value = limit_mode
  }
  const blocked = () => busy.value || !!confirmation.value || overlay.value === 'tuning' || dirty.value
  evaluate(battery.ac_known ? battery.is_ac_online : null, currentMode.value, blocked, mode => {
    return command('SetAutomaticMode', { mode }).then(ok => {
      if (ok) {
        const name = modes.find(item => item.id === mode)?.name
        if (name) notify('已自动切换到' + name)
        else if (mode === null) notify('自动规则已结束')
      }
      return ok
    })
  })
}

const unlisteners: UnlistenFn[] = []
onMounted(async () => {
  try {
    unlisteners.push(await listen('ipc-event', event => handleIpcEvent(event.payload)))
    unlisteners.push(await listen<boolean | { connected: boolean }>('connection-status', ({ payload }) => {
      connection(typeof payload === 'boolean' ? payload : payload.connected)
    }))
    unlisteners.push(await listen<Telemetry>('telemetry', event => onTelemetry(event.payload)))
    unlisteners.push(await listen<BatteryInfo | null>('power-sample', event => onPower(event.payload)))
    unlisteners.push(await listen<[number | null, number | null]>('ec-fans', ({ payload }) => {
      ecFans = payload
      ecFansAt = Date.now()
    }))
    const check = async () => {
      try {
        const connected = await invoke<boolean>('check_ipc_connected')
        if (connected && online.value && !synced.value) refresh()
        connection(connected)
      } catch { connection(false) }
    }
    const timer = setInterval(check, 5000)
    unlisteners.push(() => clearInterval(timer))
    await check()
  } catch (err) { notify('初始化失败，' + err, 'error') }
})

onUnmounted(() => unlisteners.forEach(stop => stop()))
</script>

<template>
  <div class="app-shell">
    <div class="app-wallpaper" />
    <div class="app-container">
      <Sidebar :active="active" :product="driverStatus.hardware_info.product_name === '--' ? 'Linux 硬件控制中心' : driverStatus.hardware_info.product_name" :connected="online && synced" :status="linkState"
        @select="active = $event" @open-settings="overlay = 'settings'" @history="overlay = 'history'" />
      <div class="app-stage">
        <TitleBar :title="activeTitle" @window-action="windowAction">
          <span v-if="pending" class="progress-label"><LoaderCircle class="spinning" :size="15" />正在{{ pendingLabel }}</span>
          <span v-else-if="!online || !synced" class="status-warn">{{ linkState }}</span>
          <button v-else-if="dirty" class="status-warn" @click="overlay = 'tuning'">调校有未应用的修改</button>
          <button v-else-if="syncWarnings.length" class="status-warn" :title="syncWarnings.join('；')" @click="active = 'system'">部分硬件状态未确认</button>
          <button v-if="hasBattery" class="title-power" @click="active = 'power'">
            <PlugZap v-if="batteryInfo.is_ac_online" :size="16" /><Battery v-else :size="16" />
            {{ !batteryInfo.ac_known ? '电源未知' : batteryInfo.is_ac_online ? '已插电' : '电池供电' }} · {{ batteryInfo.capacity }}%
          </button>
        </TitleBar>
        <main ref="main" class="app-main">
          <OverviewView v-if="active === 'overview'" :telemetry="telemetry" :samples="samples" :current-mode="currentMode"
            :silent-turbo="turboSubMode === 0" :fan-boost="fanBoost" :win-lock="winLock" :touchpad-disabled="touchpadDisabled"
            :fn-lock="fnLock" :gpu-mode-code="gpuModeCode" :pending-gpu-mode="pendingGpuMode" :battery="batteryInfo"
            :has-battery="hasBattery" :busy="busy" :tuning-info="tuningInfo" :synced="synced"
            @select-mode="selectMode" @toggle-silent-turbo="command('SetTurboSubMode', { sub_mode: turboSubMode === 0 ? 1 : 0 })"
            @toggle-fan-boost="command('SetFanBoost', { enabled: !fanBoost })" @toggle-win-lock="command('SetWinLock', { locked: !winLock })"
            @toggle-touchpad="command('SetTouchpadDisable', { disabled: !touchpadDisabled })" @toggle-fn-lock="command('SetFnLock', { enabled: !fnLock })"
            @power="active = 'power'" @tune="overlay = 'tuning'" />
          <KeyboardView v-else-if="active === 'keyboard'" :rgb="rgb" :fn-lock="fnLock" :busy="busy"
            @set-rgb-power="command('SetRgbPower', { enabled: $event })" @set-rgb-brightness="command('SetRgbBrightness', { percent: $event })"
            @select-rgb-effect="selectEffect" @select-rgb-color="([r, g, b]) => command('SetRgbColor', { r, g, b })"
            @toggle-fn-lock="command('SetFnLock', { enabled: !fnLock })" />
          <PowerView v-else-if="active === 'power'" :battery-info="batteryInfo" :has-battery="hasBattery" :battery-limit-mode="batteryLimitMode"
            :power-unknown="gpuPowerUnknown" :gpu-mode="gpuMode" :gpu-mode-code="gpuModeCode" :pending-gpu-mode="pendingGpuMode" :busy="busy" :pending="pending"
            @refresh-status="command('GetStatus')" @select-battery-limit="command('SetBatteryLimit', { mode: $event })" @confirm-action="confirmAction" />
          <SystemView v-else :driver-status="driverStatus" :warnings="syncWarnings"
            :busy="busy" :pending="pending" :synced="synced" @refresh-status="command('GetStatus')" @confirm-action="confirmAction"
            @notice="(msg, level) => notify(msg, level)" />
        </main>
      </div>
    </div>
    <BackgroundSettings v-if="overlay === 'settings'" v-model:rules="rules" @close="overlay = null" />
    <HistoryPanel v-else-if="overlay === 'history'" :history="history" @close="overlay = null" />
    <CustomTuningPanel v-else-if="overlay === 'tuning'" v-model="tuning" :applied="applied" :busy="busy" :info="tuningInfo"
      :applying="pending === 'SetCustomTuning'" :current-mode="currentMode" :synced="synced" @close="overlay = null"
      @apply="command('SetCustomTuning', { config: cloneConfig(tuning) })" />
    <ConfirmModal v-if="confirmation" :confirmation="confirmation" @cancel="confirmation = null" @confirm="confirmed" />
    <ToastNotice :notice="notice" @close="notice = null" />
  </div>
</template>
