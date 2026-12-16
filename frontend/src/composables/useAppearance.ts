// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

import { reactive, ref, watch } from 'vue'

export type BgMode = 'api' | 'url' | 'local' | 'gradient'
export type GlassTheme = 'dark' | 'light' | 'system'
export type AccentTheme = 'sakura' | 'cyan' | 'iris'
export type FontTheme = 'wenkai' | 'sans'

export interface AppearanceConfig {
  bgMode: BgMode
  apiUrl: string
  customUrl: string
  localDataUrl: string
  gradientStart: string
  gradientEnd: string
  theme: GlassTheme
  accent: AccentTheme
  font: FontTheme
  blur: number
  cardOpacity: number
  overlayOpacity: number
  adaptive: boolean
  density: 'regular' | 'compact'
}

export const DEFAULT_API_URL = 'https://t.alcy.cc/moez'

export const PRESET_GRADIENTS = [
  { name: '夜樱暮色', start: '#2b1b3d', end: '#0f172a' },
  { name: '深海青岚', start: '#0e3a4d', end: '#0b1120' },
  { name: '雾紫星尘', start: '#3b1d5e', end: '#13182b' },
  { name: '霞光暖暮', start: '#4c1d3d', end: '#181828' },
  { name: '极简深空', start: '#1e293b', end: '#090d16' }
]

const STORAGE_KEY = 'rmechrevo_appearance_v2'

const defaultConfig = (): AppearanceConfig => ({
  bgMode: 'api',
  apiUrl: DEFAULT_API_URL,
  customUrl: '',
  localDataUrl: '',
  gradientStart: '#2b1b3d',
  gradientEnd: '#0f172a',
  theme: 'dark',
  accent: 'sakura',
  font: 'sans',
  blur: 10,
  cardOpacity: 34,
  overlayOpacity: 16,
  adaptive: true,
  density: 'regular'
})

const state = reactive<AppearanceConfig>(defaultConfig())
const storageError = ref('')
const wallpaperError = ref('')
const systemLight = matchMedia('(prefers-color-scheme: light)')
let brightness = .5
let activeImage = ''
let apiSeed = Date.now()
let initialized = false

function buildApiImageUrl(base: string): string {
  const trimmed = (base || DEFAULT_API_URL).trim()
  const sep = trimmed.includes('?') ? '&' : '?'
  return `${trimmed}${sep}_t=${apiSeed}`
}

function measure(image: HTMLImageElement) {
  const canvas = document.createElement('canvas')
  canvas.width = canvas.height = 16
  const context = canvas.getContext('2d')
  if (!context) return .5
  try {
    context.drawImage(image, 0, 0, 16, 16)
    const pixels = context.getImageData(0, 0, 16, 16).data
    let total = 0
    for (let i = 0; i < pixels.length; i += 4) total += pixels[i] * .213 + pixels[i + 1] * .715 + pixels[i + 2] * .072
    return total / (256 * 255)
  } catch { return .5 }
}

function updateOverlay() {
  const root = document.documentElement
  const light = root.dataset.theme === 'light'
  const adjustment = state.adaptive && activeImage ? Math.max(0, (light ? 1 - brightness : brightness) - .4) * .42 : 0
  root.style.setProperty('--bg-overlay-alpha', String(Math.min(.75, state.overlayOpacity / 100 + adjustment)))
}

function loadWallpaper(source: string) {
  const root = document.documentElement
  if (source === activeImage && source) return
  activeImage = source
  brightness = .5
  wallpaperError.value = ''
  root.style.setProperty('--bg-image', 'none')
  if (!source) return
  const img = new Image()
  if (state.adaptive && /^https?:/i.test(source)) img.crossOrigin = 'anonymous'
  img.onload = () => {
    if (activeImage !== source) return
    brightness = measure(img)
    root.style.setProperty('--bg-image', 'url(' + JSON.stringify(source) + ')')
    updateOverlay()
  }
  img.onerror = () => {
    if (activeImage !== source) return
    if (img.hasAttribute('crossorigin')) {
      img.removeAttribute('crossorigin')
      img.src = source
      return
    }
    wallpaperError.value = '壁纸加载失败，已使用备用渐变'
  }
  img.src = source
}

export function applyAppearance() {
  const root = document.documentElement
  root.dataset.theme = state.theme === 'system' ? (systemLight.matches ? 'light' : 'dark') : state.theme
  root.dataset.density = state.density
  root.dataset.accent = state.accent
  root.dataset.font = state.font

  let source = ''
  if (state.bgMode === 'api') source = buildApiImageUrl(state.apiUrl)
  if (state.bgMode === 'url') source = state.customUrl.trim()
  if (state.bgMode === 'local') source = state.localDataUrl
  loadWallpaper(source)
  root.style.setProperty('--bg-fallback', `linear-gradient(135deg, ${state.gradientStart}, ${state.gradientEnd})`)
  root.style.setProperty('--glass-blur', `${state.blur}px`)
  root.style.setProperty('--glass-alpha', (state.cardOpacity / 100).toFixed(2))
  updateOverlay()
}

function saveAppearance() {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(state))
    storageError.value = ''
  } catch {
    storageError.value = '外观保存失败，图片可能过大。请选择更小的图片。'
  }
}

export function initAppearance() {
  if (initialized) return
  initialized = true
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (raw) {
      const saved = JSON.parse(raw)
      if (saved.blur === 16 && saved.cardOpacity === 50 && saved.overlayOpacity === 24) {
        Object.assign(saved, { blur: 10, cardOpacity: 34, overlayOpacity: 16 })
      }
      Object.assign(state, defaultConfig(), saved)
    }
  } catch {
    Object.assign(state, defaultConfig())
  }
  applyAppearance()
  systemLight.addEventListener('change', () => {
    if (state.theme === 'system') applyAppearance()
  })
  watch(state, () => {
    applyAppearance()
    saveAppearance()
  }, { deep: true })
}

export function refreshRandomWallpaper() {
  apiSeed = Date.now()
  if (state.bgMode !== 'api') {
    state.bgMode = 'api'
  } else {
    applyAppearance()
  }
}

export function resetAppearance() {
  apiSeed = Date.now()
  Object.assign(state, defaultConfig())
}

export async function setLocalWallpaperFile(file: File): Promise<void> {
  const dataUrl = await compressImageToDataUrl(file, 1920, 0.86)
  state.localDataUrl = dataUrl
  state.bgMode = 'local'
}

function compressImageToDataUrl(file: File, maxWidth: number, quality: number): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onerror = () => reject(new Error('读取本地图片失败'))
    reader.onload = () => {
      const img = new Image()
      img.onerror = () => reject(new Error('图片格式不支持'))
      img.onload = () => {
        const scale = Math.min(1, maxWidth / Math.max(img.width, img.height))
        const w = Math.round(img.width * scale)
        const h = Math.round(img.height * scale)
        const canvas = document.createElement('canvas')
        canvas.width = w
        canvas.height = h
        const ctx = canvas.getContext('2d')
        if (!ctx) {
          resolve(String(reader.result))
          return
        }
        ctx.drawImage(img, 0, 0, w, h)
        resolve(canvas.toDataURL('image/jpeg', quality))
      }
      img.src = String(reader.result)
    }
    reader.readAsDataURL(file)
  })
}

export function useAppearance() {
  initAppearance()
  return {
    appearance: state,
    storageError,
    wallpaperError,
    refreshRandomWallpaper,
    resetAppearance,
    setLocalWallpaperFile
  }
}
