<script setup lang="ts">
import { computed } from 'vue'
import type { GameView, Player } from './api'

const props = defineProps<{ players: Player[]; game: GameView }>()
const medal = ['gold', 'silver', 'bronze']

const rows = computed(() => {
  let rank = 1
  let priorScore: number | undefined
  return props.players.map((player, index) => {
    const score = props.game.scores[player.id] ?? 0
    if (score !== priorScore) rank = index + 1
    priorScore = score
    const progress = props.game.roundScoreProgress?.[player.id]
    return {
      ...player,
      score,
      rank,
      delta: props.game.roundChanges?.[player.id] ?? 0,
      peak: progress?.peak ?? Math.max(0, score),
      direction: Math.sign(progress?.lastDelta ?? 0),
    }
  })
})

function signed(value: number) {
  return value > 0 ? '+' + value : value < 0 ? '−' + Math.abs(value) : '0'
}
</script>

<template>
  <section class="builder-panel round-results">
    <table class="result-table round-summary-table">
      <thead>
        <tr><th scope="col">Место</th><th scope="col">Игрок</th><th scope="col">За раунд</th><th scope="col">Общий счёт</th></tr>
      </thead>
      <tbody>
        <tr v-for="row in rows" :key="row.id" :class="medal[row.rank - 1]">
          <td><span class="result-position">{{ row.rank }}</span></td>
          <th scope="row">
            <span class="round-player-name">{{ row.name }}
              <svg v-if="row.rank === 1" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true">
                <path d="m2 7 5.5 4L12 4l4.5 7L22 7l-2 11H4Z" stroke-linejoin="round"/><path d="M5 21h14"/>
              </svg>
            </span>
          </th>
          <td>
            <div class="final-change" :class="{ positive: row.direction > 0, negative: row.direction < 0 }">
              <b>{{ signed(row.delta) }}</b>
              <progress :value="Math.max(0, row.score)" :max="Math.max(1, row.peak)" :aria-label="row.name + ': счёт ' + row.score + ', личный максимум ' + row.peak"></progress>
              <small>{{ row.score }} / {{ row.peak }}</small>
            </div>
          </td>
          <td class="round-score"><strong>{{ row.score }}</strong></td>
        </tr>
      </tbody>
    </table>
    <slot />
  </section>
</template>

<style scoped>
.round-results { padding: 15px 21px }
.round-summary-table { font-variant-numeric: tabular-nums }
.round-summary-table tbody tr { animation: none }
.round-summary-table :is(th,td) { padding: 8px 12px }
.round-summary-table thead th { font-size: 13px; font-weight: 560 }
.round-summary-table thead th:first-child { width: 10.5% }
.round-summary-table thead th:nth-child(2) { width: 31% }
.round-summary-table thead th:last-child { width: 18%; white-space: nowrap }
.round-summary-table .result-position { width: 29px; height: 29px; border-color: var(--medal-color, #858898); background: var(--medal-bg, transparent); color: var(--medal-color, #a9acbb); font-weight: 660 }
.gold { --medal-color: #e6c975; --medal-bg: #2c261a }
.silver { --medal-color: #d2d9eb; --medal-bg: #242836 }
.bronze { --medal-color: #e5ae8e; --medal-bg: #30251f }
.round-score strong { display: inline-block; padding: 4px 9px; text-align: right }
:is(.gold,.silver,.bronze) .round-score strong { min-width: 60px; background: var(--medal-bg); color: var(--medal-color); border-radius: 6px }
.round-player-name { display: inline-flex; align-items: center; gap: 8px; overflow-wrap: anywhere }
.round-player-name svg { flex: none; color: var(--medal-color) }
.round-summary-table .final-change { gap: 11px }
.final-change:not(.positive,.negative) { color: #adb0bd }
.final-change b { min-width: 39px; text-align: right }
.final-change progress { flex: 1; width: 0; max-width: 190px; min-width: 0 }
.final-change small { flex: 0 0 77px; white-space: nowrap; color: #aeb0bf; font-size: 12px }
@media(max-width: 620px) {
  .round-results { padding: 10px }
  .round-summary-table :is(th,td) { padding: 7px 5px }
  .round-summary-table thead th { font-size: 11px }
  .final-change b { min-width: 0; text-align: left }
  .round-summary-table .final-change { display: grid; grid-template-columns: auto 1fr; gap: 1px 5px }
  .final-change progress { grid-area: 2 / 1 / 3 / -1; width: 100% }
  .final-change small { grid-area: 1 / 2; justify-self: end; font-size: 11px }
  .round-score strong { padding-inline: 5px }
  :is(.gold,.silver,.bronze) .round-score strong { min-width: 0 }
}
</style>
