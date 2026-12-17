<script setup lang="ts">
import { computed } from 'vue'
import { clockLabel } from './gameLabels'

const props = defineProps<{ remaining: number; seconds: number }>()
const fraction = computed(() => Math.min(1, Math.max(0, props.remaining / (1000 * props.seconds))))
</script>

<template>
  <div class="signal-clock" :class="{ urgent: remaining <= 3000 }" role="progressbar"
    aria-label="До конца приёма сигналов" :aria-valuenow="Math.round(fraction * 100)"
    :aria-valuetext="clockLabel(remaining)" aria-valuemin="0" aria-valuemax="100">
    <span>Приём сигналов</span>
    <div><i :style="{ transform: 'scaleX(' + fraction + ')' }"/></div>
    <b>{{ clockLabel(remaining) }}</b>
  </div>
</template>

<style scoped>
.signal-clock {
  --color: var(--tone);
  flex:1; min-width:0; max-width:560px; display:flex; gap:12px; align-items:center;
  font-size:clamp(12px,1.05vw,16px); color:var(--color); font-weight:600;
}
.urgent { --color:#ffca8b }
.signal-clock>div { flex:1; background:#ffffff18; border-radius:5px; height:5px; overflow:hidden }
i { display:block; height:100%; background:currentColor; transform-origin:left; border-radius:inherit }
b { font-size:1.15em; line-height:1; font-variant-numeric:tabular-nums }
@media(max-width:920px){span{display:none}.signal-clock{gap:6px}}
@media(prefers-reduced-motion:no-preference) {
  i { transition:transform .1s linear }
  .signal-clock { transition:color .25s; animation:arrive .24s ease-out backwards }
  @keyframes arrive { from { opacity:0; transform:translateY(4px) } }
}
</style>
