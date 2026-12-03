<script setup lang="ts">
import type { GameView } from './api'
defineProps<{ game: GameView; connected: boolean; turn: string; player: boolean }>()
defineEmits<{ choose: [column: number] }>()
const levels = ['Лёгкие', 'Средние', 'Сложные']
</script>
<template>
  <section v-if="game.rows?.[0]" class="warmup-field">
    <div class="warmup-heading"><div><small v-if="player">{{ turn }}</small><h2>{{ player ? game.rows[0].name : turn }}</h2></div><small>100 очков за вопрос</small></div>
    <div class="warmup-decks"><section v-for="(level,d) in levels" :key="level" class="warmup-deck">
      <h3>{{ level }}</h3><div><button v-for="(cell,i) in game.rows[0].cells.slice(d*3,d*3+3)" :key="i"
        :aria-label="level + ', вопрос №' + (1+d*3+i) + (cell.used ? ', сыгран' : ', 100 очков')"
        :class="{spent:cell.used}" :disabled="!connected || game.paused || !game.canChoose || cell.used"
        @click="$emit('choose',d*3+i)"><strong>{{ cell.used ? '—' : cell.points }}</strong><small v-if="!cell.used">№{{ 1+d*3+i }}</small></button></div>
    </section></div>
    <small>Сыграно {{ game.played ?? 0 }} из 9</small>
  </section>
</template>
<style scoped>
.warmup-field{display:grid;gap:12px;min-width:0}.warmup-heading{display:flex;align-items:center;justify-content:space-between;gap:8px}.warmup-field h2,.warmup-field h3{margin:0}.warmup-decks{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:10px}.warmup-deck{border:1px solid #414455;border-radius:12px;background:#20222d;padding:12px}.warmup-deck h3{font-size:.9rem;color:#c4c8da;margin-bottom:8px}.warmup-deck>div{display:grid;gap:6px}.warmup-deck button{display:grid;place-content:center;gap:0;min-height:51px;color:#eef0ff;background:#282c43;border:1px solid #454a69;border-radius:8px}.warmup-deck button:disabled{opacity:1}.warmup-deck button.spent{color:#777b90;background:#202127;border-color:#30313a}.warmup-deck strong{font-size:1.25rem}.warmup-deck button:hover:enabled,.warmup-deck button:focus-visible{background:#333d70;border-color:#8f9aff}.warmup-field small{font-size:.8rem;color:#b9bfd1}
@media(max-width:600px){.warmup-decks{grid-template-columns:1fr;gap:6px}.warmup-deck{padding:7px 10px}.warmup-deck h3{margin-bottom:4px}.warmup-deck>div{grid-template-columns:repeat(3,minmax(0,1fr))}.warmup-deck button{min-height:42px;padding:2px}.warmup-field{gap:6px}}
</style>
