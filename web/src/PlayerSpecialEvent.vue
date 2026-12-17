<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import type { GameView, Snapshot } from './api'
import { clockLabel, scoreLabel } from './gameLabels'
import UiIcon from './UiIcon.vue'

const props = defineProps<{
  game: GameView
  event: NonNullable<GameView['event']>
  snapshot: Snapshot
  connected: boolean
  remaining: number | null
}>()
const emit = defineEmits<{ command: [type: string, payload: object] }>()
const cat = computed(() => props.game.phase === 'cat')
const candidate = ref('')
const selected = computed(() => props.event.nominee || candidate.value)
const candidates = computed(() => props.snapshot.players.filter(player =>
  player.id !== props.game.chooser && (props.game.participants?.includes(player.id) ?? true)))
const playerLabel = (id?: string | null) => id === props.snapshot.playerId ? 'Вы'
  : props.snapshot.players.find(player => player.id === id)?.name || '—'
const canNominate = computed(() => props.event.canAssign && !props.event.nominee)
const availableCandidate = computed(() => candidates.value.some(player => player.id === candidate.value && player.connected))
const amount = ref<number | ''>('')
const minimum = computed(() => props.event.top ? props.event.top[1] + 1 : props.event.points)
const limit = computed(() => props.event.bidLimit)
const leads = computed(() => props.event.top?.[0] === props.snapshot.playerId)
const canBid = computed(() => props.event.canBid && limit.value !== null && minimum.value <= limit.value)
const bidProgress = computed(() => Math.min(100, Math.max(0, (props.remaining ?? 0) / (props.game.settings.buzz * 10))))
const expires = computed(() => props.remaining === null || props.remaining <= 0)
const bidValid = computed(() => typeof amount.value === 'number' && Number.isSafeInteger(amount.value)
  && amount.value >= minimum.value && limit.value !== null && amount.value <= limit.value)
watch(() => props.game.phaseId, () => { candidate.value = ''; amount.value = '' })
// Keep the header and handoff in place as controls give way to the result.
const eventCard = ref<HTMLElement>()
watch([canNominate, canBid, expires], async (_, __, cleanup) => {
  const card = eventCard.value
  if (!card || matchMedia('(prefers-reduced-motion: reduce)').matches) return
  const height = card.getBoundingClientRect().height
  let active = true
  let transition: Animation | undefined
  cleanup(() => {
    active = false
    transition?.cancel()
  })
  await nextTick()
  if (!active) return
  const next = card.getBoundingClientRect().height
  if (height !== next) transition = card.animate(
    [{ height: height+'px' }, { height: next+'px' }], { duration: 240, easing: 'ease-in-out' })
})
function nominate() {
  if (props.connected && canNominate.value && availableCandidate.value) emit('command', 'cat.assign', { player: candidate.value })
}
function placeBid() {
  if (props.connected && !expires.value && canBid.value && bidValid.value) emit('command', 'auction.bid', { amount: amount.value })
}
</script>

<template>
  <article ref="eventCard" class="panel player-event-card">
    <header class="player-event-head">
      <small class="player-kicker">{{ event.topic }} <span aria-hidden="true">/</span> {{ scoreLabel(event.points) }}</small>
      <h1>{{ cat ? 'Кот в мешке' : 'Аукцион' }}</h1>
    </header>
    <div v-if="cat" class="player-event-content">
      <h2>{{ canNominate ? 'Кому передать вопрос?' : 'Выбор получателя' }}</h2>
      <div class="cat-handoff player-cat-route">
        <div><small>От кого</small><strong>{{ playerLabel(game.chooser) }}</strong></div>
        <UiIcon name="arrow"/>
        <div><small>Кому</small><strong>{{ selected ? playerLabel(selected) : 'Ожидаем выбор' }}</strong></div>
      </div>
      <div v-if="canNominate" class="player-cards player-cat-candidates" role="group" aria-label="Получатель вопроса">
        <button v-for="player in candidates" :key="player.id" type="button" class="player-card" :class="{ highlighted: candidate === player.id }" :aria-pressed="candidate === player.id"
          :disabled="!connected || !player.connected" @click="candidate = player.id">
          <small>{{ player.name }}</small><strong>{{ scoreLabel(game.scores[player.id] ?? 0) }}<UiIcon v-if="candidate === player.id" name="check"/></strong>
        </button>
      </div>
      <div class="player-event-actions">
        <small role="status">{{ canNominate ? 'Отвечать будет выбранный игрок.' : event.nominee ? 'Ожидаем подтверждения ведущего.' : 'Ожидаем выбора получателя.' }}</small>
        <button v-if="canNominate" class="primary" type="button" :disabled="!connected || !availableCandidate" @click="nominate">Передать вопрос</button>
      </div>
    </div>
    <div v-else class="player-event-content">
      <div class="player-auction-leader"><small>{{ event.top ? 'Текущая ставка' : 'Номинал' }}</small><strong>{{ event.top?.[1] ?? event.points }}</strong><span>{{ event.top ? playerLabel(event.top[0]) : 'Ожидаем первую ставку' }}</span></div>
      <div class="player-auction-time"><span>До конца торгов</span><b>{{ clockLabel(remaining ?? 0) }}</b>
        <progress aria-label="До конца торгов" max="100" :value="bidProgress"/>
      </div>
      <form v-if="canBid && !expires" class="player-bid-form" @submit.prevent="placeBid">
        <label for="player-bid">Ваша ставка</label><small id="player-bid-limits">От {{ minimum }} до {{ limit }} очков</small>
        <input id="player-bid" v-model.number="amount" :placeholder="String(minimum)" type="number" inputmode="numeric"
          :min="minimum" :max="limit ?? undefined" step="1" required aria-describedby="player-bid-limits">
        <button class="primary" :disabled="!connected">Поставить</button>
      </form>
      <div v-else class="player-event-actions">
        <small role="status">{{ expires ? 'Ожидаем завершения торгов.' : leads ? 'Ваша ставка принята.'
          : limit !== null ? 'Ваш предел · ' + scoreLabel(limit) + '. Для повышения нужно минимум ' + minimum + '.' : 'Вы наблюдаете за торгами.' }}</small>
        <button type="button" disabled>{{ expires ? 'Торги завершены' : leads ? 'Вы лидируете' : limit === null ? 'Наблюдение' : 'Предел достигнут' }}</button>
      </div>
    </div>
  </article>
</template>
