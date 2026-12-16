<script setup lang="ts">
import QuizOptions from './QuizOptions.vue'
import ConnectionDot from './ConnectionDot.vue'
import { computed, ref, watch } from 'vue'
import MediaView from './MediaView.vue'
import MediaResize from './MediaResize.vue'
import UiIcon from './UiIcon.vue'
import UiDialog from './UiDialog.vue'
import { mediaPath, type FinalView, type PlaybackState, type Snapshot } from './api'
import { clockLabel } from './gameLabels'

const props = defineProps<{ final: FinalView; snapshot: Snapshot; connected: boolean; remaining: number | null }>()
const emit = defineEmits<{command: [type: string, payload?: object, phaseId?: string]}>()
const bet = ref<number>(0)
const answer = ref('')
const showList = ref(false)
const mediaReduced = ref(false)
const solutionVisible = ref(true)
function resizable(mime?: string | null) {
  return host.value && (!mime || mime.startsWith('image/') || mime.startsWith('video/'))
}
const me = computed(() => props.snapshot.playerId ?? '')
const host = computed(() => props.snapshot.role === 'host')
const playerView = computed(() => props.snapshot.role === 'player')
const display = computed(() => props.snapshot.role === 'display')
function sharePlayback(asset: string, isAnswer: boolean) {
  const phaseId = props.snapshot.game?.phaseId
  return (state: PlaybackState) => {
    if (host.value && !props.snapshot.game?.paused && props.snapshot.game?.phaseId === phaseId &&
        (!isAnswer || props.final.revealed?.delta != null))
      emit('command', 'media.playback', { asset, answer: isAnswer, ...state }, phaseId)
  }
}
const points = computed(() => {
  const score = props.snapshot.game?.scores[me.value] ?? 0
  return Math.min(Math.max(0, score), (props.snapshot.game?.scoreLimit ?? Number.MAX_SAFE_INTEGER) - Math.abs(score))
})
const participates = computed(() => props.final.participants.includes(me.value))
const ready = computed(() => props.final.stage === 'bets' ? props.final.betReady : props.final.answerReady)
const canSkipOnline = computed(() => props.remaining === 0)
const skippable = computed(() => {
  const { stage, turn, participants } = props.final
  const pending = stage === 'themes' ? (turn ? [turn] : [])
    : stage === 'reveal' ? [] : participants.filter(id => !ready.value.includes(id))
  return canSkipOnline.value ? pending
    : pending.filter(id => !props.snapshot.players.some(player => player.id === id && player.connected))
})
const skipping = ref<string[]>([])
const skipConsequence = computed(() => props.final.stage === 'themes' ? 'Сервер исключит одну из оставшихся тем.'
  : props.final.stage === 'bets' ? 'Всем указанным игрокам будет поставлена ставка 0.'
    : 'Указанные игроки пропустят ответ. При разборе пропуск считается неверным ответом.')
function skipPending() {
  if (!props.connected || !skipping.value.every(id => skippable.value.includes(id))) return
  emit('command', 'final.skipPending', { players: skipping.value })
  skipping.value = []
}
const verdict = computed(() => {
  const revealed = props.final.revealed
  if (!revealed || revealed.delta === null) return null
  const correct = revealed.correct ?? (revealed.delta >= 0)
  return { correct, label: (correct ? '+' : '−') + Math.abs(revealed.delta) }
})
const name = (id: string) => props.snapshot.players.find(player => player.id === id)?.name ?? '—'
watch(() => props.final.stage, () => { showList.value = false; solutionVisible.value = true })
watch(() => props.snapshot.game?.phaseId, () => { skipping.value = [] })
</script>

<template>
  <article class="live-question final-scene" :class="{ 'final-review': final.stage === 'reveal', 'host-review': host && final.stage === 'reveal' && final.revealed }">
    <div class="game-panel-head">
      <h2>{{ final.stage === 'themes' ? 'Исключение тем' : final.stage === 'bets' ? 'Закрытые ставки' : final.stage === 'answers' ? 'Последний вопрос' : 'Проверка ответов' }}</h2>
      <small>{{ final.stage === 'themes' ? 'Осталось тем · ' + final.themes.length : final.themes[0] }}</small>
    </div>
    <section v-if="final.stage === 'themes'" class="final-stage-card">
      <small>Исключает {{ name(final.turn ?? '') }}</small><h3>{{ playerView && final.turn !== me ? 'Ожидаем выбора темы' : 'Какую тему убрать?' }}</h3>
      <div class="topicCards">
        <button v-for="(theme, index) in final.themes" :key="theme" :disabled="!connected || final.turn !== me"
          @click="emit('command','final.exclude',{index})">{{ theme }} <span aria-hidden="true">×</span></button>
      </div>
    </section>
    <div v-if="final.stage === 'themes' && final.excluded?.length" class="final-excluded">
      <strong>Исключены</strong><ul><li v-for="item in final.excluded" :key="item.theme">{{ name(item.player) }} <del>{{ item.theme }}</del></li></ul>
    </div>
    <template v-if="final.stage === 'bets' || final.stage === 'answers'">
      <section :key="final.stage" class="final-stage-card">
        <small>{{ final.stage === 'bets' ? 'Тема финала' : 'Сложный вопрос' }}</small>
        <h3>{{ final.stage === 'bets' ? final.themes[0] : final.prompt }}</h3>
        <p v-if="final.stage === 'answers' && final.promptExplanation" class="answer-explanation">{{ final.promptExplanation }}</p>
        <QuizOptions :options="final.options"/>
        <p>{{ final.stage === 'bets' ? 'Ставка не превышает счёт игрока. При нулевом или отрицательном счёте ставка равна 0.' : 'Ответы принимаются индивидуально.' }}</p>
        <div v-if="final.promptPhoto"
          :class="{ 'host-media': host, reduced: mediaReduced }">
          <MediaView :key="snapshot.game?.phaseId" :src="mediaPath(snapshot,final.promptPhoto)" :mime="final.promptMime" :remote="display"
            :broadcast="host ? sharePlayback(final.promptPhoto, false) : undefined" :playback="snapshot.game?.mediaPlayback?.prompt" :paused="snapshot.game?.paused" label="Медиа финального вопроса" :start-ms="final.promptStartMs" :cutoff-ms="final.cutoffMs" :player-playback="playerView" />
          <small v-if="playerView && final.promptMime && !final.promptMime.startsWith('image/')">У ведущего</small>
          <div v-if="resizable(final.promptMime)" class="final-media-actions"><MediaResize v-model:reduced="mediaReduced"/></div>
        </div>
      </section>
      <section class="final-state-panel">
        <div class="final-controls">
          <strong>{{ final.stage === 'bets' ? 'Ставки приняты' : 'Ответы приняты' }} <span>{{ ready.length }} / {{ final.participants.length }}</span></strong>
          <button v-if="host" class="icon-button" :title="showList ? 'Скрыть список' : 'Открыть список'" :aria-label="showList ? 'Скрыть список' : 'Открыть список'" :aria-expanded="showList" @click="showList = !showList"><UiIcon name="list"/></button>
        </div>
        <div v-if="host && showList" class="final-list-panel">
          <small>Только ведущему</small>
          <ul class="final-private-list player-cards">
            <li v-for="id in final.participants" :key="id" class="player-card" :class="{ highlighted: ready.includes(id) }">
              <small><ConnectionDot :connected="!!snapshot.players.find(p => p.id === id)?.connected"/>{{ name(id) }}</small>
              <strong v-if="final.stage === 'bets'">{{ ready.includes(id) ? (final.bets?.[id] ?? 0) + ' очк.' : 'Ожидаем ставку' }}</strong>
              <strong v-else>{{ ready.includes(id) ? final.answers?.[id] ?? 'Пропуск' : 'Ожидаем ответ' }}</strong>
            </li>
          </ul>
        </div>
      </section>
    </template>
    <div v-if="host && final.stage !== 'reveal'" class="host-actions final-pending-actions">
      <small v-if="remaining !== null && remaining > 0" :title="'После истечения времени можно закрыть текущий этап'">
        До закрытия ожидания · {{ clockLabel(remaining) }}
      </small>
      <button v-if="skippable.length" type="button" :disabled="!connected" @click="skipping = skippable">
        {{ canSkipOnline ? 'Продолжить без оставшихся действий' : 'Продолжить без отключившихся' }}
      </button>
    </div>
    <UiDialog v-if="skipping.length" title="Продолжить финал?" @close="skipping = []">
      <p>{{ skipping.map(name).join(', ') }}</p>
      <p>{{ skipConsequence }}</p>
      <template #actions>
        <button type="button" @click="skipping = []">Отмена</button>
        <button type="button" class="primary" :disabled="!connected || !skipping.every(id => skippable.includes(id))" @click="skipPending">Продолжить</button>
      </template>
    </UiDialog>
    <form v-if="playerView && participates && final.stage === 'bets' && !final.betReady.includes(me)" class="edit final-bet-form" @submit.prevent="emit('command','final.bet',{amount:bet})">
      <label>Ваша ставка<input v-model.number="bet" type="number" inputmode="numeric" min="0" :max="points" required></label>
      <button class="primary" :disabled="!connected">Подтвердить ставку</button>
    </form>
    <form v-if="playerView && participates && final.stage === 'answers' && !final.answerReady.includes(me)" class="edit" @submit.prevent="emit('command','final.answer',{answer})">
      <label>Ваш ответ<textarea v-model="answer" required maxlength="4000"></textarea></label>
      <div class="host-actions"><button type="button" :disabled="!connected" @click="emit('command','final.answer',{answer:null})">Пропустить</button>
        <button class="primary" :disabled="!connected">Отправить</button></div>
    </form>
    <p v-if="playerView && final.stage === 'bets' && final.betReady.includes(me)" class="player-final-status" role="status">Ставка принята. Ожидаем остальных игроков.</p>
    <p v-if="playerView && final.stage === 'answers' && final.answerReady.includes(me)" class="player-final-status" role="status">Ответ принят. Ожидаем разбора.</p>
    <template v-if="final.stage === 'reveal'">
      <section class="final-stage-card final-review-card">
        <template v-if="final.revealed">
          <small>Ответ {{ final.revealed.ordinal ?? Math.max(1, final.participants.indexOf(final.revealed.player) + 1) }} из {{ final.participants.length }} · {{ name(final.revealed.player) }}</small>
          <template v-if="host">
            <h3>{{ final.prompt }}</h3>
            <p v-if="final.promptExplanation" class="answer-explanation">{{ final.promptExplanation }}</p>
          </template>
          <template v-else>
            <h3>{{ final.revealed.answer ?? 'Пропуск' }}</h3>
            <p v-if="final.solution">Ответ из пака <b>{{ final.solution }}</b></p>
            <p v-if="final.solution && final.explanation" class="answer-explanation">{{ final.explanation }}</p>
          </template>
        </template>
        <template v-else>
          <small>Последний вопрос</small><h3>{{ final.prompt }}</h3>
          <p v-if="final.promptExplanation" class="answer-explanation">{{ final.promptExplanation }}</p>
          <p>Ответы открываются по одному.</p>
        </template>
        <MediaView v-if="final.answerPhoto && !(host && final.revealed)" :key="snapshot.game?.phaseId" :src="mediaPath(snapshot,final.answerPhoto)" :remote="display"
          :playback="snapshot.game?.mediaPlayback?.answer" :paused="snapshot.game?.paused" :mime="final.answerMime" label="Медиа финального ответа" :start-ms="final.answerClip?.startMs" :cutoff-ms="final.answerClip?.endMs" :player-playback="playerView" />
      </section>
      <section v-if="host && final.revealed && (final.solution || final.answerPhoto)" class="host-answer">
        <div class="answer-toolbar">
          <button class="icon-button answer-eye" :aria-pressed="solutionVisible"
            :title="solutionVisible ? 'Скрыть ответ' : 'Показать ответ'" :aria-label="solutionVisible ? 'Скрыть ответ' : 'Показать ответ'"
            @click="solutionVisible = !solutionVisible"><UiIcon :name="solutionVisible ? 'eye' : 'eyeOff'"/></button>
          <div class="answer-private"><small>Ответ из пака</small><strong>{{ solutionVisible ? final.solution || 'Медиаответ' : 'Скрыт' }}</strong>
            <p v-if="solutionVisible && final.explanation" class="answer-explanation">{{ final.explanation }}</p>
          </div>
        </div>
        <div v-if="solutionVisible && final.answerPhoto" class="host-media" :class="{ reduced: mediaReduced }">
          <MediaView :key="snapshot.game?.phaseId" :src="mediaPath(snapshot,final.answerPhoto)" :mime="final.answerMime"
            :broadcast="sharePlayback(final.answerPhoto, true)" :paused="snapshot.game?.paused" label="Медиа финального ответа" :start-ms="final.answerClip?.startMs" :cutoff-ms="final.answerClip?.endMs" />
          <div v-if="resizable(final.answerMime)" class="final-media-actions"><MediaResize v-model:reduced="mediaReduced"/></div>
        </div>
      </section>
      <div v-if="host || final.revealed" class="final-result-actions">
        <div v-if="final.revealed" :key="final.revealed.player" class="final-result-player" :class="{ 'decision-rail': host }">
          <div v-if="host" class="decision-player">
            <small>Отвечает</small><strong>{{ name(final.revealed.player) }}</strong>
            <span>Ставка · {{ final.revealed.bet }}</span>
            <div class="final-player-answer">
              <small>Ответ игрока</small><strong>{{ final.revealed.answer ?? 'Пропуск' }}</strong>
            </div>
          </div>
          <template v-else>
            <strong>{{ name(final.revealed.player) }}</strong><span>Ставка <b>{{ final.revealed.bet }}</b></span>
          </template>
          <div v-if="host && final.revealed.delta === null" class="decision-actions">
            <button class="accept-answer" :disabled="!connected || final.revealed.answer === null" @click="emit('command','final.judge',{correct:true})"><UiIcon name="check"/> Верно <b>+{{ final.revealed.bet }}</b></button>
            <button class="reject-answer" :disabled="!connected" @click="emit('command','final.judge',{correct:false})"><UiIcon name="close"/> Неверно <b>−{{ final.revealed.bet }}</b></button>
          </div>
          <div v-if="verdict && (host || playerView)" class="final-verdict" :class="verdict.correct ? 'accept-answer' : 'reject-answer'" role="status">
            <UiIcon :name="verdict.correct ? 'check' : 'close'"/><span>{{ verdict.correct ? 'Верно' : 'Неверно' }}</span><b>{{ verdict.label }}</b>
          </div>
          <small v-if="host && verdict" class="final-player-balance">Счёт после ответа · {{ snapshot.game?.scores[final.revealed.player] ?? 0 }}</small>
        </div>
        <div v-if="host && (!final.revealed || verdict)" class="final-review-buttons">
          <button class="primary" :disabled="!connected" @click="emit('command','final.next')">
            {{ final.canFinish ? 'Подвести итоги' : final.revealed ? 'Показать следующий ответ' : 'Показать первый ответ' }}
          </button>
        </div>
      </div>
    </template>
  </article>
</template>

<style scoped>
.final-player-answer {
  display: grid;
  gap: 3px;
  margin-top: 8px;
  padding: 8px 10px;
  border-inline-start: 3px solid #929fe8;
  border-radius: 0 6px 6px 0;
  background: #252837;
}
.final-player-answer small { color: var(--secondary); }
.final-player-answer strong { font-size: 19px; line-height: 1.25; overflow-wrap: anywhere; white-space: pre-wrap; }

.host-review {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(160px, 24%);
  gap: 10px;
}
.host-review > .game-panel-head { grid-column: 1 / -1; }
.host-review .final-review-card { margin: 0; }
.host-review .final-result-actions { display: contents; }
.host-review .final-result-player {
  grid-column: 2;
  grid-row: 2 / span 2;
  min-height: 250px;
  display: grid;
  align-content: stretch;
  align-items: start;
  grid-template-rows: 1fr auto;
}
.host-review .final-result-player:has(.final-verdict) {
  grid-template-rows: 1fr auto auto;
}
.host-review .final-verdict { margin: 0; justify-content: start; }
.host-review .final-verdict b { margin-left: auto; }
.final-player-balance { font-variant-numeric: tabular-nums; }
.host-review > .host-answer { grid-column: 1; grid-row: 3; min-width: 0; }
.host-review .answer-toolbar { margin-top: 0; }
.host-review .final-review-buttons { grid-column: 1; padding-top: 6px; }
</style>
