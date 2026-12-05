<script setup lang="ts">
import type { GameView } from './api'
import UiIcon from './UiIcon.vue'
defineProps<{ event: NonNullable<GameView['riskFree']>; title: string; intro?: boolean }>()
</script>
<template>
  <div v-if="intro" class="risk-intro" role="status">
    <small><UiIcon name="shield"/> Вопрос без риска</small>
    <h2>{{ title }}</h2><span>{{ event.topic }} · {{ event.nominal }} × 2</span>
    <div class="risk-terms"><b>+{{ event.nominal * 2 }} за верный</b><span>0 за ошибку или пас</span></div>
  </div>
  <div v-else class="risk-heading">
    <span class="risk-icon"><UiIcon name="shield"/></span>
    <div><small>Вопрос без риска</small><strong>{{ title }}</strong></div>
    <div class="risk-price"><b>+{{ event.nominal * 2 }}</b><small>Ошибка или пас · 0</small></div>
  </div>
</template>
<style scoped>
.risk-intro{display:grid;place-content:center;justify-items:center;gap:10px;text-align:center;min-height:clamp(190px,28vh,290px);width:100%;padding:16px;background:radial-gradient(ellipse at top,#303650,transparent 75%)}
.risk-intro h2{margin:0;font-size:clamp(23px,4vw,36px);overflow-wrap:anywhere}
.risk-intro>small,.risk-terms{display:flex;align-items:center;justify-content:center;flex-wrap:wrap;gap:8px;color:#cbd2ff}
.risk-terms{font-size:14px;color:#d2d1de}.risk-terms b,.risk-price b{color:#a7dfbe}
.risk-heading{display:flex;align-items:center;gap:10px;padding:9px 12px;margin-bottom:9px;border:1px solid #414456;border-radius:10px;background:#21232e;text-align:left;min-width:0}
.risk-heading strong,.risk-heading small{display:block;overflow-wrap:anywhere}.risk-heading small{font-size:12px;color:#b8b9ca}.risk-heading strong{font-size:16px}
.risk-icon{display:grid;place-items:center;width:33px;height:33px;flex:none;border-radius:8px;background:#30344d;border:1px solid #4a5073;color:#c7ceff}
.risk-price{margin-left:auto;text-align:right;flex:none;font-variant-numeric:tabular-nums}
</style>
