<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { computed } from 'vue'
import { RefreshCw, Copy, Download, Laptop, CircuitBoard } from 'lucide-vue-next'
import type { DriverStatus } from '../types'
import type { Action } from '../composables/useCommands'
const props = defineProps<{ driverStatus: DriverStatus; warnings: string[]; busy: boolean; pending: Action | null; synced: boolean }>()
const emit = defineEmits<{
  'refresh-status': []
  'confirm-action': [title: string, detail: string, action: Action]
  notice: [message: string, level: 'success' | 'error']
}>()
const specs = computed(() => {
  const hw = props.driverStatus.hardware_info
  return [ ['机型', hw.product_name], ['主板', hw.board_name], ['BIOS / EC', hw.bios_version + ' · ' + hw.ec_version],
    ['内核', hw.kernel_version], ['处理器', hw.cpu_model], ['独立显卡', hw.gpu_model] ]
})
const summary = computed(() => {
  if (!props.synced) return '等待守护服务同步系统状态'
  const d = props.driverStatus
  if (props.warnings.length) return '部分设备尚未同步'
  if (!d.ready) return '驱动待检查'
  return d.uniwill_loaded && d.hotkey_ready ? '硬件通道已就绪' : '核心通道就绪，部分功能受限'
})
async function copy() {
  const text = specs.value.map(([name, value]) => name + '  ' + value).join('\n')
  try {
    if (navigator.clipboard) await navigator.clipboard.writeText(text)
    else throw Error()
    emit('notice', '设备信息已复制', 'success')
  } catch {
    const field = document.createElement('textarea')
    field.value = text
    document.body.appendChild(field)
    field.select()
    const copied = document.execCommand('copy')
    field.remove()
    if (copied) emit('notice', '设备信息已复制', 'success')
    else emit('notice', '剪贴板不可用，请选择设备信息手动复制', 'error')
  }
}
</script>

<template>
  <div class="bento-page system-page">
    <div class="headline">
      <strong>{{ summary }}</strong>
      <button class="text-btn" :disabled="busy" @click="emit('refresh-status')"><RefreshCw :size="14" :class="{ spinning: pending === 'GetStatus' }" />刷新</button>
    </div>
    <div class="system-grid">
      <section class="glass-card">
        <div class="card-head"><strong><Laptop :size="18" />设备信息</strong><button class="text-btn" :disabled="!synced" @click="copy"><Copy :size="14" />复制</button></div>
        <div class="spec-grid copyable">
          <div v-for="[key,value] in specs" :key="key"><span class="muted">{{ key }}</span><strong>{{ value || '—' }}</strong></div>
        </div>
      </section>
      <section class="glass-card">
        <div class="card-head"><strong><CircuitBoard :size="18" />驱动通道</strong>
          <span :class="driverStatus.ready ? 'status-ok' : 'status-warn'">{{ !synced ? '待同步' : driverStatus.ready ? '就绪' : '待检查' }}</span>
        </div>
        <div class="line">acpi_call<strong>{{ driverStatus.acpi_call_loaded ? '已加载' : driverStatus.acpi_call_installed ? '已安装 · 未加载' : '未检测到' }}</strong></div>
        <div class="line">Uniwill<strong>{{ driverStatus.uniwill_loaded ? '已加载' : '未加载' }}</strong></div>
        <div class="line">物理热键<strong class="copyable">{{ driverStatus.hotkey_ready ? driverStatus.hotkey_device || '就绪' : '未检测到' }}</strong></div>
        <p v-if="synced && warnings.length" class="status-warn sync-details">{{ warnings.join('；') }}</p>
        <details v-if="synced"><summary>检测详情</summary><p class="copyable">{{ driverStatus.message }} {{ driverStatus.hotkey_name }}</p></details>
        <div class="btn-row">
          <button class="btn btn-sm" :class="driverStatus.ready ? 'btn-secondary' : 'btn-primary'" :disabled="busy" @click="emit('confirm-action','加载驱动','安装并加载 acpi_call 模块。','InstallDrivers')"><Download :size="14" />{{ pending === 'InstallDrivers' ? '正在加载…' : '加载驱动' }}</button>
        </div>
      </section>
    </div>
  </div>
</template>

<style scoped>
.headline, .line { display: flex; align-items: center; justify-content: space-between; gap: 10px; }
.headline { padding: 10px var(--pad); background: var(--glass-bar-bg); border-radius: 12px; font-size: 13px; }
.system-grid { display: grid; align-items: stretch; gap: var(--gap); grid-template-columns: repeat(2, minmax(0, 1fr)); }
.system-grid section { display: flex; flex-direction: column; font-size: 13px; }
.spec-grid { flex: 1; display: grid; grid-template-columns: repeat(2, minmax(0,1fr)); gap: 20px 16px; align-content: start; }
.spec-grid strong { display: block; margin-top: 4px; }
.line { border-top: 1px solid var(--glass-divider); min-height: 42px; color: var(--text-secondary); }
.line strong { text-align: right; color: var(--text-primary); }
.btn-row { margin-top: auto; padding-top: 10px; justify-content: flex-end; }
.sync-details { overflow-wrap: anywhere; font-size: 12px; margin-top: 8px; }
summary { cursor: pointer; color: var(--accent); font-size: 12px; }
details { padding-top: 8px; }
details p { margin-top: 6px; color: var(--text-secondary); font-size: 12px; }
@container (max-width: 670px) { .system-grid { grid-template-columns: 1fr; } }
@media (max-height: 680px) { .line { min-height: 27px; } .card-head { margin-bottom: 6px; } .btn-row { padding-top: 6px; } details { padding-top: 4px; } .headline { padding-block: 6px; } }
</style>
