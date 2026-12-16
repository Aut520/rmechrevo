<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { computed } from 'vue'
import { RefreshCw, Copy, Download, ShieldCheck, Undo2, Laptop, CircuitBoard, Moon, Power } from 'lucide-vue-next'
import type { DriverStatus, HibernateStatus, AcpiPatchStatus } from '../types'
import type { Action } from '../composables/useCommands'
const props = defineProps<{ driverStatus: DriverStatus; hibernateStatus: HibernateStatus; acpiPatchStatus: AcpiPatchStatus; busy: boolean; pending: Action | null; synced: boolean }>()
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
const problems = computed(() => {
  const h = props.hibernateStatus
  const checks = [
    [h.kernel_resume_configured, '缺少 resume 参数'], [h.swap_uuid || h.swap_device, '未找到物理交换设备'],
    [h.swap_sufficient, '交换空间不足'], [!h.zram_priority_conflict, 'zram 优先级冲突'],
    [h.dracut_resume_module, '引导映像缺少 resume 模块'], [h.nvidia_preserve_vram, '未开启 NVIDIA 显存保留'],
    [h.nvidia_tmp_on_disk, '显存目录未落盘'], [h.nvidia_services_ready, '休眠服务未启用']
  ]
  return checks.filter(([ok]) => !ok).map(([, msg]) => msg).join('、')
})
const sleep = computed(() => {
  const s = props.acpiPatchStatus
  if (s.hook_missing || s.message?.includes('缺少引导挂钩')) return '缺少引导挂钩'
  if (!s.dsdt_applied) return '未部署'
  if (!s.active_in_kernel) return '待重启'
  if ((s.ssdt_sound_needed && !s.ssdt_sound_applied) || (s.ssdt_d3cold_needed && !s.ssdt_d3cold_applied)) return '部分补丁待部署'
  return '生效中'
})
const summary = computed(() => {
  if (!props.synced) return '等待守护服务同步系统状态'
  const issues = []
  if (!props.driverStatus.ready) issues.push('驱动待检查')
  if (!props.hibernateStatus.all_healthy) issues.push('休眠待检查')
  if (sleep.value !== '生效中') issues.push('睡眠补丁' + sleep.value)
  return issues.join(' · ') || '驱动、睡眠与休眠配置均已就绪'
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
        <details v-if="synced"><summary>检测详情</summary><p class="copyable">{{ driverStatus.message }} {{ driverStatus.hotkey_name }}</p></details>
        <div class="btn-row">
          <button class="btn btn-sm" :class="driverStatus.ready ? 'btn-secondary' : 'btn-primary'" :disabled="busy" @click="emit('confirm-action','加载驱动','安装并加载 acpi_call 模块。','InstallDrivers')"><Download :size="14" />{{ pending === 'InstallDrivers' ? '正在加载…' : '加载驱动' }}</button>
        </div>
      </section>
      <section class="glass-card">
        <div class="card-head"><strong><Power :size="17" />S4 休眠防黑屏</strong><span :class="hibernateStatus.all_healthy ? 'status-ok' : 'status-warn'">{{ !synced ? '待同步' : hibernateStatus.all_healthy ? '就绪' : '待检查' }}</span></div>
        <p v-if="synced && !hibernateStatus.all_healthy" class="issue status-warn">{{ problems || hibernateStatus.summary }}</p>
        <div class="line">物理 SWAP / 内存<strong>{{ hibernateStatus.swap_size_gb }} / {{ hibernateStatus.ram_size_gb }} GB</strong></div>
        <div class="line">引导恢复参数<strong>{{ hibernateStatus.kernel_resume_configured ? '已配置' : '未配置' }}</strong></div>
        <div class="line">NVIDIA 显存保留<strong>{{ hibernateStatus.nvidia_preserve_vram ? '已开启' : '未开启' }}</strong></div>
        <details><summary>检测详情</summary><p class="copyable">{{ hibernateStatus.summary }}</p>
          <p class="copyable">{{ hibernateStatus.swap_device }} · {{ hibernateStatus.kernel_resume_param }}</p>
          <p>显存落盘 {{ hibernateStatus.nvidia_tmp_on_disk ? '已配置' : '未配置' }} · 休眠服务 {{ hibernateStatus.nvidia_services_ready ? '已启用' : '未启用' }} · resume 模块 {{ hibernateStatus.dracut_resume_module ? '已注入' : '未注入' }}</p>
        </details>
        <div class="btn-row">
          <button class="btn btn-danger btn-sm" :disabled="busy" @click="emit('confirm-action','回滚休眠配置','移除已部署的休眠引导配置与 dracut 模块。','RollbackHibernateFix')"><Undo2 :size="14" />{{ pending === 'RollbackHibernateFix' ? '回滚中…' : '回滚' }}</button>
          <button class="btn btn-sm" :class="hibernateStatus.all_healthy ? 'btn-secondary' : 'btn-primary'" :disabled="busy" @click="emit('confirm-action','加固 S4 休眠链路','配置 GRUB resume、NVIDIA 显存落盘并重建引导映像。','InstallHibernateFix')"><ShieldCheck :size="14" />{{ pending === 'InstallHibernateFix' ? '正在加固…' : '一键加固' }}</button>
        </div>
      </section>
      <section class="glass-card">
        <div class="card-head"><strong><Moon :size="17" />S3 睡眠防护</strong><span :class="sleep === '生效中' ? 'status-ok' : 'status-warn'">{{ synced ? sleep : '待同步' }}</span></div>
        <div class="line">DSDT · PEHP=0<strong>{{ acpiPatchStatus.active_in_kernel ? '生效中' : sleep }}</strong></div>
        <div class="line">SSDT · 声卡<strong>{{ acpiPatchStatus.ssdt_sound_needed ? (acpiPatchStatus.ssdt_sound_applied ? '已部署' : '未部署') : '无需部署' }}</strong></div>
        <div class="line">SSDT · D3cold<strong>{{ acpiPatchStatus.ssdt_d3cold_needed ? (acpiPatchStatus.ssdt_d3cold_applied ? '已部署' : '未部署') : '无需部署' }}</strong></div>
        <details><summary>检测详情</summary><p class="copyable">{{ acpiPatchStatus.message }}</p></details>
        <div class="btn-row">
          <button class="btn btn-danger btn-sm" :disabled="busy || !acpiPatchStatus.dsdt_applied" @click="emit('confirm-action','回滚 ACPI 补丁','移除已部署的 DSDT 与 SSDT 补丁，重启生效。','RollbackAcpiPatches')"><Undo2 :size="14" />{{ pending === 'RollbackAcpiPatches' ? '回滚中…' : '回滚' }}</button>
          <button class="btn btn-sm" :class="sleep === '生效中' ? 'btn-secondary' : 'btn-primary'" :disabled="busy" @click="emit('confirm-action','部署 ACPI 补丁','注入 DSDT PEHP=0 并重建内核引导映像，重启生效。','InstallAcpiPatches')"><ShieldCheck :size="14" />{{ pending === 'InstallAcpiPatches' ? '正在部署…' : '部署 / 更新' }}</button>
        </div>
      </section>
    </div>
  </div>
</template>

<style scoped>
.headline, .line { display: flex; align-items: center; justify-content: space-between; gap: 10px; }
.headline { padding: 10px var(--pad); background: var(--glass-bar-bg); border-radius: 12px; font-size: 13px; }
.system-grid { flex: 1; display: grid; gap: var(--gap); grid-template-columns: repeat(2, minmax(0, 1fr)); }
.system-grid section { display: flex; flex-direction: column; font-size: 13px; }
.spec-grid { flex: 1; display: grid; grid-template-columns: repeat(2, minmax(0,1fr)); gap: 12px 16px; }
.spec-grid strong { display: block; margin-top: 4px; }
.line { border-top: 1px solid var(--glass-divider); min-height: 33px; color: var(--text-secondary); }
.line strong { text-align: right; color: var(--text-primary); }
.issue { margin-bottom: 8px; font-size: 12px; }
.btn-row { margin-top: auto; padding-top: 10px; justify-content: flex-end; }
.btn-row .btn-danger { margin-right: auto; }
summary { cursor: pointer; color: var(--accent); font-size: 12px; }
details { padding-top: 8px; }
details p { margin-top: 6px; color: var(--text-secondary); font-size: 12px; }
@container (max-width: 670px) { .system-grid { grid-template-columns: 1fr; } }
@media (max-height: 680px) { .line { min-height: 27px; } .card-head { margin-bottom: 6px; } .btn-row { padding-top: 6px; } details { padding-top: 4px; } .headline { padding-block: 6px; } }
</style>
