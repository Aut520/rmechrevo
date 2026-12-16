// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

import { computed, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import type { HistoryItem, NoticeInfo, CustomTuningConfig } from '../types'
import { differences } from '../tuning'

const commands = {
  GetStatus: ['FullStatus', '刷新设备状态'],
  SetMode: ['ModeChanged', '切换性能模式'],
  SetTurboSubMode: ['TurboSubModeChanged', '切换狂暴子模式'],
  SetFanBoost: ['FanBoostChanged', '切换暴风强冷'],
  SetFnLock: ['SwitchChanged', '切换 Fn 键', 'fn_lock'],
  SetWinLock: ['SwitchChanged', '切换 Win 键', 'win_lock'],
  SetTouchpadDisable: ['SwitchChanged', '切换触控板', 'touchpad_disabled'],
  SetRgbColor: ['RgbChanged', '更新背光颜色'],
  SetRgbBrightness: ['RgbChanged', '调整背光亮度'],
  SetRgbPower: ['RgbChanged', '切换键盘背光'],
  SetRgbEffect: ['RgbChanged', '切换灯效'],
  SetBatteryLimit: ['BatteryLimitChanged', '设置充电上限'],
  SetCustomTuning: ['TuningResult', '应用自定义参数'],
  SwitchGpuMode: ['GpuModeResult', '切换显卡输出'],
  SetDgpuRuntimePower: ['GpuModeResult', '切换独显供电'],
  InstallDrivers: ['DriverInstallResult', '加载硬件驱动'],
  InstallAcpiPatches: ['AcpiPatchResult', '部署睡眠补丁'],
  RollbackAcpiPatches: ['AcpiPatchResult', '回滚睡眠补丁'],
  InstallHibernateFix: ['HibernateFixResult', '加固休眠配置'],
  RollbackHibernateFix: ['HibernateFixResult', '回滚休眠配置']
}
export type Action = keyof typeof commands
interface Request {
  action: Action
  payload: Record<string, any>
  resolve: (ok: boolean) => void
  timer: ReturnType<typeof setTimeout>
}

export function useCommands() {
  const online = ref(false)
  const synced = ref(false)
  const pending = ref<Action | null>(null)
  const pendingLabel = computed(() => pending.value ? commands[pending.value][1] : '')
  const busy = computed(() => !online.value || !synced.value || !!pending.value)
  const notice = ref<NoticeInfo | null>(null)
  const history = ref<HistoryItem[]>([])
  let request: Request | undefined

  function notify(message: string, level: NoticeInfo['level'] = 'success', popup = true) {
    const item = { message, level }
    history.value.unshift({ ...item, time: new Date().toLocaleTimeString('zh-CN', { hour12: false }) })
    if (history.value.length > 50) history.value.pop()
    if (popup) notice.value = item
  }

  function finish(ok: boolean) {
    if (!request) return
    clearTimeout(request.timer)
    request.resolve(ok)
    request = undefined
    pending.value = null
  }

  function disconnect() {
    if (request) notify(pendingLabel.value + '期间连接中断，正在等待重新同步', 'warning')
    finish(false)
    online.value = false
    synced.value = false
  }

  async function refresh() {
    if (!online.value || pending.value) return
    try { await invoke('send_command', { action: 'GetStatus', payload: {} }) }
    catch { /* 连接状态由事件和定时检查维护 */ }
  }

  function command(action: Action, payload: Record<string, any> = {}): Promise<boolean> {
    if (!online.value || pending.value || (!synced.value && action !== 'GetStatus')) {
      notify(pendingLabel.value ? '正在' + pendingLabel.value : '等待守护服务同步后再试', 'warning')
      return Promise.resolve(false)
    }
    pending.value = action
    const label = commands[action][1]
    return new Promise(resolve => {
      const timer = setTimeout(() => {
        finish(false)
        synced.value = false
        notify(label + '尚未收到回执，正在重新同步', 'warning')
        refresh()
      }, /^(Install|Rollback)/.test(action) ? 180000 : 45000)
      const tx = { action, payload, resolve, timer }
      request = tx
      invoke('send_command', { action, payload }).catch(err => {
        if (request !== tx) return
        finish(false)
        notify(label + '失败，' + err, 'error')
        refresh()
      })
    })
  }

  function receipt(type: string, p: Record<string, any>) {
    if (!request) return
    const { action, payload } = request
    const [event, label, key] = commands[action]
    if (type === 'Error') {
      if (p.action && !['IPC', action].includes(p.action)) return
    } else {
      if (type !== event) return
      if (key && key !== (p.switch_name === 'touchpad' ? 'touchpad_disabled' : p.switch_name)) return
      if (type === 'TuningResult' && p.config && differences(payload.config, p.config).length) return
      if (p.success !== false && payload.mode !== undefined && p.mode !== payload.mode) return
      if (type === 'ModeChanged' && p.source && p.source !== '桌面控制台面板') return
    }
    const ok = type !== 'Error' && p.success !== false
    finish(ok)
    if (!ok) return
    if (action === 'SetCustomTuning') return
    const important = /^(Install|Rollback|SwitchGpu|SetDgpu)/.test(action)
    const detail = important && p.message ? p.message : label + '完成'
    notify(detail, 'success', important || action === 'GetStatus')
  }

  function submittedTuning(): CustomTuningConfig | undefined {
    return request?.action === 'SetCustomTuning' ? request.payload.config : undefined
  }

  return { online, synced, pending, pendingLabel, busy, notice, history, notify, disconnect, refresh, command, receipt, submittedTuning }
}
