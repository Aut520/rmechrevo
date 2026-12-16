<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { ref, onMounted, onBeforeUnmount, nextTick } from 'vue'
defineProps<{ label: string }>()
defineEmits<{ close: [] }>()
const frame = ref<HTMLElement>()
const previous = document.activeElement as HTMLElement | null
const selector = 'button:enabled, input:enabled, select:enabled, summary, [tabindex="0"]'
function focusable() {
  return Array.from(frame.value?.querySelectorAll<HTMLElement>(selector) || []).filter(el => el.getClientRects().length > 0)
}
function tab(event: KeyboardEvent) {
  const nodes = focusable()
  const first = nodes[0]
  const last = nodes.at(-1)
  if (!first || !last) return
  if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus() }
  if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus() }
}
onMounted(() => {
  document.querySelector('.app-container')?.setAttribute('inert', '')
  focusable()[0]?.focus({ preventScroll: true })
})
onBeforeUnmount(() => {
  document.querySelector('.app-container')?.removeAttribute('inert')
  nextTick(() => previous?.focus({ preventScroll: true }))
})
</script>

<template>
  <div ref="frame" role="dialog" aria-modal="true" :aria-label="label" class="modal-frame" @click.self="$emit('close')" @keydown.esc.stop.prevent="$emit('close')" @keydown.tab="tab">
    <slot />
  </div>
</template>

<style scoped>
.modal-frame { position: fixed; inset: 0; z-index: 220; display: flex; justify-content: center; align-items: center; background: rgba(7, 9, 20, .48); backdrop-filter: blur(5px); animation: fade-in .16s ease; }
</style>
