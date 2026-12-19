<script setup lang="ts">
import { nextTick, onMounted, ref, watch } from 'vue'

const props = defineProps<{ label: string; count: number; limit: number }>()
const emit = defineEmits<{ select: [count: number] }>()
const track = ref<HTMLElement>()
const selectedButton = () => track.value?.querySelector<HTMLButtonElement>('[aria-pressed="true"]')

function centerSelection(animate = false) {
  const strip = track.value
  const button = selectedButton()
  if (!strip || !button) return
  const left = button.offsetLeft - (strip.clientWidth - button.offsetWidth) / 2
  strip.scrollTo({
    left: props.count <= 3 ? 0 : left,
    behavior: animate && !matchMedia('(prefers-reduced-motion: reduce)').matches ? 'smooth' : 'auto',
  })
}

onMounted(() => centerSelection())
watch([() => props.count, () => props.limit], ([, limit], [, previousLimit]) => {
  centerSelection(limit === previousLimit)
}, { flush: 'post' })

function scrollByWheel(event: WheelEvent) {
  const strip = track.value
  // Leave horizontal trackpad gestures and browser zoom to the browser.
  if (!strip || event.deltaX || !event.deltaY || event.ctrlKey || event.shiftKey) return
  const unit = event.deltaMode === WheelEvent.DOM_DELTA_LINE ? 16 :
    event.deltaMode === WheelEvent.DOM_DELTA_PAGE ? strip.clientWidth : 1
  const left = Math.max(0, Math.min(strip.scrollWidth - strip.clientWidth, strip.scrollLeft + event.deltaY * unit))
  if (left === strip.scrollLeft) return
  event.preventDefault()
  strip.scrollLeft = left
}

function select(count: number) {
  if (count === props.count) centerSelection(true)
  else emit('select', count)
}

async function move(event: KeyboardEvent) {
  const key = event.key
  if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(key)) return
  event.preventDefault()
  const count = key === 'Home' ? 0 : key === 'End' ? props.limit :
    Math.max(0, Math.min(props.limit, props.count + (key === 'ArrowLeft' ? -1 : 1)))
  select(count)
  await nextTick()
  selectedButton()?.focus({ preventScroll: true })
}
</script>

<template>
  <div ref="track" class="warmup-quantity" role="group" :aria-label="label" @keydown="move" @wheel="scrollByWheel">
    <button v-for="n in limit + 1" :key="n" type="button"
      :aria-label="label + ' · ' + (n - 1)" :aria-pressed="count === n - 1"
      :tabindex="count === n - 1 ? 0 : -1" @click="select(n - 1)">{{ n - 1 }}</button>
  </div>
</template>

<style scoped>
.warmup-quantity {
  --gap:3px;
  position:relative;display:flex;gap:var(--gap);min-width:0;padding:2px;
  overflow-x:auto;overflow-y:hidden;overscroll-behavior-inline:contain;
  scrollbar-width:none;
}
.warmup-quantity::-webkit-scrollbar {display:none}
button {
  position:relative;flex:0 0 calc((100% - 5 * var(--gap)) / 6);min-width:0;padding:4px 0 8px;
  border:0;border-radius:5px;background:transparent;font-size:13px;
  font-weight:650;font-variant-numeric:tabular-nums;
}
button::after {content:"";position:absolute;bottom:1px;left:50%;width:1px;height:5px;background:#5b6260}
button[aria-pressed=true] {background:var(--lobby-accent-bg);color:var(--lobby-accent-text)}
button[aria-pressed=true]::after {height:7px;background:var(--lobby-accent-text)}
button:focus-visible {outline-offset:-2px}
</style>
