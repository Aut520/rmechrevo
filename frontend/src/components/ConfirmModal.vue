<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import ModalFrame from './ModalFrame.vue'
import { AlertTriangle } from 'lucide-vue-next'
import type { ConfirmationInfo } from '../types'

defineProps<{
  confirmation: ConfirmationInfo
}>()

defineEmits<{
  (e: 'cancel'): void
  (e: 'confirm'): void
}>()

</script>

<template>
  <ModalFrame :label="confirmation.title" @close="$emit('cancel')">
    <div class="confirm-dialog">
      <div class="dialog-head">
        <div class="dialog-icon">
          <AlertTriangle :size="20" />
        </div>
        <h3>{{ confirmation.title }}</h3>
      </div>
      <p class="dialog-detail">{{ confirmation.detail }}</p>
      <div class="dialog-actions">
        <button class="btn btn-secondary" @click="$emit('cancel')">取消</button>
        <button class="btn" :class="confirmation.action.startsWith('Rollback') || confirmation.payload.power_on === false ? 'btn-danger' : 'btn-primary'" @click="$emit('confirm')">确定执行</button>
      </div>
    </div>
  </ModalFrame>
</template>

<style scoped>
.confirm-dialog {
  width: 100%;
  max-width: 440px;
  padding: 22px 24px;
  border-radius: var(--radius-xl);
  background: var(--glass-drawer-bg);
  backdrop-filter: blur(18px) saturate(145%);
  -webkit-backdrop-filter: blur(18px) saturate(145%);
  border: 1px solid var(--glass-border-hover);
  box-shadow: 0 20px 44px rgba(0, 0, 0, 0.35);
}

.dialog-head {
  display: flex;
  align-items: center;
  gap: 12px;
}

.dialog-icon {
  width: 38px;
  height: 38px;
  border-radius: 10px;
  background: rgba(251, 191, 36, 0.18);
  border: 1px solid rgba(251, 191, 36, 0.38);
  color: var(--color-warning);
  display: grid;
  place-items: center;
  flex-shrink: 0;
}

.dialog-head h3 {
  font-size: 15px;
  font-weight: 700;
}

.dialog-detail {
  margin-top: 12px;
  font-size: 12.5px;
  line-height: 1.65;
  color: var(--text-secondary);
}

.dialog-actions {
  margin-top: 20px;
  display: flex;
  justify-content: flex-end;
  gap: 10px;
}
</style>
