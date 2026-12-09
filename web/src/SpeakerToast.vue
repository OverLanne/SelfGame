<script setup lang="ts">
import UiIcon from './UiIcon.vue'

defineProps<{ kind: 'signal' | 'speaker' | 'review' | 'correct' | 'incorrect' | 'auction' | 'risk'; value?: string; valueDetail?: string; player: string; delta?: number; detail?: string }>()
const states = {
  auction: { label: 'Торги закрыты', icon: 'auction' },
  risk: { label: 'Вопрос без риска', icon: 'shield' },
  signal: { label: 'Первый сигнал', icon: 'signal' },
  speaker: { label: 'Отвечает', icon: 'mic' },
  review: { label: 'Разбор ответа', icon: 'list' },
  correct: { label: 'Верно', icon: 'check' },
  incorrect: { label: 'Неверно', icon: 'close' },
} as const
</script>

<template>
  <div class="speaker-toast" :data-state="kind" role="status" aria-atomic="true">
    <Transition name="speaker-copy" mode="out-in">
      <div :key="kind + player" class="speaker-content">
        <span class="speaker-icon" aria-hidden="true"><UiIcon :name="states[kind].icon"/></span>
        <span class="speaker-text"><small>{{ states[kind].label }}</small><strong>{{ player }}</strong></span>
        <span v-if="value" class="speaker-value"><b>{{ value }}</b><small v-if="valueDetail">{{ valueDetail }}</small></span>
        <b v-if="delta !== undefined" class="speaker-delta">{{ delta > 0 ? '+' : delta < 0 ? '−' : '' }}{{ Math.abs(delta) }}</b>
      </div>
    </Transition>
    <small v-if="detail" class="speaker-detail">{{ detail }}</small>
  </div>
</template>

<style scoped>
.speaker-toast {
  --accent-color: #b1b9ff;
  --surface: #24283e;
  box-sizing: border-box; width: min(228px, 100%); min-height: 62px; margin-left: auto;
  display: grid; align-content: center; border: 1px solid #474a61; border-left: 3px solid var(--accent-color);
  border-radius: 11px; background: var(--surface); color: #f2f2f8; padding: 8px 12px;
  box-shadow: 0 6px 16px #0003; animation: speaker-arrive .28s ease-out;
  transition: width .4s ease, min-height .4s ease, background-color .25s, border-color .25s;
}
.speaker-toast[data-state="signal"] { width: min(176px, 100%); min-height: 50px; }
.speaker-toast[data-state="correct"] { --accent-color: #99e2b5; --surface: #1e332c; }
.speaker-toast[data-state="incorrect"] { --accent-color: #ffabb1; --surface: #38262e; }
.speaker-toast:is([data-state="auction"],[data-state="risk"]) { width: min(330px, 100%); }
.speaker-toast:is([data-state="auction"],[data-state="risk"]) .speaker-text strong { font-size: 15px; }
.speaker-value { display:grid; flex:none; margin-left:auto; gap:2px; text-align:right; font-size:12px; }
.speaker-value small { font-size:11px; color:#c5c7da; }
.speaker-toast[data-state="risk"] .speaker-value b { color:#99e2b5; }
.speaker-content { display: flex; align-items: center; gap: 10px; }
.speaker-icon { display: grid; place-items: center; width: 34px; height: 34px; flex: none; border-radius: 50%; background: #ffffff0d; color: var(--accent-color); }
.speaker-text { display: grid; min-width: 0; overflow-wrap: anywhere; }
.speaker-text small,.speaker-detail { margin-top: 5px; color: #c5c7da; }
.speaker-delta { color: var(--accent-color); }
.speaker-text strong { font-size: 19px; line-height: 1.15; }
.speaker-detail { margin-top: 5px; color: #c5c7da; }
.speaker-delta { margin-left: auto; font-variant-numeric: tabular-nums; }
.speaker-copy-leave-active { transition: opacity .12s ease; }
.speaker-copy-enter-active { transition: opacity .22s ease .12s, transform .22s ease .12s; }
.speaker-copy-leave-to,.speaker-copy-enter-from { opacity: 0; }
.speaker-copy-enter-from { transform: translateX(8px); }
@keyframes speaker-arrive { from { opacity: 0; transform: translateX(22px); } }
@media (prefers-reduced-motion: reduce) {
  .speaker-toast,.speaker-copy-enter-active,.speaker-copy-leave-active { transition: none; animation: none; }
}
</style>
