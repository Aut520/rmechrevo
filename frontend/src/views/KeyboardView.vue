<!-- Author: Aut520 <aut@autkc.com> | https://github.com/Aut520/rmechrevo | GPL-3.0 -->
<script setup lang="ts">
import { computed, ref } from 'vue'
import { Check, Keyboard, Sun, Palette, Star, Sparkles } from 'lucide-vue-next'
import { colors, breathingColors } from '../constants'
import type { RgbState, ColorItem } from '../types'
const props = defineProps<{ rgb: RgbState; fnLock: boolean; busy: boolean }>()
const emit = defineEmits<{
  'set-rgb-power': [enabled: boolean]
  'set-rgb-brightness': [percent: number]
  'select-rgb-effect': [effect: number]
  'select-rgb-color': [value: ColorItem['value']]
  'toggle-fn-lock': []
}>()
const rows = [
  'Esc F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 F11 F12 Ins Del',
  '~ 1 2 3 4 5 6 7 8 9 0 - = Backspace',
  'Tab Q W E R T Y U I O P [ ] ＼',
  'Caps A S D F G H J K L ； ’ Enter',
  'Shift Z X C V B N M , . / Shift ↑ End',
  'Ctrl Fn Win Alt Space Alt Ctrl ← ↓ →'
].map(row => row.split(' '))
const numpad = 'PrtSc Home PgUp PgDn Num / * - 7 8 9 + 4 5 6 1 2 3 Enter 0 .'.split(' ')
const weights: Record<string, number> = { Backspace: 2, Tab: 1.5, Caps: 1.75, Shift: 1.6, Enter: 2.2, Space: 6, Ctrl: 1.2 }
const isLit = computed(() => props.rgb.enabled && props.rgb.brightness > 0)
const rainbow = computed(() => props.rgb.effect_mode === 1)
const breathing = computed(() => props.rgb.effect_mode === 2)
const palette = computed(() => breathing.value ? breathingColors : colors)
const effective = computed(() => {
  const { r, g, b } = props.rgb
  const raw = [r, g, b]
  if (!breathing.value) return raw
  const distance = (color: ColorItem) => color.value.reduce((sum, n, i) => sum + (n - raw[i]) ** 2, 0)
  return breathingColors.reduce((best, c) => distance(c) < distance(best) ? c : best).value
})
const hex = computed(() => '#' + effective.value.map(n => n.toString(16).padStart(2, '0')).join(''))
const effects = ['常亮', '彩虹', '呼吸']
const favorites = ref<string[]>([])
const error = ref('')
const storageKey = 'rmechrevo_favorites'
try {
  favorites.value = JSON.parse(localStorage.getItem(storageKey) || '[]').filter((c: string) => /^#[a-f0-9]{6}$/.test(c)).slice(0, 6)
} catch { error.value = '读取收藏颜色失败' }
function favorite() {
  const color = hex.value
  const next = favorites.value.includes(color) ? favorites.value.filter(c => c !== color) : [color, ...favorites.value].slice(0, 6)
  try {
    localStorage.setItem(storageKey, JSON.stringify(next))
    favorites.value = next
    error.value = ''
  } catch { error.value = '无法保存收藏颜色' }
}
function chooseColor(event: Event) {
  const input = event.target as HTMLInputElement
  select(input.value)
  input.value = hex.value
}
function select(color: string) {
  error.value = ''
  const n = parseInt(color.slice(1), 16)
  if (n === 0) {
    error.value = '硬件将纯黑映射为白色，请用总开关关闭背光'
    return
  }
  emit('select-rgb-color', [n >> 16, (n >> 8) & 255, n & 255])
}
</script>

<template>
  <div class="bento-page keyboard-page">
    <section class="glass-card preview">
      <div class="card-head">
        <strong><Keyboard :size="19" />键盘背光</strong>
        <div class="tools"><span class="muted">{{ isLit ? '单区 · ' + effects[rgb.effect_mode] + ' · ' + rgb.brightness + '%' : '已关闭' }}</span>
          <button role="switch" :aria-checked="isLit" aria-label="键盘背光总开关" class="ios-toggle" :class="{ on: isLit }" :disabled="busy" @click="emit('set-rgb-power', !isLit)"><i /></button>
        </div>
      </div>
      <div aria-hidden="true" class="keyboard-visual" :class="{ rainbow, breathing: breathing && isLit, off: !isLit }"
        :style="{ '--key': hex, '--brightness': isLit ? rgb.brightness / 100 : 0 }">
        <div class="alpha">
          <div v-for="(row, i) in rows" :key="i" class="key-row">
            <i v-for="(key,j) in row" :key="j" :style="{ flex: weights[key] || 1 }">{{ key === 'Space' ? '' : key }}</i>
          </div>
        </div>
        <div class="numpad"><i v-for="(key, i) in numpad" :key="i" :class="{ tall: key === '+' || key === 'Enter', wide: key === '0' }">{{ key }}</i></div>
      </div>
    </section>
    <section class="glass-card controls">
      <div class="card-head"><strong><Sparkles :size="17" />灯光效果</strong></div>
      <div class="capsule-group">
        <button v-for="(name, i) in effects" :key="i" class="capsule-btn" :class="{active: rgb.effect_mode === i}" :aria-pressed="rgb.effect_mode === i" :disabled="busy || !isLit" @click="emit('select-rgb-effect', i)">{{ name }}</button>
      </div>
      <div class="card-head brightness"><strong><Sun :size="17" />亮度</strong></div>
      <div class="capsule-group">
        <button v-for="n in [25,50,75,100]" :key="n" class="capsule-btn" :class="{active: rgb.brightness === n}" :aria-pressed="rgb.brightness === n" :disabled="busy || !isLit" @click="emit('set-rgb-brightness',n)">{{ n }}%</button>
      </div>
    </section>
    <section class="glass-card color-panel">
      <div class="card-head"><strong><Palette :size="17" />背光颜色</strong>
        <span v-if="!rainbow" class="muted">{{ breathing ? '硬件支持四种呼吸色' : hex.toUpperCase() }}</span>
      </div>
      <div v-if="rainbow" class="rainbow-note"><div />彩虹模式自动循环切换颜色</div>
      <template v-else>
        <div class="swatches">
          <button v-for="c in palette" :key="c.name" :title="c.name" :aria-pressed="String(c.value) === String(effective)" :disabled="busy || !isLit" @click="emit('select-rgb-color',c.value)">
            <i :style="{background: c.hex}"><Check v-if="String(c.value) === String(effective)" :size="15" /></i><small>{{ c.name }}</small>
          </button>
        </div>
        <div v-if="!breathing" class="favorites">
          <label><input type="color" :value="hex" :disabled="busy || !isLit" @change="chooseColor" />自定义</label>
          <button :title="favorites.includes(hex) ? '取消收藏' : '收藏当前颜色，保留最近六种'" :aria-pressed="favorites.includes(hex)" @click="favorite"><Star :size="17" :fill="favorites.includes(hex) ? 'currentColor' : 'none'" /></button>
          <button v-for="c in favorites" :key="c" class="saved" :title="c" :disabled="busy || !isLit" :style="{background:c}" @click="select(c)" />
        </div>
        <small v-if="error" class="status-err">{{ error }}</small>
      </template>
    </section>
    <section class="glass-card fn-card"><strong>Fn 键翻转</strong><button role="switch" :aria-checked="fnLock" aria-label="Fn 键翻转" class="ios-toggle" :class="{on: fnLock}" :disabled="busy" @click="emit('toggle-fn-lock')"><i /></button></section>
  </div>
</template>

<style scoped>
.keyboard-page { display: grid; grid-template-columns: minmax(0, .95fr) minmax(0, 1.05fr); grid-template-rows: auto auto max-content; }
.preview, .fn-card { grid-column: 1/-1; }
.preview { display: flex; flex-direction: column; }
.tools, .fn-card, .favorites, .favorites label { display: flex; align-items: center; gap: 12px; }
.fn-card { justify-content: space-between; padding-block: 14px; }
.keyboard-visual {
  --light: color-mix(in srgb, var(--key) calc(var(--brightness) * 70%), transparent);
  background: #111421;
  border: 1px solid rgba(255,255,255,.16);
  border-radius: 15px;
  display: grid;
  grid-template-columns: minmax(0, 15fr) minmax(0, 4fr);
  gap: 12px;
  padding: 15px;
  flex: 1;
  min-height: clamp(195px, 31vh, 315px);
  color: #eef2ff;
  font: 600 clamp(9px,1vw,13px) var(--font-sans);
  box-shadow: inset 0 0 30px #0008;
}
.alpha, .numpad { display: grid; grid-template-rows: repeat(6,1fr); gap: 6px; }
.numpad { grid-template-columns: repeat(4,1fr); }
.tall { grid-row: span 2; }
.wide { grid-column: span 2; }
.key-row { display: flex; gap: 6px; }
.keyboard-visual i { min-width: 0; display: grid; place-items: center; border-radius: 5px; background: linear-gradient(#272938,#171827); border: 1px solid #ffffff24; font-style: normal; }
.keyboard-visual:not(.off) i { border-color: var(--light); box-shadow: 0 2px 7px var(--light), inset 0 -2px 3px #0008; text-shadow: 0 0 6px var(--key); }
.off i { color: #989aad; }
.rainbow:not(.off) { background: linear-gradient(110deg,#fa4670,#ffca50,#29dbad,#44bbf8,#af81f8,#fa4670); background-size: 220% 100%; animation: flow 5s ease-in-out infinite alternate; box-shadow: inset 0 0 0 500px rgba(8,12,22,calc(1 - var(--brightness)*.88)); }
.keyboard-visual.rainbow:not(.off) i { --light: transparent; text-shadow: none; }
.breathing { animation: breathe 2s ease-in-out infinite alternate; }
@keyframes flow { to { background-position: 100% 0; } }
@keyframes breathe { to { filter: brightness(.62); } }
.controls { display: flex; flex-direction: column; justify-content: center; }
.brightness { margin-top: var(--gap); }
.swatches { display: grid; gap: 8px; grid-template-columns: repeat(8,1fr); }
.swatches button { display: grid; justify-items: center; gap: 6px; }
.swatches i { width: 28px; height: 28px; border-radius: 50%; display: grid; place-items: center; color: #151727; }
.swatches button[aria-pressed=true] i { outline: 2px solid var(--text-primary); outline-offset: 3px; }
.favorites { border-top: 1px solid var(--glass-divider); margin-top: 16px; padding-top: 13px; font-size: 13px; gap: 9px; flex-wrap: wrap; }
.favorites input { width: 30px; height: 26px; background: transparent; cursor: pointer; }
.saved { width: 20px; height: 20px; border-radius: 50%; border: 1px solid var(--glass-border); }
.rainbow-note { color: var(--text-secondary); font-size: 13px; }
.rainbow-note div { height: 16px; background: linear-gradient(90deg,#fa4670,#ffca50,#29dbad,#44bbf8,#af81f8); margin: 28px 0 14px; border-radius: 10px; }
@container (max-width: 760px) {
  .keyboard-visual { padding: 9px; gap: 7px; font-size: 8px; }
  .key-row,.alpha,.numpad { gap: 4px; }
  .swatches { gap: 3px; }
  .swatches i { width: 23px; height: 23px; }
}
@container (max-width: 645px) { .keyboard-page { grid-template-columns: minmax(0,1fr); } .color-panel { min-height: 185px; } }
</style>
