// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

import { ref, watch } from 'vue'
import type { Automation } from '../types'

const key = 'rmechrevo_rules'

function powerMode(value: unknown): number {
  return typeof value === 'number' && Number.isInteger(value) && value >= 0 && value <= 3 ? value : -1
}

export function useAutomation(report: (message: string) => void) {
  const rules = ref<Automation>({ plugged: -1, unplugged: -1 })
  try {
    const saved = JSON.parse(localStorage.getItem(key) || 'null')
    rules.value = { plugged: powerMode(saved?.plugged), unplugged: powerMode(saved?.unplugged) }
  } catch { report('自动切换规则读取失败') }

  let lastSource: keyof Automation | null = null
  let temporary = false
  let session = 0
  let applying = false
  let retryAt = 0

  watch(rules, (value, previous) => {
    retryAt = 0
    const { plugged, unplugged } = value
    if (lastSource && (value[lastSource] !== previous[lastSource] || (plugged < 0 && unplugged < 0))) lastSource = null
    try { localStorage.setItem(key, JSON.stringify({ plugged, unplugged })) }
    catch { report('自动切换规则保存失败') }
  })

  function resetAutomation() {
    session++
    temporary = applying = false
    retryAt = 0
    lastSource = null
  }

  async function evaluate(ac: boolean | null, mode: number, blocked: () => boolean, apply: (mode: number | null) => Promise<boolean>) {
    if (ac === null || mode < 0 || applying || blocked() || Date.now() < retryAt) return
    const source = ac ? 'plugged' : 'unplugged'
    if (source === lastSource) return
    const current = rules.value
    const selected = powerMode(current[source])
    const restore = temporary && current.plugged < 0 && current.unplugged < 0
    if (restore || (selected >= 0 && selected !== mode)) {
      const epoch = session
      lastSource = null
      applying = true
      try {
        const ok = await apply(restore ? null : selected)
        if (epoch !== session) return
        if (!ok) {
          if (current === rules.value) retryAt = Date.now() + 3000
          return
        }
        temporary = !restore
      } catch (err) {
        if (epoch !== session || current !== rules.value) return
        retryAt = Date.now() + 3000
        report('自动切换失败，' + err)
        return
      } finally { if (epoch === session) applying = false }
      if (current !== rules.value) return
    }
    retryAt = 0
    lastSource = source
  }
  return { rules, evaluate, resetAutomation }
}
