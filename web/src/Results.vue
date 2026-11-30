<script setup lang="ts">
import { computed } from 'vue'
import type { GameView, Player } from './api'

const props = defineProps<{ players: Player[]; game: GameView }>()
const rows = computed(() => {
  const scores = props.game.scores
  const sorted = [...props.players].sort((a,b) => (scores[b.id] ?? 0) - (scores[a.id] ?? 0))
  let rank = 1
  return sorted.map((player,index) => {
    const score = scores[player.id] ?? 0
    if (index > 0 && score !== (scores[sorted[index-1].id] ?? 0)) rank = index + 1
    return { ...player, rank, score, final: props.game.finalScores?.[player.id] ?? 0 }
  })
})
const scale = computed(() => Math.max(1, ...rows.value.map(row => Math.abs(row.final))))
</script>

<template>
  <div class="results">
    <div class="podium">
      <article v-for="row in rows.filter(item => item.rank <= 3)" :key="row.id" class="result" :class="'rank-' + row.rank"
        :style="{ '--delay': (rows.length - row.rank) * 170 + 'ms' }">
        <svg v-if="row.rank === 1" viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="1.6" aria-label="Первое место">
          <path d="m2 7 5.5 4L12 4l4.5 7L22 7l-2 11H4Z" stroke-linejoin="round"/><path d="M5 21h14"/>
        </svg>
        <small>{{ row.rank }} место</small><strong>{{ row.name }}</strong><b>{{ row.score }}</b>
        <div class="final-change"><progress :value="Math.abs(row.final)" :max="scale" :aria-label="'Изменение в финале, ' + row.final"></progress>
          <span>{{ row.final > 0 ? '+' : '' }}{{ row.final }}</span></div>
      </article>
    </div>
    <div v-for="row in rows.filter(item => item.rank > 3)" :key="row.id" class="result result-line"
      :style="{ '--delay': (rows.length - row.rank) * 170 + 'ms' }">
      <small>{{ row.rank }} место</small><strong>{{ row.name }}</strong><b>{{ row.score }}</b>
      <div class="final-change"><progress :value="Math.abs(row.final)" :max="scale" :aria-label="'Изменение в финале, ' + row.final"></progress>
        <span>{{ row.final > 0 ? '+' : '' }}{{ row.final }}</span></div>
    </div>
  </div>
</template>
