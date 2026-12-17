<script setup lang="ts">
import QuestionPreparation from './QuestionPreparation.vue'
import SpecialIntro from './SpecialIntro.vue'
import PlayerStatus from './PlayerStatus.vue'
import PlayerQuestionCard from './PlayerQuestionCard.vue'
import PlayerIdentity from './PlayerIdentity.vue'
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { mediaPath, type GameView, type Snapshot } from './api'
import { clockLabel } from './gameLabels'
import PlayerRoster from './PlayerRoster.vue'
import PlayerSpecialEvent from './PlayerSpecialEvent.vue'
import UiIcon from './UiIcon.vue'

const props = defineProps<{ snapshot: Snapshot; game: GameView; connected: boolean; buzzSent: boolean; remaining: number | null }>()
const emit = defineEmits<{ command: [type: string, payload?: object] }>()
const own = computed(() => props.snapshot.players.find(player => player.id === props.snapshot.playerId))
const participants = computed(() => props.snapshot.players.filter(player => props.game.participants?.includes(player.id) ?? true))
const observes = computed(() => !participants.value.some(player => player.id === props.snapshot.playerId))
const others = computed(() => participants.value.filter(player => player.id !== props.snapshot.playerId))
const roster = computed(() => own.value && !observes.value ? [own.value, ...others.value] : others.value)
const name = (id: string | null) => props.snapshot.players.find(player => player.id === id)?.name ?? '—'
const reading = computed(() => props.game.phase === 'reading')
const receiving = computed(() => props.game.phase === 'buzz')
const answering = computed(() => props.game.phase === 'answer')
const myAnswer = computed(() => props.game.speaker === props.snapshot.playerId)
const judge = computed(() => answering.value && !props.game.settings.unlimitedAnswer && !(props.remaining && props.remaining > 0))
const mediaMime = computed(() => props.game.question?.promptMime)
const audio = computed(() => mediaMime.value?.startsWith('audio/'))
const video = computed(() => mediaMime.value?.startsWith('video/'))
const playback = computed(() => reading.value && (audio.value || video.value))
const duration = ref(0)
const position = ref(0)
function resolveMedia(id: string) { return mediaPath(props.snapshot, id) }
watch(() => props.game.question?.promptPhoto, () => { duration.value = 0; position.value = 0 })
const mediaTotal = computed(() => Math.min(duration.value * 1000 || Infinity, props.game.question?.cutoffMs || Infinity))
const timer = computed(() => playback.value ? Number.isFinite(mediaTotal.value) ? Math.max(0, mediaTotal.value - Math.max(position.value * 1000, props.game.question?.promptStartMs ?? 0)) : null : judge.value ? null : props.remaining)
const total = computed(() => playback.value ? mediaTotal.value - (props.game.question?.promptStartMs ?? 0) : 1000 * (reading.value ? props.game.settings.read : receiving.value ? props.game.settings.buzz : props.game.settings.answer))
const progress = computed(() => timer.value !== null && total.value > 0 ? Math.min(100, Math.max(0, timer.value / total.value * 100)) : 0)
const active = computed(() => props.connected && !props.game.paused && receiving.value && props.game.canBuzz && (props.remaining ?? 0) > 0 && !props.buzzSent)
const timerTitle = computed(() => playback.value ? 'Воспроизведение' : reading.value ? 'Чтение вопроса'
  : receiving.value ? 'Приём сигналов' : answering.value && props.game.settings.unlimitedAnswer ? 'Устный ответ без ограничения времени' : judge.value ? 'Ожидание решения' : myAnswer.value ? 'Устный ответ' : 'Время на ответ')
const buttonLabel = computed(() => judge.value || answering.value && !myAnswer.value ? 'Ожидаем' : answering.value ? 'Ваш ответ' : 'Ответить')
const buttonIcon = computed(() => reading.value ? 'lock' : receiving.value ? 'signal' : myAnswer.value && !judge.value ? 'mic' : 'clock')
const hint = computed(() => {
  if (!props.connected) return 'Восстанавливаем соединение…'
  if (observes.value) return 'Наблюдаете за партией'
  if (playback.value) return audio.value ? 'Слушайте запись у ведущего или на своём устройстве' : 'Смотрите видео у ведущего или на своём устройстве'
  if (reading.value) return 'Ведущий читает вопрос'
  if (receiving.value) return props.buzzSent ? 'Сигнал отправлен' : active.value ? 'Можно отвечать' : 'Сигнал для вас недоступен'
  if (judge.value) return myAnswer.value ? 'Ведущий оценивает ваш ответ' : 'Ведущий оценивает ответ · ' + name(props.game.speaker)
  return myAnswer.value ? 'Вы отвечаете · скажите ответ вслух' : 'Отвечает ' + name(props.game.speaker)
})
function handleSpace(event: KeyboardEvent) {
  if (event.code !== 'Space' || event.repeat || event.isComposing || event.defaultPrevented
    || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey || !active.value
    || document.querySelector('dialog[open]')) return
  if (event.target instanceof Element && event.target.closest('input, textarea, select, [contenteditable], a, summary, button:not(.player-signal-button), [role="button"]')) return
  event.preventDefault()
  buzz()
}
onMounted(() => window.addEventListener('keydown', handleSpace))
onUnmounted(() => window.removeEventListener('keydown', handleSpace))
function buzz() {
  if (!active.value) return
  emit('command', 'buzz.press')
}
</script>

<template>
  <section class="player-round-screen" :class="{ 'player-event-screen': game.event && !game.paused, 'player-remote': !game.paused }">
    <PlayerStatus :snapshot="snapshot" :connected="connected"/>
    <div v-if="game.paused" class="player-pause" role="status">
      <div class="player-pause-backdrop" aria-hidden="true"><i v-for="cell in 24" :key="cell"/></div>
      <section class="panel player-pause-card">
        <span class="pause-symbol"><UiIcon name="pause"/></span>
        <h1>Игра на паузе</h1><p>Ведущий приостановил игру.</p>
        <small>Пульт откроется автоматически, когда игра продолжится.</small>
      </section>
    </div>
    <template v-else>
      <div class="player-question-scroll">
        <PlayerRoster class="player-question-roster" :count="String(roster.length)" label="Игроки и очки">
          <ol class="players">
            <li v-for="player in roster" :key="player.id" :class="{ selected: answering && game.speaker === player.id && !myAnswer }">
              <PlayerIdentity :player="player" :status="answering && game.speaker === player.id && !judge ? 'Отвечает' : undefined"/><small class="player-question-score">{{ game.scores[player.id] ?? 0 }}</small>
            </li>
          </ol>
        </PlayerRoster>
        <div class="player-question-body">
          <div v-if="!game.question" class="deck-opening">
            <PlayerSpecialEvent v-if="game.event" :game="game" :event="game.event" :snapshot="snapshot" :remaining="remaining" :connected="connected" @command="(type, payload) => emit('command', type, payload)"/>
            <SpecialIntro v-else-if="game.specialIntro" :intro="game.specialIntro" :snapshot="snapshot" :remaining="remaining" :seconds="game.settings.prepare ?? 2" :penalty="game.settings.penalty"/>
            <QuestionPreparation v-else :seconds="game.settings.prepare ?? 2" :remaining="remaining"/>
          </div>
          <PlayerQuestionCard v-else :board-position="game.boardPosition" :question="game.question" :published="game.publicAnswer" :reading="reading"
            :resolve-media="resolveMedia" :position="position"
            @duration="duration = $event" @position="position = $event">
            <div v-if="game.verdict" class="verdict" :class="{ good: game.verdict.correct }">
              <strong>{{ name(game.verdict.player) }} · {{ game.verdict.correct ? 'Верно' : 'Неверно' }}</strong><strong>{{ game.verdict.delta > 0 ? '+' : '' }}{{ game.verdict.delta }}</strong>
            </div>
          </PlayerQuestionCard>
        </div>
      </div>
      <section v-if="reading || receiving || answering" class="player-question-dock" :class="{ 'signal-open': active }">
        <div class="player-signal-ring" :class="{ expired: judge || timer === 0 }" :style="{ '--remaining': progress + '%' }">
          <button type="button" class="player-signal-button" aria-keyshortcuts="Space" :disabled="!active" @click="buzz">
            <UiIcon :name="buttonIcon"/><span>{{ buttonLabel }}</span><kbd v-if="active" class="signal-shortcut">Пробел</kbd>
          </button>
        </div>
        <div class="player-signal-summary"><small>{{ timerTitle }}</small><strong v-if="timer !== null && timer > 0" role="timer">{{ clockLabel(timer) }}</strong><p role="status">{{ hint }}</p></div>
      </section>
    </template>
  </section>
</template>
