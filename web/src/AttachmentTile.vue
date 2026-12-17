<script setup lang="ts">
import { computed, ref, watch, onBeforeUnmount } from 'vue'
import UiIcon from './UiIcon.vue'

type Side = 'prompt' | 'answer'
const dragging = defineModel<Side | undefined>('dragging')
const props = defineProps<{ side: Side; both: boolean; label: string; src?: string; mime?: string | null; caption?: string; detail?: string; busy?: boolean }>()
const emit = defineEmits<{ open: []; remove: []; swap: [] }>()
const action = computed(() => props.both ? 'Поменять медиа местами'
  : props.side === 'prompt' ? 'Перенести медиа в ответ' : 'Перенести медиа в вопрос')
const target = computed(() => !props.busy && dragging.value && dragging.value !== props.side)
const over = defineModel<Side | undefined>('over')
let origin: {
  x: number; y: number; pointer: number; button: HTMLElement; block: HTMLElement
  destination: Element; frame?: number; latest: PointerEvent; listeners: AbortController
} | undefined
let suppressClick = false
function start(event: PointerEvent) {
  if (props.busy || event.button !== 0 || !event.isPrimary || dragging.value || origin) return
  suppressClick = false
  const button = event.currentTarget as HTMLElement
  const other = props.side === 'prompt' ? 'answer' : 'prompt'
  const destination = button.closest('.question-editor')?.querySelector(`[data-media-side="${other}"]`)
  if (!destination) return
  button.setPointerCapture(event.pointerId)
  const listeners = new AbortController()
  const options = { signal: listeners.signal }
  origin = { x: event.clientX, y: event.clientY, pointer: event.pointerId, button, block: button.parentElement!, destination, latest: event, listeners }
  window.addEventListener('blur', () => cancel(), options)
  document.addEventListener('visibilitychange', () => cancel(), options)
  window.addEventListener('keydown', e => { if (e.key === 'Escape') cancel() }, options)
}
function inside(event: PointerEvent, destination: Element) {
  const box = destination.getBoundingClientRect()
  return event.clientX >= box.left && event.clientX <= box.right
    && event.clientY >= box.top && event.clientY <= box.bottom
}
function move(event: PointerEvent) {
  if (!origin || event.pointerId !== origin.pointer) return
  if (!suppressClick) {
    if (Math.hypot(event.clientX - origin.x, event.clientY - origin.y) < 6) return
    dragging.value = props.side
    suppressClick = true
  }
  if (event.clientX === origin.latest.clientX && event.clientY === origin.latest.clientY) return
  origin.latest = event
  if (origin.frame !== undefined) return
  origin.frame = requestAnimationFrame(() => {
    if (!origin) return
    origin.frame = undefined
    const { block, destination, latest, x, y } = origin
    const next = inside(latest, destination) ? (props.side === 'prompt' ? 'answer' : 'prompt') : undefined
    if (over.value !== next) over.value = next
    block.style.transform = `translate(${latest.clientX - x}px,${latest.clientY - y}px)`
  })
}
function cancel(event?: PointerEvent) {
  if (!origin || (event && origin.pointer !== event.pointerId)) return
  const { frame, button, block, pointer } = origin
  origin.listeners.abort()
  origin = undefined
  if (frame !== undefined) cancelAnimationFrame(frame)
  if (button.hasPointerCapture(pointer)) button.releasePointerCapture(pointer)
  block.style.removeProperty('transform')
  dragging.value = undefined
  over.value = undefined
}
function finish(event: PointerEvent) {
  if (origin?.pointer !== event.pointerId) return
  // The final pointer position may arrive before the next paint.
  const swap = !props.busy && suppressClick && inside(event, origin.destination)
  cancel(event)
  if (swap) emit('swap')
}
watch([() => props.busy, () => props.src], () => cancel())
onBeforeUnmount(() => cancel())
const failed = ref(false)
watch([() => props.src, () => props.mime], () => { failed.value = false })
const kind = computed(() => props.mime?.startsWith('video/') ? 'Видео'
  : props.mime?.startsWith('audio/') ? 'Аудио' : 'Изображение')
const format = computed(() => props.mime === 'video/x-matroska' ? 'MKV' : props.mime === 'audio/mpeg' ? 'MP3' : props.mime?.split('/')[1]?.toUpperCase())
</script>

<template>
  <div class="attachment-line" :data-media-side="side" :class="{ target, over: target && over === side }">
    <span v-if="target" class="drop-hint">{{ both ? 'Поменять местами' : side === 'answer' ? 'Перенести в ответ' : 'Перенести в вопрос' }}</span>
    <div v-if="src" class="attachment-tile">
      <div class="attachment-drag" :class="{ moving: dragging === side, hovering: dragging === side && !!over }">
        <button type="button" class="attachment-settings"
          @pointerdown="start" @pointermove="move" @pointerup="finish" @lostpointercapture="cancel" @pointercancel="cancel"
          @dragstart.prevent :disabled="busy" :title="'Настроить: ' + label.toLowerCase()" :aria-label="'Настроить: ' + label.toLowerCase()" @click="(!suppressClick || !$event.detail) && emit('open')">
          <span class="attachment-thumb" aria-hidden="true">
            <img draggable="false" v-if="kind === 'Изображение' && !failed" :src="src" alt="" @error="failed = true">
            <video v-else-if="kind === 'Видео' && !failed" :src="src" muted playsinline preload="metadata" @error="failed = true" />
            <UiIcon v-else :name="kind === 'Аудио' ? 'mic' : kind === 'Видео' ? 'play' : 'grid'" />
          </span>
          <span class="attachment-meta"><strong>{{ caption ?? label }}<template v-if="!caption"> · 1</template></strong><small><template v-if="detail">{{ detail }}</template><template v-else>{{ kind }}<template v-if="format"> · {{ format }}</template></template></small></span>
          <UiIcon name="settings" />
        </button>
        <button type="button" class="attachment-swap" :disabled="busy" :title="action" :aria-label="action"
          @click="emit('swap')"><UiIcon name="swap"/></button>
      </div>
      <button type="button" class="attachment-remove" :disabled="busy" :title="'Удалить: ' + label.toLowerCase()"
        :aria-label="'Удалить: ' + label.toLowerCase()" @click="$emit('remove')"><UiIcon name="trash"/></button>
    </div>
    <button v-else type="button" class="attach-media" :disabled="busy" :aria-label="'Прикрепить: ' + label.toLowerCase()" @click="$emit('open')">+ Прикрепить медиа</button>
  </div>
</template>

<style scoped>
.attachment-tile { display:flex; align-items:center; width:100%; min-width:0; gap:4px; padding:4px; border:1px solid #35353d; border-radius:8px; background:#202029; }
.attachment-tile button { display:flex; align-items:center; justify-content:center; border:1px solid transparent; background:transparent; }
.attachment-tile .attachment-settings { flex:1; min-width:0; gap:10px; padding:2px 8px 2px 2px; text-align:left; }
.attachment-tile .attachment-swap,.attachment-tile .attachment-remove { flex:none; width:40px; height:40px; padding:0; color:var(--secondary); }
.attachment-drag button:not(:disabled):hover { background:transparent; border-color:transparent; }
.attachment-tile .attachment-remove:not(:disabled):hover { color:#ffb8b8; border-color:#72434b; background:#39262b; }
.attachment-thumb { width:70px; height:48px; flex:none; display:grid; place-items:center; background:#23263a; border-radius:5px; overflow:hidden; color:#b8c0ff; }
.attachment-thumb img,.attachment-thumb video { width:100%; height:100%; object-fit:contain; }
.attachment-meta { flex:1; min-width:0; overflow-wrap:anywhere; display:grid; gap:2px; }
.attachment-meta strong { font-size:14px; }
.attachment-settings > .ui-icon { color:var(--secondary); width:16px; }
.attachment-settings:not(:disabled) { cursor:grab; user-select:none; touch-action:none; }
.attachment-drag { display:flex; align-items:center; min-width:0; flex:1; border:1px solid transparent; border-radius:7px; }
@media (hover:hover) {
  .attachment-drag:hover:not(.moving):has(button:enabled) { border-color:#383947; background:#252632; }
  .attachment-drag:hover:not(.moving) .attachment-swap:enabled { border-left-color:#424350; border-radius:0 6px 6px 0; }
}
.attachment-drag.moving { position:relative; z-index:3; cursor:grabbing; opacity:.6; border-color:#939eff; background:#292a35; }
.attachment-drag.hovering { opacity:.16; }
.attachment-settings > * { pointer-events:none; }
.target { position:relative; border-radius:8px; }
.target > * { pointer-events:none; }
.drop-hint { position:absolute; inset:0; z-index:1; display:grid; place-items:center; border:1px dashed #949eff; border-radius:inherit; background:#23263af5; color:#d1d6ff; font-size:14px; font-weight:600; }
.over .drop-hint { background:#303857; border-style:solid; color:white; }
@container (max-width: 600px) {
  .attachment-thumb { width:42px; height:42px; }
  .attachment-tile .attachment-settings { gap:6px; padding-right:2px; }
  .attachment-tile .attachment-swap,.attachment-tile .attachment-remove { width:32px; }
}
.attachment-tile { transform-origin:left center; }
@media (prefers-reduced-motion: no-preference) {
  .drop-hint { animation:hint-in .16s ease-out; transition:background .15s; }
  @keyframes hint-in { from { opacity:0; transform:scale(.97) } }
}
</style>
