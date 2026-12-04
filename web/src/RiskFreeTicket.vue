<script setup lang="ts">
import type { GameView } from './api'
import UiIcon from './UiIcon.vue'
defineProps<{ event: NonNullable<GameView['riskFree']>; personalTitle?: string }>()
</script>
<template>
  <div v-if="personalTitle" class="risk-intro" role="status">
    <small><UiIcon name="shield"/> Вопрос без риска</small>
    <h2>{{ personalTitle }}</h2><span>{{ event.topic }} · {{ event.nominal }} × 2</span>
  </div>
  <div v-else class="risk-stub">
    <strong>+{{ event.nominal * 2 }}<small>{{ event.nominal }} × 2</small></strong>
    <span><b><UiIcon name="shield"/> Вопрос без риска</b><small>Ошибка или пас · 0</small></span>
  </div>
</template>
<style scoped>
.risk-intro{display:grid;justify-items:center;align-content:center;gap:9px;text-align:center;min-height:155px;width:100%;padding:14px;background:radial-gradient(ellipse at top,#303650,transparent 75%)}
.risk-intro h2{margin:0;font-size:clamp(22px,4vw,34px);overflow-wrap:anywhere}
.risk-intro small,.risk-stub b{color:#cbd2ff;display:flex;align-items:center;gap:6px}
.risk-stub{width:100%;display:flex;align-items:stretch;text-align:left;border-top:1px dashed #545970;background:#242635;border-radius:0 0 7px 7px}
.risk-stub strong,.risk-stub span{display:grid;align-content:center;gap:1px;padding:6px 12px}
.risk-stub strong{color:#a7dfbe;font-size:20px;border-right:1px dashed #545970;font-variant-numeric:tabular-nums}
.risk-stub small{font-size:12px;font-weight:400;color:#bebfcd}.risk-stub b{font-size:14px}
</style>
