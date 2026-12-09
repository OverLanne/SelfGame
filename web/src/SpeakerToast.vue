<script setup lang="ts">
import UiIcon from './UiIcon.vue'

defineProps<{ kind: 'signal' | 'speaker' | 'correct' | 'incorrect'; player: string; delta?: number }>()
const states = {
  signal: { label: 'Первый сигнал', icon: 'signal' },
  speaker: { label: 'Отвечает', icon: 'mic' },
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
        <b v-if="delta !== undefined" class="speaker-delta">{{ delta > 0 ? '+' : '' }}{{ delta }}</b>
      </div>
    </Transition>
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
.speaker-content { display: flex; align-items: center; gap: 10px; }
.speaker-icon { display: grid; place-items: center; width: 34px; height: 34px; flex: none; border-radius: 50%; background: #ffffff0d; color: var(--accent-color); }
.speaker-text { display: grid; min-width: 0; overflow-wrap: anywhere; }
.speaker-text small,.speaker-delta { color: var(--accent-color); }
.speaker-text strong { font-size: 19px; line-height: 1.15; }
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
