// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

import { ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import type { Automation } from '../types'

const key = 'rmechrevo_rules'
const defaults: Automation = { plugged: -1, unplugged: -1, programs: [] }

export function useAutomation(report: (message: string) => void) {
  const rules = ref<Automation>(defaults)
  try {
    const saved = JSON.parse(localStorage.getItem(key) || 'null')
    if (Array.isArray(saved?.programs)) rules.value = saved
  } catch { report('自动切换规则读取失败') }
  const program = ref('')
  let lastTrigger = ''
  let restoreMode = -1
  let checking = false
  let checkedAt = 0
  let applying = false
  let retryAt = 0
  watch(rules, value => {
    checkedAt = 0
    retryAt = 0
    lastTrigger = ''
    try { localStorage.setItem(key, JSON.stringify(value)) }
    catch { report('自动切换规则保存失败') }
  })

  async function evaluate(ac: boolean | null, mode: number, blocked: () => boolean, apply: (mode: number) => Promise<boolean>) {
    if (checking || applying || Date.now() < retryAt || blocked() || mode < 0) return
    const current = rules.value
    const { programs, plugged, unplugged } = current
    if (!programs.length && plugged < 0 && unplugged < 0 && !program.value) return
    let match = program.value
    if (!programs.length) match = ''
    else if (Date.now() - checkedAt > 3000) {
      checking = true
      checkedAt = Date.now()
      try {
        match = await invoke<string | null>('matching_program', { names: programs.map(p => p.name) }) || ''
      } catch (err) {
        report('自动切换检测失败，' + err)
        return
      } finally { checking = false }
    }
    if (current !== rules.value || blocked()) return
    const rule = programs.find(p => p.name === match)
    const source = ac === null ? 'unknown' : ac ? 'ac' : 'dc'
    const trigger = rule ? 'app:' + rule.name : source
    if (lastTrigger === trigger) return
    const nextRestoreMode = rule && !program.value ? mode : restoreMode
    let target = rule?.mode ?? (ac === null ? -1 : ac ? plugged : unplugged)
    if (!rule && program.value && target < 0) target = restoreMode
    if (Number.isInteger(target) && target >= 0 && target <= 3 && target !== mode) {
      applying = true
      try {
        if (!await apply(target)) {
          retryAt = Date.now() + 3000
          return
        }
      } catch (err) {
        retryAt = Date.now() + 3000
        report('自动切换失败，' + err)
        return
      } finally { applying = false }
      if (current !== rules.value) return
    }
    retryAt = 0
    restoreMode = nextRestoreMode
    lastTrigger = trigger
    program.value = rule?.name || ''
  }
  return { rules, program, evaluate }
}
