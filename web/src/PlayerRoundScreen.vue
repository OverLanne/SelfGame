<script setup lang="ts">
import QuizOptions from './QuizOptions.vue'
import RiskFreeTicket from "./RiskFreeTicket.vue"
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { mediaPath, type GameView, type Snapshot } from './api'
import { clockLabel, scoreLabel } from './gameLabels'
import MediaView from './MediaView.vue'
import PlayerRoster from './PlayerRoster.vue'
import PlayerSpecialEvent from './PlayerSpecialEvent.vue'
import UiIcon from './UiIcon.vue'

const props = defineProps<{ snapshot: Snapshot; game: GameView; connected: boolean; remaining: number | null }>()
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
const isClip = computed(() => (audio.value || video.value) && !!(props.game.question?.cutoffMs || props.game.question?.promptStartMs))
const duration = ref(0)
const position = ref(0)
const sent = ref(false)
watch(() => props.game.phaseId, () => { sent.value = false })
watch(() => props.connected, connected => { if (!connected) sent.value = false })
watch(() => props.game.question?.promptPhoto, () => { duration.value = 0; position.value = 0 })
const mediaTotal = computed(() => Math.min(duration.value * 1000 || Infinity, props.game.question?.cutoffMs || Infinity))
const timer = computed(() => playback.value ? Number.isFinite(mediaTotal.value) ? Math.max(0, mediaTotal.value - Math.max(position.value * 1000, props.game.question?.promptStartMs ?? 0)) : null : judge.value ? null : props.remaining)
const total = computed(() => playback.value ? mediaTotal.value - (props.game.question?.promptStartMs ?? 0) : 1000 * (reading.value ? props.game.settings.read : receiving.value ? props.game.settings.buzz : props.game.settings.answer))
const progress = computed(() => timer.value !== null && total.value > 0 ? Math.min(100, Math.max(0, timer.value / total.value * 100)) : 0)
const active = computed(() => props.connected && !props.game.paused && receiving.value && props.game.canBuzz && (props.remaining ?? 0) > 0 && !sent.value)
const timerTitle = computed(() => playback.value ? 'Воспроизведение' : reading.value ? 'Чтение вопроса'
  : receiving.value ? 'Приём сигналов' : answering.value && props.game.settings.unlimitedAnswer ? 'Устный ответ без ограничения времени' : judge.value ? 'Ожидание решения' : myAnswer.value ? 'Устный ответ' : 'Время на ответ')
const buttonLabel = computed(() => judge.value || answering.value && !myAnswer.value ? 'Ожидаем' : answering.value ? 'Ваш ответ' : 'Ответить')
const buttonIcon = computed(() => reading.value ? 'lock' : receiving.value ? 'signal' : myAnswer.value && !judge.value ? 'mic' : 'clock')
const hint = computed(() => {
  if (!props.connected) return 'Восстанавливаем соединение…'
  if (observes.value) return 'Наблюдаете за партией'
  if (playback.value) return audio.value ? 'Слушайте запись у ведущего или на своём устройстве' : 'Смотрите видео у ведущего или на своём устройстве'
  if (reading.value) return 'Ведущий читает вопрос'
  if (receiving.value) return sent.value ? 'Сигнал отправлен' : active.value ? 'Можно отвечать' : 'Сигнал для вас недоступен'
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
  sent.value = true
  emit('command', 'buzz.press')
}
</script>

<template>
  <section class="player-round-screen" :class="{ 'player-event-screen': game.event && !game.paused, 'player-remote': game.question && !game.paused }">
    <div class="player-round-meta">
      <div class="player-score"><strong>{{ own?.name }}</strong><small>{{ scoreLabel(game.scores[own?.id ?? ''] ?? 0) }}</small></div>
      <small>{{ game.round === 0 ? 'Разминка' : 'Раунд ' + game.round + ' из ' + game.rounds }}</small>
    </div>
    <div v-if="game.paused" class="player-pause" role="status">
      <div class="player-pause-backdrop" aria-hidden="true"><i v-for="cell in 24" :key="cell"/></div>
      <section class="panel player-pause-card">
        <span class="pause-symbol"><UiIcon name="pause"/></span>
        <h1>Игра на паузе</h1><p>Ведущий приостановил игру.</p>
        <small>Пульт откроется автоматически, когда игра продолжится.</small>
      </section>
    </div>
    <PlayerSpecialEvent v-else-if="game.event" :game="game" :event="game.event" :snapshot="snapshot" :remaining="remaining" :connected="connected" @command="(type, payload) => emit('command', type, payload)"/>
    <template v-else-if="game.question">
      <div class="player-question-scroll">
        <PlayerRoster class="player-question-roster" :count="String(roster.length)" label="Игроки и очки">
          <ol class="players">
            <li v-for="player in roster" :key="player.id" :class="{ selected: answering && game.speaker === player.id && !myAnswer }">
              <strong>{{ player.name }}</strong><small v-if="answering && game.speaker === player.id && !myAnswer && !judge" class="talk-label">отвечает</small><small class="player-question-score">{{ game.scores[player.id] ?? 0 }}</small>
            </li>
          </ol>
        </PlayerRoster>
        <div class="player-question-body">
          <RiskFreeTicket v-if="game.riskFree" :event="game.riskFree" :title="game.riskFree.recipient === snapshot.playerId ? 'Ваш личный вопрос' : 'Личный вопрос · ' + name(game.riskFree.recipient)"/>
          <article class="player-question-card">
            <small class="player-kicker">{{ game.question.topic }} <span v-if="game.question.topic" aria-hidden="true">/</span> {{ scoreLabel(game.question.points) }}</small>
            <h1>{{ game.publicAnswer && game.question.answer ? game.question.answer : game.question.prompt }}</h1>
              <QuizOptions v-if="!game.publicAnswer" :options="game.question.options"/>
            <figure v-if="game.publicAnswer ? game.question.answerPhoto : game.question.promptPhoto" class="player-question-media"
              :class="{ 'player-question-photo': !game.publicAnswer && !audio && !video }">
              <MediaView v-if="game.publicAnswer && game.question.answerPhoto" :key="'answer:' + game.question.answerPhoto"
                :src="mediaPath(snapshot, game.question.answerPhoto)" :mime="game.question.answerMime" label="Медиа ответа" :start-ms="game.question.answerClip?.startMs" :cutoff-ms="game.question.answerClip?.endMs" player-playback />
              <MediaView v-else-if="game.question.promptPhoto" :key="'prompt:' + game.question.promptPhoto"
                :src="mediaPath(snapshot, game.question.promptPhoto)" :mime="mediaMime" label="Медиа вопроса"
                :paused="!reading && !!(video || audio)" :position="position" :start-ms="game.question.promptStartMs" :cutoff-ms="game.question.cutoffMs" player-playback
                @duration="duration = $event" @position="position = $event" />
              <figcaption v-if="!game.publicAnswer && (audio || video)"><strong>{{ audio ? 'Аудио' : 'Видео' }}{{ isClip ? 'фрагмент' : ' вопроса' }}</strong><span>У ведущего</span></figcaption>
            </figure>
            <div v-if="game.verdict" class="verdict" :class="{ good: game.verdict.correct }">
              <strong>{{ name(game.verdict.player) }} · {{ game.verdict.correct ? 'Верно' : 'Неверно' }}</strong><strong>{{ game.verdict.delta > 0 ? '+' : '' }}{{ game.verdict.delta }}</strong>
            </div>
          </article>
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
