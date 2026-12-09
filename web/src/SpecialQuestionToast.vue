<script setup lang="ts">
import { computed } from 'vue'
import type { GameView, Snapshot } from './api'
import SpeakerToast from './SpeakerToast.vue'
import { scoreLabel } from './gameLabels'

const props = defineProps<{ game: GameView; snapshot: Snapshot }>()
const name = (id: string | null) => props.snapshot.players.find(player => player.id === id)?.name ?? 'Игрок'
const isMe = (id: string | null) => !!id && id === props.snapshot.playerId
const notice = computed(() => {
  if (props.game.paused || props.game.verdict) return null
  const risk = props.game.riskFree
  if (risk && props.game.phase !== 'review') return {
    kind: 'risk' as const,
    player: isMe(risk.recipient) ? 'Ваш личный вопрос' : 'Личный вопрос · ' + name(risk.recipient),
    value: '+' + risk.nominal * 2 + ' за верный',
    valueDetail: 'Ошибка или пас · 0',
  }
  const auction = props.game.auctionResult
  if (auction && ['preparing', 'reading'].includes(props.game.phase)) return {
    kind: 'auction' as const,
    player: !auction.winner ? 'Без ставок · обычный вопрос' : isMe(auction.winner) ? 'Отвечаете вы' : 'Отвечает ' + name(auction.winner),
    value: auction.winner ? scoreLabel(auction.points) : undefined,
    valueDetail: auction.winner ? 'Ставка' : undefined,
  }
  return null
})
</script>

<template>
  <SpeakerToast v-if="notice" v-bind="notice"/>
</template>
