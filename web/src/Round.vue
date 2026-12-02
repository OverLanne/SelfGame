<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { api, DEFAULT_PLAYER_LIMIT, mediaPath, type GameView, type JournalEntry, type Snapshot } from './api'
import FinalRound from './FinalRound.vue'
import Results from './Results.vue'
import RoundSummary from './RoundSummary.vue'
import MediaView from './MediaView.vue'
import HostQuestionMedia from './HostQuestionMedia.vue'
import UiDialog from './UiDialog.vue'
import UiIcon from './UiIcon.vue'
import PlayerRoster from './PlayerRoster.vue'
import PlayerRoundScreen from './PlayerRoundScreen.vue'
import { quantity, scoreLabel } from './gameLabels'

const props = defineProps<{ snapshot: Snapshot; game: GameView; connected: boolean; receivedAt: number; error: string }>()
const emit = defineEmits<{ command: [type: string, payload?: object]; lobby: [] }>()
const host = computed(() => props.snapshot.role === 'host')
const display = computed(() => props.snapshot.role === 'display')
const offlineReadingRecipient = computed(() => props.game.paused && props.game.readingRecipient
  && props.snapshot.players.find(player => player.id === props.game.readingRecipient && !player.connected))
const playerView = computed(() => props.snapshot.role === 'player')
const playerBoard = computed(() => playerView.value && ['building', 'waiting', 'field'].includes(props.game.phase))
const hostFinalReview = computed(() => host.value && props.game.finalRound?.stage === 'reveal')
const collapsibleRoster = computed(() => playerBoard.value || (playerView.value && props.game.phase === 'final') || hostFinalReview.value)
const wideScreen = matchMedia('(min-width: 641px)').matches
const now = ref(performance.now())
const amount = ref<number>()
const mediaPosition = ref(0)
const promptReduced = ref(false)
const answerReduced = ref(false)
const fullPromptPlayback = ref(false)
const continueRecording = ref(false)
const finishedPrompt = ref<string>()
watch(() => props.game.phaseId, () => {
  mediaPosition.value = 0
  fullPromptPlayback.value = false
  continueRecording.value = false
  finishedPrompt.value = undefined
})
const playableQuestion = computed(() => !!props.game.question?.promptMime && !props.game.question.promptMime.startsWith('image/'))
const showJournal = ref(false)
const journalView = ref<'table' | 'cards'>('table')
const questionKind = computed(() => mediaKind(props.game.question?.promptMime))
const questionTitle = computed(() => (questionKind.value + 'вопрос').toLocaleLowerCase('ru').replace(/^./u, c => c.toLocaleUpperCase('ru')))
const reviewing = computed(() => props.game.phase === 'review')
const reading = computed(() => props.game.phase === 'reading')
const readingTimer = computed(() => host.value && reading.value && !props.game.paused && !playableQuestion.value && (time.value ?? 0) > 0)
const judging = computed(() => host.value && props.game.phase === 'answer')
watch([() => props.connected, () => props.game.paused, finishedPrompt], ([connected, paused, phase]) => {
  if (connected && !paused && phase === props.game.phaseId && reading.value) {
    // Keep completion until a snapshot confirms the phase changed. A reconnect
    // may need to repeat the same phase-scoped action after a lost frame.
    emit('command', 'phase.advance')
  }
})
const sharedRecording = computed(() => {
  const q = props.game.question
  return !!q?.promptPhoto && q.answerPhoto === q.promptPhoto && playableQuestion.value
})
const configuredCutoff = computed(() => sharedRecording.value ? props.game.question?.cutoffMs : null)
const promptCutoff = computed(() => reading.value && !fullPromptPlayback.value ? configuredCutoff.value : null)
const hostPromptMedia = computed(() => {
  const q = props.game.question
  return q?.promptPhoto && (!playableQuestion.value || reading.value || reviewing.value && sharedRecording.value) ? q.promptPhoto : null
})
const hostAnswerMedia = computed(() => {
  const q = props.game.question
  return q?.answerPhoto && !sharedRecording.value ? { id: q.answerPhoto, mime: q.answerMime } : null
})
const continueLabel = computed(() => questionKind.value === 'Аудио' ? 'Продолжить прослушивание' : 'Продолжить воспроизведение')
function mediaKind(mime?: string | null) {
  return mime?.startsWith('video/') ? 'Видео' : mime?.startsWith('audio/') ? 'Аудио' : mime?.startsWith('image/') ? 'Фото' : ''
}
function timecode(ms: number) {
  const second = Math.floor(ms / 1000)
  const fraction = String(ms % 1000).padStart(3, '0').replace(/0+$/, '')
  return Math.floor(second / 60) + ':' + String(second % 60).padStart(2, '0') + (fraction ? ',' + fraction : '')
}
const confirmAction = ref<'publish' | 'skip' | 'finish' | null>(null)
const answerVisible = ref(true)
const transferOpen = ref(false)
const turnRecipient = ref('')
const participants = computed(() => props.snapshot.players.filter(player => props.game.participants?.includes(player.id) ?? true))
const turnCandidates = computed(() => participants.value.filter(player => player.connected && player.id !== props.game.chooser))
const observing = computed(() => playerView.value && !!props.game.participants && !participants.value.some(player => player.id === props.snapshot.playerId))
function transferTurn() {
  if (!props.connected || !turnCandidates.value.some(player => player.id === turnRecipient.value)) return
  emit('command', 'turn.transfer', { player: turnRecipient.value })
  transferOpen.value = false
}
const catRecipient = ref('')
watch(() => props.game.phaseId, () => {
  catRecipient.value = ''
  answerVisible.value = true
  confirmAction.value = null
  transferOpen.value = false
})
watch(() => props.game.event?.nominee, (nominee) => { if (host.value) catRecipient.value = nominee ?? '' }, { immediate: true })
const canConfirmCat = computed(() => turnCandidates.value.some(player => player.id === catRecipient.value))
const lostCatRecipient = computed(() => {
  const id = props.game.catRecipient
  return host.value && props.game.paused && id && !participants.value.some(player => player.id === id && player.connected) ? id : null
})
const confirmationDetails = {
  publish: { title: 'Показать ответ всем?', body: 'Все участники увидят ответ и доступные вложения. Приём попыток по этому вопросу завершён.', button: 'Показать всем', command: 'answer.publish' },
  skip: { title: 'Пропустить вопрос?', body: 'Текущая попытка завершится без начисления. Ячейка будет отмечена как сыгранная.', button: 'Пропустить вопрос', command: 'board.skip' },
  finish: { title: 'Завершить игру досрочно?', body: 'Игра завершится с текущим счётом. Все участники увидят итоги партии.', button: 'Завершить игру', command: 'game.finish' },
}
function confirmCommand() {
  if (!confirmAction.value) return
  emit('command', confirmationDetails[confirmAction.value].command)
  confirmAction.value = null
}
const auctionProgress = computed(() => {
  if (remaining.value === null) return 0
  return Math.max(0, Math.min(100, remaining.value / (props.game.settings.buzz * 10)))
})
const clock = computed(() => time.value === null ? '' : Math.floor(time.value / 60) + ':' + String(time.value % 60).padStart(2,'0'))
const timerLabel = computed(() => props.game.phase === 'reading' ? 'Чтение вопроса'
  : props.game.phase === 'buzz' ? 'Приём сигналов'
  : time.value === null ? 'Ожидание решения' : 'Устный ответ')
const own = computed(() => props.snapshot.players.find(player => player.id === props.snapshot.playerId))
const finalStage = computed(() => props.game.finalRound?.stage)
const roundWrap = computed(() => host.value ? 'host-round' : display.value ? 'display-round' : 'player-game')

const journal = ref<JournalEntry[]>()
const journalFailed = ref(false)
const journalPageSize = 100
const journalLastPage = computed(() => Math.max(0, Math.ceil((props.game.journalCount ?? 0) / journalPageSize) - 1))
const journalSelectedPage = ref<number>()
const journalPage = computed(() => Math.min(journalLastPage.value, journalSelectedPage.value ?? journalLastPage.value))
const journalRetry = ref(0)
watch(showJournal, shown => { if (!shown) journalSelectedPage.value = undefined })
watch([showJournal, journalPage, () => props.game.journalCount, journalRetry], async ([shown, page], _, onCleanup) => {
  if (!shown || !host.value) return
  const request = new AbortController()
  onCleanup(() => request.abort())
  journalFailed.value = false
  journal.value = undefined
  try {
    const entries = await api<JournalEntry[]>('/rooms/' + props.snapshot.roomId + '/journal?offset=' + page * journalPageSize,
      undefined, 'GET', { signal: request.signal })
    if (!request.signal.aborted) journal.value = entries
  } catch { if (!request.signal.aborted) journalFailed.value = true }
})
const correction = ref({ player: '', recipient: '', amount: 100, reason: '' })
const correctionMode = ref<'add' | 'subtract' | 'transfer'>('add')
function applyCorrection() {
  const { player, recipient, amount, reason } = correction.value
  if (correctionMode.value === 'transfer') emit('command','score.transfer',{ from:player, to:recipient, amount, reason })
  else emit('command','score.adjust',{ player, delta:correctionMode.value === 'add' ? amount : -amount, reason })
  adjusting.value = false
}

const adjusting = ref(false)
const journalDelta = (delta: number) => delta > 0 ? '+' + delta : delta < 0 ? '−' + Math.abs(delta) : '—'
const roundCountLabel = computed(() => 'Раунд ' + props.game.round + ' из ' + props.game.rounds)
const roundSizeLabel = computed(() => {
  const rows = props.game.rows ?? []
  const topics = props.game.roundTopics ?? (rows.length || 4)
  const questions = props.game.roundQuestions ?? (rows.length ? rows.reduce((sum, row) => sum + row.cells.length, 0) : 20)
  return quantity(topics, 'тема', 'темы', 'тем') + ' · ' + quantity(questions, 'вопрос', 'вопроса', 'вопросов')
})
const playerBoardTitle = computed(() => props.game.phase === 'building' ? 'Открываем игровое поле'
  : props.game.phase === 'waiting' ? 'Ожидаем разрешения ведущего'
  : props.game.canChoose ? 'Ваш ход' : 'Выбирает ' + playerName(props.game.chooser))
const playerBoardHint = computed(() => props.game.phase === 'building' ? roundSizeLabel.value
  : props.game.phase === 'waiting' ? 'Первый выбор · ' + playerName(props.game.chooser)
  : props.game.canChoose ? 'Выберите тему и стоимость вопроса.' : 'Ожидайте выбора вопроса.')
const questionInfo = computed(() => {
  const question = props.game.question
  if (!question) return ''
  return [question.topic, question.points + ' очков'].filter(Boolean).join(' · ')
})
const playerName = (id: string | null) => props.snapshot.players.find(player => player.id === id)?.name ?? '—'
const remaining = computed(() => {
  const value = props.game.remainingMs
  if (value === null || props.game.paused) return value
  return Math.max(0, value - Math.max(0, now.value - props.receivedAt))
})
const time = computed(() => remaining.value === null ? null : Math.ceil(remaining.value / 1000))
const buzzProgress = computed(() => {
  if (time.value === null) return 0
  const total = props.game.phase === 'reading' ? props.game.settings.read
    : props.game.phase === 'answer' ? props.game.settings.answer : props.game.settings.buzz
  return Math.min(100, (time.value / total) * 100)
})
const results = computed(() => {
  const players = participants.value
  if (props.game.phase === 'final') return players
  const self = own.value
  if (playerBoard.value && self && players.includes(self)) return [self, ...players.filter(player => player.id !== self.id)]
  return [...players].sort((a, b) => points(b.id) - points(a.id))
})
function rosterSelected(id: string) {
  if (playerBoard.value) return id === props.snapshot.playerId
  const game = props.game
  if (finalStage.value) return (finalStage.value === 'themes' && game.finalRound?.turn === id) || game.finalRound?.revealed?.player === id
  return game.chooser === id || game.speaker === id
}
function finalStatus(id: string) {
  const final = props.game.finalRound
  if (!final) return ''
  if (final.stage === 'themes') return final.turn === id ? 'Исключает тему' : final.excluded?.some(item => item.player === id) ? 'Ход сделан' : ''
  if (final.stage === 'bets') return final.betReady.includes(id) ? 'Ставка принята' : 'Выбирает ставку'
  if (final.stage === 'answers') return final.answerReady.includes(id) ? 'Ответ принят' : 'Обдумывает ответ'
  const delta = final.reviewed?.[id]
  return delta !== undefined ? 'Учтено · ' + (delta > 0 ? '+' : '') + delta : final.revealed?.player === id ? 'Идёт разбор' : 'В очереди'
}
const finalSteps = ['themes', 'bets', 'answers', 'reveal'] as const
const finalStepLabels = ['Темы', 'Ставки', 'Вопрос', 'Разбор']
const finalIndex = computed(() => finalStage.value ? finalSteps.indexOf(finalStage.value) : -1)
const points = (id: string) => props.game.scores[id] ?? 0
const maximumBid = computed(() => props.game.event?.bidLimit ?? 0)
watch([() => props.game.remainingMs, () => props.game.paused, () => props.receivedAt], ([duration, paused, receivedAt], _, onCleanup) => {
  now.value = performance.now()
  if (paused || duration === null || now.value - receivedAt >= duration) return
  const tick = window.setInterval(() => {
    now.value = performance.now()
    if (now.value - receivedAt >= duration) window.clearInterval(tick)
  }, 100)
  onCleanup(() => window.clearInterval(tick))
}, { immediate: true })
</script>

<template>
  <PlayerRoundScreen v-if="playerView && (game.paused || game.event || game.question)" :game="game"
    :snapshot="snapshot" :connected="connected" :remaining="remaining" :error="error" @command="(type, payload) => emit('command', type, payload)"/>
  <section v-else-if="game.paused && !host" class="panel pause-stage">
    <span class="pause-symbol"><UiIcon name="pause"/></span><h1>Игра на паузе</h1><p>Ведущий приостановил игру.</p>
  </section>
  <div v-else-if="!game.paused && (['round','themes','roundComplete'].includes(game.phase))" class="round-wrap" :class="{ 'round-completion': host && game.phase === 'roundComplete', 'player-announcement': playerView }">
    <div v-if="host && game.phase !== 'roundComplete'" class="round-announcement-meta"><small>{{ snapshot.packName }}</small><small>{{ roundCountLabel }}</small></div>
    <div v-if="playerView" class="player-round-meta">
      <div class="player-score"><strong>{{ own?.name }}</strong><small>{{ scoreLabel(points(own?.id || '')) }}</small></div><small>{{ roundCountLabel }}</small>
    </div>
    <section class="panel announcement" :key="game.phaseId">
      <small>{{ game.phase === 'round' && host ? 'Начало раунда' : game.phase === 'themes' ? 'Раунд ' + game.round + ' · Темы' : snapshot.packName }}</small>
      <h1>{{ game.phase === 'roundComplete' ? 'Раунд ' + game.round + ' завершён' : game.phase === 'round' ? 'Раунд ' + game.round : 'Темы раунда' }}</h1>
      <p v-if="!display && game.phase === 'round'" class="round-size">{{ roundSizeLabel }}</p>
      <template v-if="playerView && game.phase === 'roundComplete'">
        <p>Сыграно {{ game.played ?? game.roundQuestions ?? 0 }} из {{ game.roundQuestions ?? 20 }} вопросов</p>
        <p class="firstTurn">Ожидаем промежуточных итогов.</p>
      </template>
      <p v-if="game.phase === 'round'" class="firstTurn">Первым выбирает <b>{{ playerName(game.chooser) }}</b></p>
      <div v-else-if="game.phase === 'themes'" class="topicCards"><b v-for="(row, i) in game.rows" :key="row.name" :style="{ '--i': i }">{{ row.name }}</b></div>
      <p v-if="host && game.phase === 'themes'" class="round-size">{{ roundSizeLabel }}</p>
    </section>
    <div v-if="host" class="hostRoundActions">
      <button :disabled="!connected" @click="emit('command','game.pause')">Ⅱ Пауза</button>
      <button :disabled="!connected" @click="emit('command', 'phase.advance')">{{ game.phase === 'roundComplete' ? 'Промежуточный итог →' : game.phase === 'round' ? 'К темам →' : 'Открыть поле →' }}</button>
    </div>
  </div>
  <section v-else class="round-game" :class="[roundWrap, { 'player-board': playerBoard, 'player-final': playerView && game.phase === 'final', 'host-final-review': hostFinalReview, 'round-summary-screen': game.phase === 'roundSummary', 'finished-screen': game.phase === 'finished' }]">
    <div class="round-title" :class="{ 'player-round-meta': playerBoard }">
      <div v-if="!playerView"><small>{{ snapshot.packName }}<template v-if="game.phase === 'roundSummary'"> · {{ roundCountLabel }}</template></small><h1>{{ game.phase === 'finished' ? 'Итоги игры' : game.phase === 'final' ? 'Финал' : game.phase === 'roundSummary' ? 'Промежуточный итог' : 'Раунд ' + game.round + ' из ' + game.rounds }}</h1></div>
      <div v-else class="player-score"><strong>{{ own?.name }}</strong><small>{{ scoreLabel(points(own?.id || '')) }}</small></div>
      <span v-if="!connected" class="status">Соединение восстанавливается…</span>
      <small v-else-if="observing">Наблюдаете за партией</small>
      <button v-else-if="game.phase === 'finished' && host" @click="emit('lobby')">В лобби</button>
      <div v-else-if="finalStage && host" class="final-steps"><span v-for="(label, index) in finalStepLabels" :key="label" :class="{ active: finalIndex === index, done: index < finalIndex }"><template v-if="index < finalIndex">✓ </template>{{ label }}</span></div>
      <span v-else-if="host && game.phase === 'answer' && !game.paused" class="status">Отвечает <strong>{{ playerName(game.speaker) }}</strong></span>
      <span v-else-if="(game.phase === 'field' || host && game.question) && !playerView" class="status">Выбирает <strong>{{ playerName(game.chooser) }}</strong></span>
      <small v-else-if="playerView">{{ game.phase === 'final' ? 'Финал' : game.phase === 'finished' ? 'Партия завершена' : roundCountLabel }}</small>
    </div>
    <h1 v-if="playerView && game.phase === 'finished'" class="player-result-title">Итоги игры</h1>
    <h1 v-if="playerView && game.phase === 'roundSummary'" class="player-result-title">Промежуточный итог</h1>
    <div v-if="host && game.paused" class="host-pause-banner" role="status">
      <span><UiIcon name="pause"/></span><div><strong>Игра на паузе</strong><small>{{ game.phase === 'field' ? 'Доступны изменение счёта и передача хода.' : 'Доступно изменение счёта.' }}</small></div>
    </div>
    <Results v-if="game.phase === 'finished'" :players="participants" :game="game" />
    <RoundSummary v-else-if="game.phase === 'roundSummary'" :players="results" :game="game">
      <div v-if="host" class="host-actions"><button class="primary" :disabled="!connected || game.paused" @click="emit('command','phase.advance')">{{ game.round === game.rounds ? 'К финалу →' : 'Начать следующий раунд →' }}</button></div>
    </RoundSummary>
    <div v-else class="columns round-columns" :class="{ 'player-round': playerView, 'question-active': playerView && game.question }">
      <aside class="game-roster">
        <component :is="collapsibleRoster ? PlayerRoster : 'details'" v-bind="collapsibleRoster ? { count: String(results.length), label: 'Игроки и очки' } : { open: host || wideScreen }">
          <summary v-if="!collapsibleRoster">Игроки <small>{{ results.length }}<template v-if="host"> / {{ snapshot.playerLimit ?? DEFAULT_PLAYER_LIMIT }}</template></small></summary>
          <ol class="players round-roster">
            <li v-for="player in results" :key="player.id" :class="{ selected: rosterSelected(player.id) }">
              <span>
                <span v-if="playerBoard" class="player-avatar" aria-hidden="true">{{ player.name.slice(0, 1).toUpperCase() }}</span>
                <span v-else-if="game.finalRound?.betReady.includes(player.id) && game.finalRound.stage === 'bets' || game.finalRound?.answerReady.includes(player.id) && game.finalRound.stage === 'answers'" class="ready-check" aria-label="Готово">✓</span>
                <span v-else-if="finalStage" class="player-avatar">{{ player.name.slice(0,1).toUpperCase() }}</span>
                <span v-else-if="!player.connected" class="offline" aria-label="Нет соединения" title="Нет соединения">○</span>
                <span :class="{ 'final-roster-name': finalStage }">{{ player.name }}<small v-if="finalStage && finalStatus(player.id)">{{ finalStatus(player.id) }}</small></span>
                <span v-if="playerBoard && !player.connected" class="offline" aria-label="Нет соединения" title="Нет соединения">○</span>
              </span>
              <b>{{ points(player.id) }}</b>
            </li>
          </ol>
        </component>
      </aside>
      <section v-if="game.paused && !game.question && !['field','building','waiting'].includes(game.phase)" class="game-board">
        <p>Игра приостановлена.</p>
        <button v-if="host && ['cat','auction'].includes(game.phase)" type="button" :disabled="!connected" @click="confirmAction = 'skip'">Пропустить вопрос</button>
      </section>
      <FinalRound v-else-if="game.finalRound" :final="game.finalRound" :snapshot="snapshot" :connected="connected" :remaining="remaining"
        @command="(type, payload) => emit('command', type, payload)" />
      <div v-else-if="['field','building','waiting'].includes(game.phase)" class="game-board" :class="{ building: game.phase === 'building' }">
        <div v-if="playerBoard" class="player-field-head">
          <small class="player-kicker" role="status">{{ playerBoardTitle }}</small><h2>Игровое поле</h2><p>{{ playerBoardHint }}</p>
        </div>
        <div v-else class="game-panel-head"><h2>Игровое поле</h2><small>{{ game.phase === 'building' ? 'Открываем игровое поле' : game.phase === 'waiting' ? 'Ожидаем разрешения ведущего' : (game.played ?? 0) + ' / 20 сыграно' }}</small></div>
        <div v-for="(row, i) in game.rows" :key="row.name" class="game-row" :style="{ '--row-index': i }">
          <strong>{{ row.name }}</strong>
          <button v-for="(cell, j) in row.cells" :key="j" :disabled="!connected || game.paused || !game.canChoose || cell.used"
            :aria-label="row.name + ', ' + cell.points" @click="emit('command', 'board.choose', { row: i, column: j })">{{ cell.used ? '—' : cell.points }}</button>
        </div>
        <div v-if="host && game.phase === 'waiting'" class="host-actions"><button class="primary" :disabled="!connected || game.paused" @click="emit('command','phase.advance')">Разрешить выбор</button></div>
      </div>
      <article v-else-if="game.event" class="live-question special-event" :class="{ 'host-event': host }">
        <div class="game-panel-head"><h2>Особое событие</h2><small>{{ game.played ?? 0 }} / 20 сыграно</small></div>
        <div class="question-meta"><span>{{ game.event.topic }}　/　{{ game.event.points }} очков</span><span v-if="game.phase === 'cat' && host">Передаёт <b>{{ playerName(game.chooser) }}</b></span><span v-else-if="clock">До конца торгов　<b>{{ clock }}</b></span></div>
        <div v-if="game.phase === 'auction' && clock" class="timer-track auction-timer" role="progressbar" aria-label="До конца торгов" :aria-valuenow="Math.round(auctionProgress)"><i :style="{width:auctionProgress+'%'}"></i></div>
        <h3>{{ game.phase === 'cat' ? 'Кот в мешке' : 'Аукцион' }}</h3>
        <template v-if="game.phase === 'cat'">
          <p class="muted">{{ playerName(game.chooser) }} выбирает, кому передать вопрос.</p>
          <div class="cat-handoff"><div><small>От кого</small><strong>{{ playerName(game.chooser) }}</strong></div><UiIcon name="arrow"/><div><small>Кому</small><strong>{{ catRecipient ? playerName(catRecipient) : 'Ожидаем выбор' }}</strong></div></div>
          <template v-if="game.event.canAssign">
            <div class="cat-options" :class="{ 'player-cards': host }" role="group" aria-label="Кому передать вопрос">
              <button v-for="player in participants" :key="player.id" type="button"
                :class="{ 'player-card': host, highlighted: host && catRecipient === player.id, current: !host && catRecipient === player.id }"
                :aria-pressed="catRecipient === player.id" :disabled="!connected || !player.connected || player.id === game.chooser"
                @click="catRecipient = player.id">
                <template v-if="host">
                  <small>{{ player.name }}</small>
                  <strong>{{ player.id === game.chooser ? 'Передаёт вопрос' : points(player.id) + ' очк.' }}<UiIcon v-if="catRecipient === player.id" name="check"/></strong>
                </template>
                <template v-else>
                  <strong>{{ player.name }}</strong><small>{{ player.id === game.chooser ? 'передаёт' : catRecipient === player.id ? '✓ выбран' : points(player.id) + ' очк.' }}</small>
                </template>
              </button>
            </div>
            <div class="host-actions cat-actions">
              <div v-if="host"><small>Получатель</small><strong>{{ catRecipient ? playerName(catRecipient) : '—' }}</strong></div>
              <button v-if="host && !turnCandidates.length" class="primary" :disabled="!connected" @click="emit('command','phase.advance')">Открыть как обычный вопрос</button>
              <button v-else class="primary" :disabled="!connected || !canConfirmCat" @click="emit('command','cat.assign',{ player: catRecipient })">Подтвердить передачу</button>
              <button v-if="host" :disabled="!connected" @click="confirmAction = 'skip'">Пропустить вопрос</button>
            </div>
          </template>
        </template>
        <template v-else>
          <p v-if="host" class="auction-help muted">Игроки сами выбирают сумму повышения.</p>
          <div class="auction-body">
            <div class="top-bid"><small>Текущая ставка</small><strong>{{ game.event.top?.[1] ?? game.event.points }}</strong><p>{{ game.event.top ? playerName(game.event.top[0]) : 'Ожидаем первую ставку' }}</p></div>
            <div class="bid-history"><h4>Ход торгов</h4><ol><li v-for="([id, bid], index) in game.event.bids ?? (game.event.top ? [game.event.top] : [])" :key="index"><small>{{ String(index + 1).padStart(2, '0') }}</small><span>{{ playerName(id) }}</span><strong>{{ bid }}</strong></li></ol></div>
          </div>
          <form v-if="game.event.canBid && maximumBid >= (game.event.top ? game.event.top[1] + 1 : game.event.points)" class="bid-form" @submit.prevent="emit('command','auction.bid',{ amount })">
            <label>Ваша ставка<input v-model.number="amount" type="number" required :min="game.event.top ? game.event.top[1] + 1 : game.event.points" :max="maximumBid"></label>
            <button class="primary" :disabled="!connected">Поставить</button>
          </form>
          <div v-if="host" class="host-actions"><button class="primary" :disabled="!connected" @click="emit('command','phase.advance')">Закрыть торги</button></div>
        </template>
      </article>
      <article v-else-if="game.question" class="live-question" :class="{ 'host-question': host, 'player-question': playerView }">
        <div v-if="host || display" class="game-panel-head">
          <h2>{{ !host && reviewing && game.publicAnswer ? 'Ответ' : host && questionKind && reading ? questionTitle : 'Вопрос' }}</h2>
          <small>{{ game.played ?? 0 }} / {{ game.roundQuestions ?? 20 }} сыграно</small>
        </div>
        <div v-if="!playerView && !game.paused && !reading && clock" class="linear-timer">
          <div><small>{{ timerLabel }}</small><strong>{{ clock }}</strong></div><div class="timer-track"><i :style="{width:buzzProgress+'%'}"></i></div>
        </div>
        <div class="question-layout-live" :class="{ 'has-rail': readingTimer || judging, 'is-reading': readingTimer, 'is-judging': judging }">
          <div class="question-stack">
            <section class="question-stage" :class="{ 'media-prompt': host && !!hostPromptMedia }">
              <div class="question-meta">
                <template v-if="host && game.question.topic"><span>{{ game.question.topic }}</span><span aria-hidden="true">/</span></template>
                <span>{{ !host && game.question.topic ? game.question.topic + ' / ' : '' }}{{ game.question.points }} очков</span>
              </div>
              <h3>{{ !host && game.publicAnswer && game.question.answer || game.question.prompt }}</h3>
              <MediaView v-if="!host && game.question.promptPhoto && !game.publicAnswer && !playableQuestion"
                :src="mediaPath(snapshot,game.question.promptPhoto)" :mime="game.question.promptMime" label="Медиа вопроса" />
              <p v-else-if="playableQuestion && reading && !host">Запись воспроизводится у ведущего.</p>
              <MediaView v-if="!host && game.publicAnswer && game.question.answerPhoto" :src="mediaPath(snapshot,game.question.answerPhoto)" :mime="game.question.answerMime" label="Медиа ответа" />
            </section>
            <HostQuestionMedia v-if="host && hostPromptMedia" v-model:reduced="promptReduced"
              :key="playableQuestion ? game.phaseId + ':' + continueRecording : hostPromptMedia" :idle="reviewing && sharedRecording && !continueRecording"
              :src="mediaPath(snapshot, hostPromptMedia)" :mime="game.question.promptMime" side="вопрос" :context="questionInfo"
              :caption="reviewing && sharedRecording ? 'Запись вопроса' : playableQuestion ? (promptCutoff ? 'Фрагмент вопроса' : 'Полный вопрос') : undefined"
              :timecode="promptCutoff ? timecode(promptCutoff) : undefined"
              :full-label="reviewing && sharedRecording && !continueRecording ? continueLabel : reading && promptCutoff ? 'Отключить таймкод' : undefined"
              :connected="connected" :reading="reading" :paused="game.paused"
              :position="reviewing ? (configuredCutoff ?? 0) / 1000 : mediaPosition"
              :autoplay="reviewing ? continueRecording : game.settings.autoplay && playableQuestion" :cutoff-ms="promptCutoff"
              @position="mediaPosition = $event" @full="reviewing ? continueRecording = true : fullPromptPlayback = true" @skip="confirmAction = 'skip'"
              @advance="emit('command','phase.advance')"
              @ended="reading && (finishedPrompt = game.phaseId)" />
            <p v-if="display && game.phase === 'answer'" class="display-speaker">Отвечает <strong>{{ playerName(game.speaker) }}</strong></p>
            <div v-if="game.verdict" class="verdict" :class="{good:game.verdict.correct, 'host-verdict': host}">
              <div><strong>{{ playerName(game.verdict.player) }} · {{ game.verdict.correct ? 'Верно' : 'Неверно' }}</strong><small v-if="host">{{ game.verdict.correct ? 'Выбирает следующий вопрос' : game.phase === 'buzz' ? 'Приём сигналов открыт для остальных' : 'Попытка завершена' }}</small></div>
              <div><strong>{{ game.verdict.delta > 0 ? '+' : game.verdict.delta < 0 ? '−' : '' }}{{ Math.abs(game.verdict.delta) }}</strong><small v-if="host">Счёт {{ points(game.verdict.player) }}</small></div>
            </div>
            <section v-if="host" class="host-answer" :class="{ 'with-media': answerVisible && hostAnswerMedia }">
              <div class="answer-toolbar">
                <button class="icon-button answer-eye" :title="answerVisible ? 'Скрыть ответ' : 'Показать ответ'" :aria-label="answerVisible ? 'Скрыть ответ' : 'Показать ответ'" :aria-pressed="answerVisible" @click="answerVisible = !answerVisible"><UiIcon :name="answerVisible ? 'eye' : 'eyeOff'"/></button>
                <div class="answer-private"><small>Ответ для ведущего</small><strong>{{ answerVisible ? game.question.answer : 'Скрыт' }}</strong></div>
                <button v-if="game.phase === 'reading' && !game.paused" :disabled="!connected" @click="emit('command','phase.advance')">Открыть приём сигналов</button>
                <button v-if="game.phase === 'review' && !game.paused" :disabled="!connected" @click="emit('command','phase.advance')">К полю →</button>
                <button v-if="game.phase === 'review' && !game.publicAnswer && !game.paused" class="icon-button" title="Показать ответ всем" aria-label="Показать ответ всем" :disabled="!connected" @click="confirmAction = 'publish'"><UiIcon name="share"/></button>
                <button v-if="['reading','buzz','answer'].includes(game.phase)" class="icon-button" title="Пропустить вопрос" aria-label="Пропустить вопрос" :disabled="!connected" @click="confirmAction = 'skip'"><UiIcon name="skip"/></button>
              </div>
              <div v-if="lostCatRecipient" class="host-actions">
                <label>{{ playerName(lostCatRecipient) }} отключился
                  <select v-model="catRecipient" :disabled="!connected || !turnCandidates.length">
                    <option value="" disabled>Выберите другого получателя</option>
                    <option v-for="player in turnCandidates" :key="player.id" :value="player.id">{{ player.name }}</option>
                  </select>
                </label>
                <button v-if="turnCandidates.length" :disabled="!connected || !canConfirmCat" @click="emit('command','cat.assign',{ player:catRecipient })">Сменить получателя</button>
              </div>
              <HostQuestionMedia v-if="answerVisible && hostAnswerMedia" v-model:reduced="answerReduced"
                :src="mediaPath(snapshot, hostAnswerMedia.id)" :mime="hostAnswerMedia.mime"
                side="ответ" :context="questionInfo" :connected="connected" :paused="game.paused" caption="Медиа ответа" />
            </section>
          </div>
          <div v-if="host" class="question-rail">
            <Transition name="reading-rail">
              <section v-if="readingTimer" class="timer-rail"><small>Чтение вопроса</small><div class="clock-ring" :style="{ '--remaining': buzzProgress + '%' }"><strong>{{ clock }}</strong></div></section>
            </Transition>
            <section v-if="judging" class="decision-rail">
              <div class="decision-player"><small>Отвечает</small><strong>{{ playerName(game.speaker) }}</strong><span>{{ points(game.speaker || '') }} очков</span></div>
              <div class="decision-actions"><button class="accept-answer" :disabled="!connected" @click="emit('command','answer.judge',{correct:true})"><UiIcon name="check"/> Верно <b>+{{ game.question.points }}</b></button>
              <button class="reject-answer" :disabled="!connected" @click="emit('command','answer.judge',{correct:false})"><UiIcon name="close"/> Неверно <b>{{ game.settings.penalty ? '−' + game.question.points : '0' }}</b></button></div>
            </section>
          </div>
        </div>
        <section v-if="host && game.signalOrder?.length" class="signal-order">
          <div class="section-heading"><h3 id="signal-order-title">Порядок сигналов</h3><small>По времени получения</small></div>
          <table aria-labelledby="signal-order-title"><tbody>
            <tr v-for="([id, delay], index) in game.signalOrder" :key="id">
              <td>{{ String(index + 1).padStart(2, '0') }}</td><th scope="row">{{ playerName(id) }}</th><td>{{ index === 0 ? 'Первый сигнал' : '+' + (delay / 1000).toLocaleString('ru-RU', { minimumFractionDigits: 3, maximumFractionDigits: 3 }) + ' с' }}</td>
            </tr>
          </tbody></table>
          <small v-if="game.signalMissing?.length">Без сигнала · {{ game.signalMissing.map(playerName).join(', ') }}</small>
          <small v-else-if="game.signalMissing === null">Принимаем сигналы, отправленные до блокировки…</small>
        </section>
      </article>
    </div>
    <UiDialog v-if="host && adjusting" title="Управление очками" class="score-dialog" @close="adjusting = false">
      <div class="segmented score-modes">
        <button :aria-pressed="correctionMode === 'add'" @click="correctionMode = 'add'">Начислить</button>
        <button :aria-pressed="correctionMode === 'subtract'" @click="correctionMode = 'subtract'">Снять</button>
        <button :aria-pressed="correctionMode === 'transfer'" @click="correctionMode = 'transfer'">Передать</button>
      </div>
      <form id="score-form" class="edit" @submit.prevent="applyCorrection">
        <label>Игрок<select v-model="correction.player" required @change="correction.recipient = ''"><option value="" disabled>Выберите игрока</option><option v-for="player in participants" :key="player.id" :value="player.id">{{ player.name }}</option></select></label>
        <label v-if="correctionMode === 'transfer'">Получатель<select v-model="correction.recipient" required><option value="" disabled>Выберите игрока</option>
          <option v-for="player in participants.filter(p=>p.id !== correction.player)" :key="player.id" :value="player.id">{{ player.name }}</option>
        </select></label>
        <label>Количество очков<input v-model.number="correction.amount" type="number" min="1" max="100000" required></label>
        <label>Причина<input v-model.trim="correction.reason" maxlength="120" placeholder="Уточнение результата" required></label>
      </form>
      <template #actions><button @click="adjusting = false">Отмена</button><button class="primary" form="score-form" :disabled="!connected">Применить</button></template>
    </UiDialog>
    <UiDialog v-if="host && showJournal" title="Журнал игры" class="journal-dialog" :wide="journalView === 'table'" @close="showJournal = false">
      <template #tools>
        <button class="icon-button" :aria-label="journalView === 'table' ? 'Показать списком' : 'Показать таблицей'" :title="journalView === 'table' ? 'Показать списком' : 'Показать таблицей'" @click="journalView = journalView === 'table' ? 'cards' : 'table'"><UiIcon :name="journalView === 'table' ? 'list' : 'grid'"/></button>
      </template>
      <div v-if="journal?.length" class="journal-content">
        <table v-if="journalView === 'table'" class="journal-table">
          <thead><tr><th scope="col">Игрок</th><th scope="col">Действие</th><th scope="col">Очки</th></tr></thead>
          <tbody><tr v-for="(item,i) in journal" :key="i"><th scope="row">{{ playerName(item.player) }}</th><td>{{ item.reason }}</td><td>{{ journalDelta(item.delta) }}</td></tr></tbody>
        </table>
        <ol v-else class="journal-cards"><li v-for="(item,i) in journal" :key="i">
          <div><small v-if="item.round">Раунд {{ item.round }}</small><strong>{{ item.reason }}</strong><small>{{ item.from ? playerName(item.from) + ' → ' : '' }}{{ playerName(item.player) }}</small></div><b v-if="item.delta">{{ journalDelta(item.delta) }}</b>
        </li></ol>
      </div>
      <p v-else-if="journalFailed" role="alert">Не удалось открыть журнал. <button @click="journalRetry++">Повторить</button></p><p v-else>{{ journal ? 'Действий пока нет.' : 'Открываем журнал…' }}</p>
      <template #actions>
        <template v-if="journalLastPage">
          <button :disabled="journalPage === 0" @click="journalSelectedPage = journalPage - 1">Раньше</button>
          <small>{{ journalPage + 1 }} / {{ journalLastPage + 1 }}</small>
          <button :disabled="journalPage === journalLastPage" @click="journalSelectedPage = journalPage + 1">Позже</button>
        </template>
        <button @click="showJournal = false">Закрыть</button>
      </template>
    </UiDialog>
    <UiDialog v-if="host && transferOpen" title="Передача хода" class="transfer-dialog" @close="transferOpen = false">
      <div class="turn-transfer">
        <div><p>Сейчас выбирает</p><div class="turn-source"><span class="player-avatar" aria-hidden="true">{{ playerName(game.chooser).slice(0,1) }}</span><strong>{{ playerName(game.chooser) }}</strong></div></div>
        <UiIcon name="arrow"/>
        <label>Следующим выбирает<select v-model="turnRecipient" :class="{ chosen: turnRecipient }"><option value="" disabled>Выберите игрока</option><option v-for="player in turnCandidates" :key="player.id" :value="player.id">{{ player.name }}</option></select></label>
      </div>
      <template #actions><button @click="transferOpen = false">Отмена</button><button class="primary" :disabled="!connected || !turnCandidates.some(player => player.id === turnRecipient)" @click="transferTurn">Передать ход</button></template>
    </UiDialog>
    <UiDialog v-if="host && confirmAction" :title="confirmationDetails[confirmAction].title" class="host-summary-dialog" @close="confirmAction = null">
      <div class="dialog-summary inline">
        <strong>{{ confirmAction === 'finish' ? snapshot.packName : questionInfo || game.event?.topic }}</strong>
        <small>{{ confirmAction === 'publish' ? 'Общий экран и устройства игроков' : roundCountLabel }}</small>
      </div>
      <p>{{ confirmationDetails[confirmAction].body }}</p>
      <template #actions><button @click="confirmAction = null">Отмена</button><button :class="confirmAction === 'publish' ? 'primary' : 'danger'" :disabled="!connected" @click="confirmCommand">{{ confirmationDetails[confirmAction].button }}</button></template>
    </UiDialog>
    <div v-if="error || (host && game.phase !== 'finished')" class="lobby-foot round-toolbar">
      <p v-if="error" role="alert" class="error">{{ error }}</p>
      <template v-if="host && game.phase !== 'finished'">
        <button :disabled="!connected" @click="adjusting = !adjusting">± Очки</button>
        <button :disabled="!connected || game.phase !== 'field' || !turnCandidates.length" @click="turnRecipient = ''; transferOpen = true">Передать ход</button>
        <button @click="showJournal = !showJournal">Журнал</button>
        <button :disabled="!connected" class="danger" @click="confirmAction = 'finish'">Завершить игру</button>
        <small v-if="offlineReadingRecipient" role="status">{{ offlineReadingRecipient.name }} вне сети. Можно дождаться игрока или пропустить вопрос.</small>
        <button class="pause-action" :disabled="!connected || !!offlineReadingRecipient" @click="emit('command','game.pause')"><UiIcon :name="game.paused ? 'play' : 'pause'"/> {{ game.paused ? 'Продолжить' : 'Пауза' }}</button>
      </template>
    </div>
  </section>
</template>
