<script setup lang="ts">
import { vCountScore, resultDelay } from './scoreMotion'
import ConnectionDot from './ConnectionDot.vue'
import { computed } from 'vue'
import type { GameView, Player } from './api'

const props = defineProps<{ players: Player[]; game: GameView; host?: boolean }>()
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
const podiumRows = computed(() => rows.value.filter(row => row.rank <= 3))
const scale = computed(() => Math.max(1, ...rows.value.map(row => Math.abs(row.final))))
</script>

<template>
  <div class="results">
    <p v-if="host && game.riskFreeOpened != null">Вопросы без риска · открыто {{ game.riskFreeOpened }} из {{ game.settings.riskFree }}</p>
    <div class="podium" :class="{ 'three-ranks': podiumRows.length === 3 && podiumRows[1]?.rank === 2 && podiumRows[2]?.rank === 3 }">
      <article v-for="row in podiumRows" :key="row.id" class="result" :class="'rank-' + row.rank"
        :style="{ '--delay': resultDelay(row.rank, Math.min(3, rows.length)) + 'ms' }">
        <svg v-if="row.rank === 1" viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="1.6" aria-label="Первое место">
          <path d="m2 7 5.5 4L12 4l4.5 7L22 7l-2 11H4Z" stroke-linejoin="round"/><path d="M5 21h14"/>
        </svg>
        <div class="podium-label"><small>{{ row.rank }} место</small><strong><ConnectionDot v-if="host" :connected="row.connected"/><span>{{ row.name }}</span></strong><b><span v-count-score="row.score">{{ row.score }}</span> очк.</b></div>
        <div class="final-change" :class="row.final < 0 ? 'negative' : 'positive'"><progress :value="Math.abs(row.final)" :max="scale" :aria-label="'Изменение в финале, ' + row.final"></progress>
          <span>{{ row.final > 0 ? '+' : '' }}{{ row.final }}</span></div>
      </article>
    </div>
    <table v-if="rows.some(row => row.rank > 3)" class="result-table">
      <thead><tr><th>Место</th><th>Игрок</th><th>Финал</th><th>Очки</th></tr></thead>
      <tbody>
        <tr v-for="row in rows.filter(item => item.rank > 3)" :key="row.id" style="--delay: 120ms">
          <td><span class="result-position">{{ row.rank }}</span></td><th><ConnectionDot v-if="host" :connected="row.connected"/><span>{{ row.name }}</span></th>
          <td><div class="final-change" :class="row.final < 0 ? 'negative' : 'positive'">
            <span>{{ row.final > 0 ? '+' : '' }}{{ row.final }}</span><progress :value="Math.abs(row.final)" :max="scale" :aria-label="'Изменение в финале, ' + row.final"></progress>
          </div></td><td><b v-count-score="row.score">{{ row.score }}</b></td>
        </tr>
      </tbody>
    </table>
  </div>
</template>
