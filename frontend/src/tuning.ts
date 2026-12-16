// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

import type { CustomTuningConfig } from './types'
import { defaultTuningConfig } from './constants'

export const tuningKeys = [...Object.keys(defaultTuningConfig()), 'fan_left_curve', 'fan_right_curve'] as (keyof CustomTuningConfig)[]

export function cloneConfig(config: CustomTuningConfig): CustomTuningConfig {
  return JSON.parse(JSON.stringify(config))
}

export function differences(a: CustomTuningConfig, b: CustomTuningConfig) {
  return tuningKeys.filter(key => JSON.stringify(a[key]) !== JSON.stringify(b[key]))
}

export function automaticCurve(duty: number) {
  return [30, 35, 40, 50, 55, 60, 70, 80, 90, 100].map(factor => Math.max(30, Math.round(duty * 2 * factor / 100)))
}

export function validateTuning(t: CustomTuningConfig, unlocked: boolean): string {
  const max = unlocked ? 140 : 120
  if (Object.keys(defaultTuningConfig()).some(key => !Number.isInteger(t[key as keyof CustomTuningConfig]))) return '请输入完整的整数参数'
  if (t.cpu_pl1 < 35 || t.cpu_pl1 > max) return '持续功耗范围为 35 至 ' + max + ' W'
  if (t.cpu_pl2 < t.cpu_pl1 || t.cpu_pl2 > 140) return '短时功耗应在持续功耗与 140 W 之间'
  if (t.cpu_pl4 < t.cpu_pl2 || t.cpu_pl4 > 215) return '峰值功耗应在短时功耗与 215 W 之间'
  if (t.gpu_dynamic_boost < 0 || t.gpu_dynamic_boost > 25) return 'Dynamic Boost 范围为 0 至 25 W'
  if (Math.abs(t.gpu_core_offset) > 500) return '核心偏移范围为 −500 至 500 MHz'
  if (t.gpu_mem_offset < -1000 || t.gpu_mem_offset > 1500) return '显存偏移范围为 −1000 至 1500 MHz'
  for (const side of ['left', 'right'] as const) {
    const limit = side === 'left' ? t.fan_left_duty : t.fan_right_duty
    const steps = side === 'left' ? t.fan_left_curve : t.fan_right_curve
    if (limit < 20 || limit > 100) return '风扇上限应在 20% 至 100% 之间'
    if (steps && (steps.length !== 10 || steps[9] !== limit * 2 || steps.some((n, i) => !Number.isInteger(n) || n < 30 || n < steps[i - 1]))) {
      return '风扇各阶应从至少 15% 逐级递增，最高阶与上限一致'
    }
  }
  return ''
}
