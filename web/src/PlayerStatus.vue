<script setup lang="ts">
import { computed } from 'vue'
import type { Snapshot } from './api'
import { scoreLabel } from './gameLabels'

const props = defineProps<{ snapshot: Snapshot; connected: boolean; lobby?: boolean }>()
const player = computed(() => props.snapshot.players.find(p => p.id === props.snapshot.playerId))
const online = computed(() => props.connected && player.value?.connected !== false)
const stage = computed(() => {
  const game = props.snapshot.game
  if (props.lobby || !game) return 'Лобби'
  if (game.phase === 'finished') return 'Итоги игры'
  if (game.phase === 'final') return 'Финал'
  return game.round === 0 ? 'Разминка' : 'Раунд ' + game.round + ' из ' + game.rounds
})
</script>

<template>
  <div class="player-round-meta player-score">
    <div class="status-name">
      <i :class="{ ready: online }" role="img" :aria-label="online ? 'В сети' : 'Нет связи'"/>
      <strong :title="player?.name">{{ player?.name }}</strong>
    </div>
    <small>{{ stage }}</small>
    <b>{{ scoreLabel(snapshot.game?.scores[snapshot.playerId ?? ''] ?? 0) }}</b>
  </div>
</template>

<style scoped>
.player-round-meta {
  display:grid;grid-template-columns:minmax(0,1fr) auto minmax(0,1fr);align-items:center;
  min-width:0;gap:6px;padding:10px 12px;background:#16161a;border:1px solid #303038;
  border-radius:10px;font-size:clamp(12px,3.55vw,14px);line-height:1.3;margin-bottom:12px;
}
.status-name{display:flex;align-items:center;gap:7px;min-width:0}
.status-name strong{white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.status-name i{flex:none;width:7px;height:7px;border-radius:50%;background:#ef7e87}
.status-name .ready{background:#7bd49d}
.player-round-meta small{font-size:inherit;text-align:center;color:#bebecb}
.player-round-meta b{color:#d0d6ff;font-weight:650;text-align:right;overflow-wrap:anywhere;font-variant-numeric:tabular-nums}
</style>
