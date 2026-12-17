<script setup lang="ts">
import { computed, ref, watch } from 'vue'

const props = defineProps<{ rows: number; columns: number }>()
const progress = ref(1)
const previous = ref([props.rows, props.columns])
const clamp = (x: number) => Math.min(1, Math.max(0, x))
const ease = (x: number) => x * x * (3 - 2 * x)
watch(() => [props.rows, props.columns], ([rows, cols], old, cleanup) => {
  progress.value = 1
  if (matchMedia('(prefers-reduced-motion: reduce)').matches || (rows !== old[0] && cols !== old[1])) return
  previous.value = old
  const start = performance.now()
  progress.value = 0
  let frame = requestAnimationFrame(tick)
  function tick(now: number) {
    progress.value = clamp((now - start) / 740)
    if (progress.value < 1) frame = requestAnimationFrame(tick)
  }
  cleanup(() => cancelAnimationFrame(frame))
})

// Work from the smaller grid to the larger one. For removal run the
// same split backwards so that the neck rejoins the parent cell.
const shapes = computed(() => {
  const vertical = props.rows !== previous.value[0]
  const from = previous.value[vertical ? 0 : 1]
  const to = vertical ? props.rows : props.columns
  const low = Math.min(from, to)
  const high = Math.max(from, to)
  const lanes = vertical ? props.columns : props.rows
  const t = from < to ? progress.value : 1 - progress.value
  const cells = []
  for (let lane = 0; lane < lanes; lane++) {
    const step = (high - low + .25) * clamp((t - .1 * lane / Math.max(1, lanes - 1)) / .9)
    const count = Math.min(high, low + Math.floor(step) + ease(step % 1))
    const w = 264 / (vertical ? lanes : count) - 4
    const pitch = vertical ? 19 : w + 4
    let pos = vertical ? 55 - 9.5 * (count - 1) : w / 2
    for (let i = 0; i < high; i++) {
      const birth = i < low ? 1 : clamp(step - i + low)
      if (!birth) break
      const travel = ease(birth)
      if (i) pos += pitch * travel
      const stretch = i < high - 1 ? Math.sin(Math.PI * clamp(step - i + low - 1)) : 0
      const along = travel ** 4 * (1 + .08 * stretch)
      const across = ease(clamp(birth * 1.18)) * (1 - .12 * stretch)
      const x = vertical ? w / 2 + lane * (w + 4) : pos
      const y = vertical ? pos : 55 + (lane - (lanes - 1) / 2) * 19
      const neck = (vertical ? w : 15) * .47 * ease(clamp((birth - .12) * 4)) * (1 - ease(clamp((birth - .84) * 7)))
      const d = pitch * travel
      cells.push({
        x, y, w, sx: vertical ? across : along, sy: vertical ? along : across,
        radius: 4 + 8 * Math.sin(Math.PI * birth),
        glow: Math.sin(Math.PI * birth) + .6 * stretch,
        bridge: neck ? `M0 ${-neck} Q${-d/2} 0 ${-d} ${-neck} v${2*neck} Q${-d/2} 0 0 ${neck}Z` : '',
        rotation: vertical ? 90 : 0,
      })
    }
  }
  return cells
})
</script>

<template>
  <div class="size-cells" aria-hidden="true" :class="{ budding: progress < 1 }"
    :style="{ gridTemplateColumns: 'repeat(' + columns + ',1fr)' }">
    <i v-for="n in rows * columns" :key="n"/>
    <svg v-if="progress < 1" viewBox="0 0 260 110" preserveAspectRatio="none">
      <path v-for="(c,i) in shapes" :key="i" :transform="`translate(${c.x} ${c.y}) rotate(${c.rotation})`" :d="c.bridge" fill="#7485ff"/>
      <rect v-for="(c,i) in shapes" :key="'c'+i" :transform="`translate(${c.x} ${c.y}) scale(${c.sx} ${c.sy})`"
        :x="(.99-c.w)/2" y="-7" :width="c.w-1" height="14" :rx="c.radius"
        :fill="i ? `color-mix(in srgb,#30385d,#8290ff ${c.glow*100}%)` : '#4453d7'" :stroke="i ? '#59628c' : '#8290ff'"/>
    </svg>
  </div>
</template>

<style scoped>
.size-cells{position:relative;height:110px;align-content:center}
.budding i{visibility:hidden}
svg{position:absolute;inset:0;width:100%;height:100%}
</style>
