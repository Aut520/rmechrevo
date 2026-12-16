<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { Check, LoaderCircle, Monitor, Power, PanelBottom, RefreshCw, Trash2 } from 'lucide-vue-next'
import { modes } from '../constants'
import type { Automation } from '../types'
const rules = defineModel<Automation>({ required: true })
type StartupMode = 'off' | 'window' | 'tray'
const startup = ref<StartupMode | null>(null)
const loading = ref(true)
const saving = ref<StartupMode | null>(null)
const startupError = ref('')
const startupNotice = ref('')
const name = ref('')
const mode = ref(1)
const sources = [{ key: 'plugged', label: '接通电源' }, { key: 'unplugged', label: '使用电池' }] as const
const startupOptions = [
  { value: 'off', label: '关闭', icon: Power },
  { value: 'window', label: '打开窗口', icon: Monitor },
  { value: 'tray', label: '仅托盘', icon: PanelBottom }
] as const
async function loadStartup() {
  loading.value = true
  try {
    startup.value = await invoke<StartupMode>('startup_state')
    startupError.value = ''
  } catch (e) { startupError.value = String(e) }
  finally { loading.value = false }
}
onMounted(loadStartup)
async function start(requested: StartupMode) {
  if (loading.value || saving.value !== null || requested === startup.value) return
  saving.value = requested
  startupNotice.value = ''
  try {
    const actual = await invoke<StartupMode>('configure_startup', { mode: requested })
    startup.value = actual
    startupNotice.value = actual === 'off' ? '已关闭登录启动' : actual === 'tray' ? '已保存，下次登录时仅显示托盘' : '已保存，下次登录时打开窗口'
    startupError.value = ''
  } catch (e) {
    startupError.value = String(e)
  } finally { saving.value = null }
}
function add() {
  const exe = name.value.trim()
  if (!exe || exe.includes('/')) return
  const programs = rules.value.programs.filter(p => p.name !== exe)
  rules.value = { ...rules.value, programs: [...programs, { name: exe, mode: mode.value }] }
  name.value = ''
}
</script>
<template>
  <div class="automation">
    <section class="startup-section" :aria-busy="loading || saving !== null">
      <div class="startup-heading"><strong>登录时启动</strong><LoaderCircle v-if="loading || saving !== null" :size="15" class="spinning" /></div>
      <p class="muted">进入桌面后自动运行控制中心。</p>
      <div class="startup-options" role="group" aria-label="登录时启动">
        <button v-for="option in startupOptions" :key="option.value" :data-startup="option.value"
          :class="{ selected: startup === option.value, pending: saving === option.value }"
          :aria-pressed="startup === option.value" :disabled="loading || saving !== null || startup === null" @click="start(option.value)">
          <component :is="option.icon" :size="17" /><span>{{ option.label }}</span><Check v-if="startup === option.value" class="startup-check" :size="12" />
        </button>
      </div>
      <p class="startup-feedback muted" role="status" aria-live="polite">{{ saving !== null ? '正在保存…' : startupNotice || (loading ? '正在读取启动设置…' : '仅托盘启动时，点击托盘图标即可打开窗口。') }}</p>
      <div v-if="startupError" class="startup-error"><p class="status-err" role="alert">{{ startupError }}</p><button class="text-btn" :disabled="loading || saving !== null" @click="loadStartup"><RefreshCw :size="13" />重试</button></div>
    </section>
    <strong>自动切换性能模式</strong>
    <label v-for="source in sources" :key="source.key">{{ source.label }}
      <select class="glass-input" :value="rules[source.key]" @change="rules = {...rules, [source.key]: +($event.target as HTMLSelectElement).value}">
        <option :value="-1">保持当前</option>
        <option v-for="m in modes" :key="m.id" :value="m.id">{{ m.name }}</option>
      </select>
    </label>
    <strong>按应用切换</strong>
    <p class="muted">控制中心运行时生效，含托盘。按可执行文件名匹配，列表靠前的应用优先。退出后恢复电源规则或之前的模式。</p>
    <div v-for="rule in rules.programs" :key="rule.name" class="row">
      <span>{{ rule.name }}</span>{{ modes[rule.mode]?.name }}
      <button :title="'移除 ' + rule.name" @click="rules = {...rules, programs: rules.programs.filter(p => p.name !== rule.name)}"><Trash2 :size="16" /></button>
    </div>
    <div class="row">
      <input v-model="name" class="glass-input" placeholder="文件名，如 blender" aria-label="可执行文件名" @keyup.enter="add" />
      <select v-model="mode" class="glass-input" aria-label="应用性能模式"><option v-for="m in modes" :key="m.id" :value="m.id">{{ m.name }}</option></select>
      <button class="btn btn-secondary" :disabled="!name.trim() || name.includes('/')" @click="add">保存</button>
    </div>
  </div>
</template>
<style scoped>
.automation { display: grid; gap: 14px; font-size: 13px; }
.automation > strong { margin-top: 10px; border-top: 1px solid var(--glass-border); padding-top: 16px; }
.startup-section { display: grid; gap: 10px; }
.startup-heading { display: flex; align-items: center; justify-content: space-between; }
.startup-options { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 8px; }
.startup-options button { position: relative; display: grid; justify-items: center; gap: 7px; padding: 14px 4px; border: 1px solid var(--glass-border); border-radius: 10px; color: var(--text-secondary); background: var(--glass-sub-bg); font-size: 12px; }
.startup-options button:hover:enabled { border-color: var(--accent-border); color: var(--text-primary); }
.startup-options button.selected { border-color: var(--accent-border); background: var(--accent-soft); color: var(--accent); }
.startup-options button.selected:disabled { opacity: 1; }
.startup-options button.pending { border-style: dashed; opacity: 1; }
.startup-check { position: absolute; top: 6px; right: 6px; }
.startup-feedback { min-height: 34px; line-height: 1.6; }
.startup-error { display: grid; justify-items: start; gap: 8px; overflow-wrap: anywhere; }
label, .row { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
.row span { overflow-wrap: anywhere; flex: 1; }
label select { width: 55%; }
.row input { min-width: 0; }
.row select { width: 108px; flex: none; }
</style>
