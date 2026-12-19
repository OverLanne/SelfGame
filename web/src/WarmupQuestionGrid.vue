<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { clampUnit, smoothStep, splitCell, splitCellDuration } from './splitCellMotion'

const props = defineProps<{ counts: number[] }>()
const visibleCounts = ref([...props.counts])
const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)')
watch(() => props.counts.slice(), (counts, _, cleanup) => {
  const from = visibleCounts.value
  if (reducedMotion.matches || counts.every((count, i) => count === from[i])) {
    visibleCounts.value = counts
    return
  }
  const start = performance.now()
  let frame = requestAnimationFrame(tick)
  function tick(now: number) {
    const progress = reducedMotion.matches ? 1 : clampUnit((now - start) / splitCellDuration)
    visibleCounts.value = from.map((count, i) => count + (counts[i] - count) * progress)
    if (progress < 1) frame = requestAnimationFrame(tick)
  }
  cleanup(() => cancelAnimationFrame(frame))
})

const labels = ['лёгк.', 'сред.', 'слож.']
const previewLimit = 10
const lanes = computed(() => visibleCounts.value.map((count, lane) => {
  const overflow = Math.max(0, Math.floor(count) - previewLimit)
  const amount = Math.min(count, previewLimit)
  const filled = Math.floor(amount) + smoothStep(amount % 1)
  const width = (overflow ? 224 : 264) / Math.max(1, filled) - 4
  let x = width / 2 + 2
  const cells = Array.from({ length: Math.ceil(amount) }, (_, i) => {
    const birth = clampUnit(amount - i)
    const travel = smoothStep(birth)
    if (i) x += (width + 4) * travel
    const stretch = Math.sin(Math.PI * clampUnit(amount - i - 1))
    const shape = splitCell(birth, stretch, 15, (width + 4) * travel)
    const glow = clampUnit(shape.glow)
    return {
      ...shape, x, width, first: i === 0,
      fill: `rgb(${Math.round(48 + 82 * glow)}, ${Math.round(56 + 88 * glow)}, ${Math.round(93 + 162 * glow)})`,
    }
  })
  return { y: 9.5 + lane * 19, cells, overflow }
}))
</script>

<template>
  <div class="warmup-question-grid" aria-hidden="true">
    <div><small v-for="label in labels" :key="label">{{ label }}</small></div>
    <svg viewBox="0 0 264 57" preserveAspectRatio="none">
      <g v-for="(lane, i) in lanes" :key="i" :transform="`translate(0 ${lane.y})`">
        <template v-for="(cell, j) in lane.cells" :key="j">
          <path v-if="j && cell.bridge" :transform="`translate(${cell.x} 0)`" :d="cell.bridge" fill="#7485ff"/>
        </template>
        <rect v-for="(cell, j) in lane.cells" :key="'cell' + j"
          :transform="`translate(${cell.x} 0) scale(${cell.along} ${cell.across})`"
          :x="(1 - cell.width) / 2" y="-7" :width="cell.width - 1" height="14" :rx="cell.radius"
          :fill="cell.first ? '#4453d7' : cell.fill" :stroke="cell.first ? '#8290ff' : '#59628c'"/>
        <text v-if="lane.overflow" x="260" y="3" text-anchor="end">+{{ lane.overflow }}</text>
      </g>
    </svg>
  </div>
</template>

<style scoped>
.warmup-question-grid {display:grid;grid-template-columns:47px minmax(0,1fr);align-items:center;gap:4px}
.warmup-question-grid>div {display:grid;grid-template-rows:repeat(3,24px);align-items:center}
small {font-size:10px;color:var(--secondary)}
svg {display:block;width:100%;height:72px}
text {font-size:9px;fill:var(--lobby-accent-text)}
</style>
