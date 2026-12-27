<script setup lang="ts">
import { computed } from 'vue'
import type { GameView } from './api'
const props = defineProps<{ game: GameView; lastColumn?: number; connected: boolean; turn: string; player: boolean }>()
defineEmits<{ choose: [column: number] }>()
const levels = [{ id:'easy', label:'Лёгкие' }, { id:'medium', label:'Средние' }, { id:'hard', label:'Сложные' }]
const decks = computed(() => {
  const cells = (props.game.rows?.[0]?.cells ?? []).map((cell, column) => ({cell,column}))
  const groups = levels.map(({id, label}, index) => ({
    id, label, index,
    cards: cells.filter(({cell,column}) => cell.difficulty ? cell.difficulty === id : Math.floor(column / 3) === index),
  })).filter(group => group.cards.length)
  // Fit the last card into the board reveal even for uneven decks of 10 or more.
  const last = Math.max(1, ...groups.map(group => group.index + group.cards.length - 1))
  return groups.map(group => ({...group, last}))
})
</script>
<template>
  <section v-if="game.rows?.[0]" class="warmup-field">
    <div class="warmup-heading"><div><small v-if="player">{{ turn }}</small><h2>{{ game.rows[0].name }}</h2></div><small>100 очков за вопрос</small></div>
    <div class="warmup-decks"><section v-for="level in decks" :key="level.id" class="warmup-deck">
      <h3>{{ level.label }}</h3><div><button v-for="({cell,column}, i) in level.cards" :style="{ '--wave': (level.index+i)/level.last }" :key="column"
        :aria-label="level.label + ', вопрос №' + (column+1) + (cell.used ? ', сыгран' : ', 100 очков')"
        :data-column="column" :class="{spent:cell.used,'just-played':lastColumn===column}" :disabled="!connected || game.paused || !game.canChoose || cell.used"
        @click="$emit('choose',column)">
        <template v-if="cell.used">
          <span class="spent-price">{{ cell.points }}</span>
          <svg viewBox="0 0 32 32" aria-hidden="true"><path pathLength="1" d="M5 16l7 7L27 8"/></svg>
        </template>
        <strong v-else>{{ cell.points }}</strong></button></div>
    </section></div>
    <small>Сыграно {{ game.played ?? 0 }} из {{ game.roundQuestions ?? game.rows[0].cells.length }}</small>
  </section>
</template>
<style scoped>
.warmup-field{display:grid;gap:12px;min-width:0}.warmup-heading{display:flex;align-items:center;justify-content:space-between;gap:8px}.warmup-field h2,.warmup-field h3{margin:0}.warmup-decks{display:grid;grid-template-columns:repeat(auto-fit,minmax(0,1fr));gap:10px}.warmup-deck{border:1px solid #414455;border-radius:12px;background:#20222d;padding:12px}.warmup-deck h3{font-size:.9rem;color:#c4c8da;margin-bottom:8px}.warmup-deck>div{display:grid;gap:6px}.warmup-deck button{display:grid;place-content:center;gap:0;min-height:51px;color:#eef0ff;background:#282c43;border:1px solid #454a69;border-radius:8px}.warmup-deck button:disabled{opacity:1}.warmup-deck button.spent{color:#777b90;background:#202127;border-color:#30313a}.warmup-deck strong{font-size:1.25rem}.warmup-deck button:hover:enabled,.warmup-deck button:focus-visible{background:#333d70;border-color:#8f9aff}.warmup-field small{font-size:.8rem;color:#b9bfd1}
@media(max-width:600px){.warmup-decks{grid-template-columns:1fr;gap:6px}.warmup-deck{padding:7px 10px}.warmup-deck h3{margin-bottom:4px}.warmup-deck>div{grid-template-columns:repeat(3,minmax(0,1fr))}.warmup-deck button{min-height:42px;padding:2px}.warmup-field{gap:6px}}
</style>
