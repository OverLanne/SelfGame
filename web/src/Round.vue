<script setup lang="ts">
import StyledText from './StyledText'
import SignalClock from './SignalClock.vue'
import DeckCard from './DeckCard.vue'
import DeckLayers from './DeckLayers.vue'
import { useDeckMotion, readTiming } from './useDeckMotion'
import PlayerStatus from './PlayerStatus.vue'
import UiToast from './UiToast.vue'
import SignalOrder from './SignalOrder.vue'
import PlayerIdentity from './PlayerIdentity.vue'
import SpecialQuestionToast from './SpecialQuestionToast.vue'
import { topToastRegion } from './toastRegion'
import SpecialIntro from "./SpecialIntro.vue"
import QuestionPreparation from "./QuestionPreparation.vue"
import WarmupDecks from "./WarmupDecks.vue"
import ConnectionDot from './ConnectionDot.vue'
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { api, DEFAULT_PLAYER_LIMIT, mediaPath, type GameView, type JournalEntry, type PlaybackState, type Snapshot } from './api'
import SpeakerToast from './SpeakerToast.vue'
import DisplayStage from './DisplayStage.vue'
import FinalRound from './FinalRound.vue'
import Results from './Results.vue'
import RoundSummary from './RoundSummary.vue'
import HostQuestionMedia from './HostQuestionMedia.vue'
import UiDialog from './UiDialog.vue'
import UiIcon from './UiIcon.vue'
import PlayerRoster from './PlayerRoster.vue'
import PlayerRoundScreen from './PlayerRoundScreen.vue'
import { quantity } from './gameLabels'

const props = defineProps<{ snapshot: Snapshot; game: GameView; connected: boolean; buzzSent: boolean; receivedAt: number; playerRoundScreen: boolean; playerBoard: boolean }>()
const emit = defineEmits<{ command: [type: string, payload?: object, phaseId?: string]; lobby: [] }>()
let activeCell: GameView['boardPosition']
const lastCell = ref<GameView['boardPosition']>()
watch(() => props.game.phase, (phase, old) => {
  if (phase !== 'field') lastCell.value = undefined
  if (phase === 'field' && old === 'review') lastCell.value = activeCell
})
watch(() => props.game.boardPosition, value => { if (value) activeCell = value }, { immediate: true })
const closing = useDeckMotion(() => props.game)
const host = computed(() => props.snapshot.role === 'host')
const canAdvanceAnnouncement = computed(() => host.value && props.connected && !props.game.paused
  && ['round', 'themes', 'roundComplete'].includes(props.game.phase))
function advanceAnnouncement(event: MouseEvent | KeyboardEvent) {
  if (!canAdvanceAnnouncement.value || event.defaultPrevented || document.querySelector('dialog[open]')) return
  const control = event.target instanceof Element && event.target.closest(
    'button, a[href], input, select, textarea, label, summary, [contenteditable], [role="button"], [role="link"]',
  )
  if (event instanceof KeyboardEvent) {
    if (control || event.repeat || event.isComposing || event.ctrlKey || event.altKey || event.metaKey
      || !['Enter', ' ', 'ArrowRight'].includes(event.key)) return
  } else if (control || event.detail > 1) return
  event.preventDefault()
  emit('command', 'phase.advance')
}
onMounted(() => {
  desktop.addEventListener('change', updateViewport)
  document.addEventListener('visibilitychange', updateVisibility)
  document.addEventListener('click', advanceAnnouncement)
  document.addEventListener('keydown', advanceAnnouncement)
})
onUnmounted(() => {
  desktop.removeEventListener('change', updateViewport)
  document.removeEventListener('visibilitychange', updateVisibility)
  document.removeEventListener('click', advanceAnnouncement)
  document.removeEventListener('keydown', advanceAnnouncement)
})
const display = computed(() => props.snapshot.role === 'display')
const offlineReadingRecipient = computed(() => props.game.paused && props.game.readingRecipient
  && props.snapshot.players.find(player => player.id === props.game.readingRecipient && !player.connected))
const answerRace = computed(() => (host.value || display.value) && props.game.phase === 'answer'
  && !props.game.publicAnswer && props.game.signalOrder?.length
  ? props.game.phaseId : null)
const firstSignalVisible = ref(false)
const showFirstSignal = computed(() => !props.game.paused && firstSignalVisible.value)
const showSignalCards = computed(() => display.value && showFirstSignal.value)
watch(answerRace, (race, _, onCleanup) => {
  firstSignalVisible.value = !!race
  if (!race) return
  const timeout = window.setTimeout(() => { firstSignalVisible.value = false }, 6000)
  onCleanup(() => window.clearTimeout(timeout))
}, { immediate: true })
const intro = computed(() => props.game.phase === 'preparing' && !props.game.paused ? props.game.specialIntro : undefined)
const showSpecialNotice = computed(() => !intro.value && !props.game.paused && !props.game.verdict &&
  (!!props.game.riskFree && props.game.phase !== 'review' ||
    !!props.game.auctionResult && ['preparing', 'reading'].includes(props.game.phase)))
const speakerNotice = computed(() => {
  const game = props.game
  if (!(host.value || display.value) || game.paused) return null
  const revealed = game.finalRound?.revealed
  if (game.phase === 'final' && game.finalRound?.stage === 'reveal' && revealed) {
    const player = playerName(revealed.player)
    if (revealed.delta === null) return { kind: 'review' as const, player }
    const correct = revealed.correct ?? revealed.delta >= 0
    return { kind: correct ? 'correct' as const : 'incorrect' as const, player, delta: revealed.delta }
  }
  if (!game.question || display.value) return null
  if (game.phase === 'answer' && (host.value || !game.publicAnswer) && game.speaker) {
    const first = showFirstSignal.value && game.signalOrder?.[0]?.[0]
    return { kind: first ? 'signal' as const : 'speaker' as const, player: playerName(first || game.speaker) }
  }
  if (game.verdict && (game.phase === 'review' || game.phase === 'buzz')) {
    const { correct, player, delta } = game.verdict
    return {
      kind: correct ? 'correct' as const : 'incorrect' as const,
      player: playerName(player),
      delta,
      detail: host.value && game.phase === 'buzz' ? 'Приём сигналов открыт для остальных' : undefined,
    }
  }
  return null
})
const displayStatus = computed(() => {
  const game = props.game
  if (game.paused) return 'Пауза'
  switch (game.phase) {
    case 'building': return 'Открываем игровое поле'
    case 'waiting': return 'Ожидаем разрешения ведущего'
    case 'cat': return 'Выбор получателя'
    case 'auction': return 'Торги открыты'
    case 'preparing': return game.specialIntro || game.riskFree ? '' : game.displaySelection?.recipient ? 'Вопрос передан' : 'Подготовка к чтению'
    case 'field': return 'Выбирает ' + (game.chooser ? playerName(game.chooser) : props.snapshot.hostName)
    case 'reading': return 'Чтение вопроса'
    case 'buzz': return 'Приём сигналов открыт'
    case 'answer': return game.publicAnswer ? 'Разбор вопроса' : 'Устный ответ'
    case 'review': return game.publicAnswer ? 'Ответ открыт' : 'Разбор вопроса'
    default: return ''
  }
})
const playerView = computed(() => props.snapshot.role === 'player')
const hostFinalReview = computed(() => host.value && props.game.finalRound?.stage === 'reveal')
const desktop = matchMedia('(min-width: 641px)')
const wideScreen = ref(desktop.matches)
const visible = ref(!document.hidden)
function updateViewport() { wideScreen.value = desktop.matches }
function updateVisibility() { visible.value = !document.hidden }
const now = ref(performance.now())
const promptReduced = ref(false)
const answerReduced = ref(false)
const fullPromptPlayback = ref(false)
const continueRecording = ref(false)
const finishedPrompt = ref<string>()
watch([() => props.game.phaseId, () => props.game.publicAnswer], () => {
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
const readingTimer = computed(() => host.value && reading.value && !props.game.paused && !playableQuestion.value && remaining.value !== null)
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
const answerRecording = computed(() => sharedRecording.value && (reviewing.value || props.game.publicAnswer))
const configuredCutoff = computed(() => props.game.question?.cutoffMs)
const showingPrompt = computed(() => !props.game.publicAnswer && (reading.value || !!props.game.riskFree && judging.value))
const promptCutoff = computed(() => showingPrompt.value && !fullPromptPlayback.value ? configuredCutoff.value : null)
const hostPromptMedia = computed(() => {
  const q = props.game.question
  return q?.promptPhoto && (!playableQuestion.value || showingPrompt.value || answerRecording.value) ? q.promptPhoto : null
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
function sharePlayback(asset: string, answer: boolean) {
  // A private preview may unmount after publication. Never send its last position.
  if (answer !== props.game.publicAnswer) return
  const phaseId = props.game.phaseId
  return (state: PlaybackState) => {
    if (!props.game.paused && props.game.phaseId === phaseId && answer === props.game.publicAnswer)
      emit('command', 'media.playback', { asset, answer, ...state, full: !answer && fullPromptPlayback.value }, phaseId)
  }
}
const publicVisual = computed(() => {
  const q=props.game.question
  return props.game.publicAnswer ? q?.answerPhoto && !q.answerMime?.startsWith('audio/')
    : q?.promptPhoto && !q.promptMime?.startsWith('audio/')
})
const replacement = computed(() => (reading.value || props.game.riskFree) ? props.game.replacement : undefined)
const showQuestionTools = computed(() => host.value && props.game.question && !props.game.finalRound &&
  !props.game.event && props.game.phase !== 'preparing' && !!(publicVisual.value || replacement.value))
function expandMedia(expanded:boolean) {
  emit('command','media.expand',{answer:props.game.publicAnswer,expanded})
}
const promptBroadcast = computed(() => hostPromptMedia.value ? sharePlayback(hostPromptMedia.value, answerRecording.value) : undefined)
const answerBroadcast = computed(() => hostAnswerMedia.value ? sharePlayback(hostAnswerMedia.value.id, true) : undefined)
const showPrompt = computed(() => props.game.publicAnswer && !props.game.question?.options?.length && !props.game.question?.explanation)
const privateAnswer = ref<boolean>()
const privatePrompt = ref(true)
const questionKey = computed(() => {
  const { question, round, boardPosition } = props.game
  if (!question) return null
  return JSON.stringify([props.snapshot.roomId, round, boardPosition?.row, boardPosition?.column,
    question.prompt, question.promptPhoto, question.promptStartMs, question.cutoffMs])
})
watch(questionKey, () => {
  privateAnswer.value = undefined
  privatePrompt.value = true
})
const answerVisible = computed({
  get: () => showPrompt.value ? privatePrompt.value :
    privateAnswer.value ?? (props.game.publicAnswer || !props.game.question?.options?.length),
  set: (visible: boolean) => {
    if (showPrompt.value) privatePrompt.value = visible
    else privateAnswer.value = visible
  },
})
const eyeLabel = computed(() => {
  const subject = showPrompt.value ? 'вопрос' : 'ответ'
  return answerVisible.value ? 'Скрыть ' + subject + ' у ведущего' : 'Показать ' + subject + ' только ведущему'
})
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
  skip: { title: 'Пропустить вопрос?', body: 'Очки не изменятся. Ответ автоматически откроется всем, а ячейка станет сыгранной.', button: 'Пропустить вопрос', command: 'board.skip' },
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
const clock = computed(() => (time.value ?? 0) <= 0 ? '' : Math.floor((time.value ?? 0) / 60) + ':' + String((time.value ?? 0) % 60).padStart(2,'0'))
const timerExpired = computed(() => remaining.value === 0 || (
  props.game.phase === 'answer' && !props.game.settings.unlimitedAnswer && remaining.value === null
))

const finalStage = computed(() => props.game.finalRound?.stage)
// The pause screen unmounts FinalRound. Preserve unsent input only for this participant and phase.
const finalBet = ref(0)
const finalParts = ref([0, 0, 0])
const finalAnswer = ref('')
watch([() => props.snapshot.playerId, () => props.game.finalRound && props.game.phaseId], () => {
  finalBet.value = 0
  finalParts.value = [0, 0, 0]
  finalAnswer.value = ''
})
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
const roundCountLabel = computed(() => props.game.round === 0 ? 'Разминка' : 'Раунд ' + props.game.round + ' из ' + props.game.rounds)
const roundSizeLabel = computed(() => {
  const rows = props.game.rows ?? []
  const topics = props.game.roundTopics ?? (rows.length || 4)
  const questions = props.game.roundQuestions ?? (rows.length ? rows.reduce((sum, row) => sum + row.cells.length, 0) : 20)
  return quantity(topics, 'тема', 'темы', 'тем') + ' · ' + quantity(questions, 'вопрос', 'вопроса', 'вопросов')
})
const playerBoardTitle = computed(() => props.game.phase === 'building' ? 'Открываем игровое поле'
  : props.game.phase === 'waiting' ? 'Ожидаем разрешения ведущего'
  : props.game.canChoose ? 'Ваш ход' : 'Выбирает ' + (props.game.chooser ? playerName(props.game.chooser) : props.snapshot.hostName))
const playerBoardHint = computed(() => props.game.phase === 'building' ? roundSizeLabel.value
  : props.game.phase === 'waiting' ? 'Первый выбор · ' + (props.game.chooser ? playerName(props.game.chooser) : props.snapshot.hostName)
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
const buildingProgress = computed(() => {
  const elapsed = 2800 - (remaining.value ?? 2800)
  const count = props.game.rows?.length ?? 0
  return elapsed < 1240 ? 'Темы · ' + Math.min(count, Math.max(0, 1 + Math.floor((elapsed - 240) / 200))) + ' / ' + count : 'Открываем вопросы'
})
const buzzProgress = computed(() => {
  if (time.value === null) return 0
  const total = props.game.phase === 'reading' ? props.game.settings.read
    : props.game.phase === 'answer' ? props.game.settings.answer : props.game.settings.buzz
  return Math.min(100, (remaining.value ?? 0) / (total * 10))
})
const roundDelta = computed(() => props.game.roundChanges?.[props.snapshot.playerId ?? ''] ?? 0)
const results = computed(() => {
  const players = participants.value
  if (props.game.phase === 'final' ? props.game.finalRound?.mode !== 'blitz' : display.value && displayStatus.value) return players
  return [...players].sort((a, b) => points(b.id) - points(a.id))
})
function rosterSelected(id: string) {
  if (display.value && !props.game.paused && props.game.displaySelection?.recipient && !props.game.publicAnswer) return props.game.displaySelection.recipient === id
  if (display.value && props.game.phase === 'cat' && !props.game.paused) return props.game.chooser === id
  if (display.value && displayStatus.value) return !props.game.paused && (props.game.phase === 'field' && props.game.chooser === id || props.game.phase === 'answer' && props.game.speaker === id)
  const game = props.game
  if (finalStage.value) return (finalStage.value === 'themes' && game.finalRound?.turn === id) || game.finalRound?.revealed?.player === id
  return game.chooser === id || game.speaker === id
}
function finalStatus(id: string) {
  const final = props.game.finalRound
  if (!final) return ''
  if (final.duel) {
    const d=final.duel
    if (d.done) return d.winner===id ? 'Победа в дуэли' : ''
    if (d.queue[d.rejected]===id) return 'Отвечает'
    return d.eligible.includes(id) ? 'Дуэль' : ''
  }
  if (final.stage === 'themes') return final.turn === id ? 'Исключает тему' : final.excluded?.some(item => item.player === id) ? 'Ход сделан' : ''
  if (final.stage === 'bets') return final.betReady.includes(id) ? 'Ставка принята' : 'Выбирает ставку'
  if (final.stage === 'answers') return final.answerReady.includes(id) ? 'Ответ принят' : 'Обдумывает ответ'
  const delta = final.reviewed?.[id]
  return delta !== undefined ? 'Учтено · ' + (delta > 0 ? '+' : '') + delta : final.revealed?.player === id ? 'Идёт разбор' : 'В очереди'
}
const finalSteps = ['themes', 'bets', 'answers', 'reveal'] as const
const finalStepLabels = ['Темы', 'Ставки', 'Вопрос', 'Разбор']
const summaryAction = computed(() => {
  if (props.game.round === 0) return 'Начать раунд 1 →'
  if (props.game.round < props.game.rounds) return 'Начать следующий раунд →'
  return props.game.finalAvailable === false || props.game.settings.finalEnabled === false ? 'К итогам игры →' : 'К финалу →'
})
const finalIndex = computed(() => finalStage.value ? finalSteps.indexOf(finalStage.value) : -1)
const points = (id: string) => props.game.scores[id] ?? 0
watch([() => props.game.remainingMs, () => props.game.paused, () => props.receivedAt, visible, finalStage],
  ([duration, paused, receivedAt, shown, final], _, onCleanup) => {
    if (!shown) return
    now.value = performance.now()
    if (paused || duration === null || !Number.isFinite(duration)) return
    const deadline = receivedAt + duration
    let timer: number
    function schedule() {
      const left = deadline - now.value
      if (left <= 0) return
      // Finals only display whole seconds. Align to the next boundary even
      // after reconnecting in the middle of the countdown.
      const delay = final ? left % 1000 || 1000 : Math.min(left, 100)
      timer = window.setTimeout(() => {
        now.value = performance.now()
        schedule()
      }, Math.ceil(delay))
    }
    schedule()
    onCleanup(() => window.clearTimeout(timer))
  }, { immediate: true })
</script>

<template>
  <Teleport v-if="playerView && connected && showSpecialNotice" :to="topToastRegion">
    <SpecialQuestionToast :game="game" :snapshot="snapshot"/>
  </Teleport>
  <PlayerRoundScreen v-if="playerRoundScreen" :game="game"
    :snapshot="snapshot" :connected="connected" :remaining="remaining" :buzz-sent="buzzSent" @command="(type, payload) => emit('command', type, payload)"/>
  <section v-else-if="game.paused && playerView" class="panel pause-stage">
    <span class="pause-symbol"><UiIcon name="pause"/></span><h1>Игра на паузе</h1><p>Ведущий приостановил игру.</p>
  </section>
  <div v-else-if="!game.paused && (['round','themes','roundComplete'].includes(game.phase))" class="round-wrap" :class="{ 'round-completion': host && game.phase === 'roundComplete', 'player-announcement': playerView }">
    <div v-if="host && game.phase !== 'roundComplete'" class="round-announcement-meta"><small>{{ snapshot.packName }}</small><small>{{ roundCountLabel }}</small></div>
    <PlayerStatus v-if="playerView" :snapshot="snapshot" :connected="connected"/>
    <div class="announcement-scenes"><Transition name="announcement-scene">
    <section class="panel announcement" :class="{ 'round-opening': game.phase !== 'roundComplete' }" :key="game.phase">
      <div v-if="game.phase !== 'roundComplete'" class="announcement-shapes" aria-hidden="true"><i/><i/><i/></div>
      <small>{{ game.phase === 'round' && host ? 'Начало раунда' : game.phase === 'themes' ? 'Раунд ' + game.round + ' · Темы' : snapshot.packName }}</small>
      <h1>{{ game.round === 0 ? (game.phase === 'roundComplete' ? 'Разминка завершена' : game.phase === 'round' ? 'Разминка' : 'Тема разминки') : game.phase === 'roundComplete' ? 'Раунд ' + game.round + ' завершён' : game.phase === 'round' ? 'Раунд ' + game.round : 'Темы раунда' }}</h1>
      <p v-if="!display && game.phase === 'round'" class="round-size">{{ roundSizeLabel }}</p>
      <p v-if="display && game.phase === 'roundComplete'" class="firstTurn">Сыграно {{ game.played }} из {{ game.roundQuestions }} вопросов</p>
      <template v-if="playerView && game.phase === 'roundComplete'">
        <p>Сыграно {{ game.played ?? game.roundQuestions ?? 0 }} из {{ game.roundQuestions ?? 20 }} вопросов</p>
        <p class="firstTurn">Ожидаем промежуточных итогов.</p>
      </template>
      <p v-if="game.phase === 'round'" class="firstTurn">Первым выбирает <b>{{ game.chooser ? playerName(game.chooser) : snapshot.hostName }}</b></p>
      <div v-else-if="game.phase === 'themes'" class="topicCards"><b v-for="(row, i) in game.rows" :key="row.name" :style="{ '--spread': (game.rows?.length ?? 1) === 1 ? 0 : 1 - 2 * i / ((game.rows?.length ?? 1) - 1) }">{{ row.name }}</b></div>
      <p v-if="host && game.phase === 'themes'" class="round-size">{{ roundSizeLabel }}</p>
    </section>
    </Transition></div>
    <div v-if="host" class="hostRoundActions">
      <slot name="display-link"/>
      <button :disabled="!connected" @click="emit('command','game.pause')">Ⅱ Пауза</button>
      <button :disabled="!connected" @click="$event.detail <= 1 && emit('command', 'phase.advance')">{{ game.phase === 'roundComplete' ? 'Промежуточный итог →' : game.phase === 'round' ? (game.round === 0 ? 'К теме →' : 'К темам →') : 'Открыть поле →' }}</button>
    </div>
  </div>
  <section v-else class="round-game" :class="[roundWrap, { 'player-board': playerBoard, 'player-final': playerView && game.phase === 'final', 'host-final-review': hostFinalReview, 'round-summary-screen': game.phase === 'roundSummary', 'finished-screen': game.phase === 'finished' }]">
    <template v-if="playerView">
      <PlayerStatus :snapshot="snapshot" :connected="connected"/>
      <small v-if="!connected" class="status">Соединение восстанавливается…</small>
      <small v-else-if="observing">Наблюдаете за партией</small>
    </template>
    <div v-else class="round-title">
      <div><small>{{ snapshot.packName }}<template v-if="game.phase === 'roundSummary'"> · {{ roundCountLabel }}</template></small><h1>{{ game.phase === 'finished' ? 'Итоги игры' : game.phase === 'final' ? 'Финал' : game.phase === 'roundSummary' ? (game.round === 0 ? 'Итоги разминки' : 'Промежуточный итог') : roundCountLabel }}</h1></div>
      <div v-if="finalStage && host && connected" class="final-steps"><span v-for="(label, index) in finalStepLabels" :key="label" :class="{ active: finalIndex === index, done: index < finalIndex }"><template v-if="index < finalIndex">✓ </template>{{ label }}</span></div>
      <span v-if="!connected" class="status">Соединение восстанавливается…</span>
      <SpecialQuestionToast v-else-if="showSpecialNotice && !(display && game.auctionResult)" :game="game" :snapshot="snapshot"/>
      <SpeakerToast v-else-if="speakerNotice" v-bind="speakerNotice"/>
      <span v-else-if="display && displayStatus" class="display-status">{{ displayStatus }}<small v-if="game.phase === 'building' && !game.paused"> · {{ buildingProgress }}</small></span>
      <button v-else-if="game.phase === 'finished' && host" @click="emit('lobby')">В лобби</button>
      <span v-else-if="(game.phase === 'field' || host && game.question)" class="status">Выбирает <strong>{{ game.chooser ? playerName(game.chooser) : snapshot.hostName }}</strong></span>
    </div>
    <h1 v-if="playerView && game.phase === 'finished'" class="player-result-title">Итоги игры</h1>
    <h1 v-if="playerView && game.phase === 'roundSummary'" class="player-result-title">Промежуточный итог</h1>
    <div v-if="host && game.paused" class="host-pause-banner" role="status">
      <span><UiIcon name="pause"/></span><div><strong>Игра на паузе</strong><small>{{ game.phase === 'field' ? 'Доступны изменение счёта и передача хода.' : 'Доступно изменение счёта.' }}</small></div>
    </div>
    <Results v-if="!(display && game.paused) && game.phase === 'finished'" :players="participants" :game="game" :host="host" />
    <section v-else-if="playerView && game.phase === 'roundSummary'" class="panel player-summary">
      <template v-if="!observing">
        <p>{{ game.round === 0 ? 'За разминку' : 'За раунд' }}</p>
        <strong>{{ roundDelta > 0 ? '+' : '' }}{{ roundDelta }}</strong>
      </template>
      <p>Ожидаем продолжения игры.</p>
    </section>
    <RoundSummary v-else-if="!(display && game.paused) && game.phase === 'roundSummary'" :players="results" :game="game" :host="host">
      <div v-if="host" class="host-actions"><button class="primary" :disabled="!connected || game.paused" @click="emit('command','phase.advance')">{{ summaryAction }}</button></div>
    </RoundSummary>
    <div v-else class="columns round-columns" :class="{ 'player-round': playerView, 'question-active': playerView && game.question }">
      <div v-if="!playerView" class="round-side-panel">
        <aside class="game-roster">
          <component :is="hostFinalReview ? PlayerRoster : 'details'" v-bind="hostFinalReview ? { count: String(results.length), label: 'Игроки и очки' } : { open: host || wideScreen || display && !finalStage }">
            <summary v-if="!hostFinalReview">Игроки <small>{{ results.length }}<template v-if="host"> / {{ snapshot.playerLimit ?? DEFAULT_PLAYER_LIMIT }}</template></small></summary>
            <ol class="players round-roster">
              <li v-for="player in results" :key="player.id" :class="{ selected: rosterSelected(player.id) }">
                <PlayerIdentity :player="player" :status="finalStage ? finalStatus(player.id) : game.phase === 'answer' && game.speaker === player.id ? 'Отвечает' : game.phase === 'field' && game.chooser === player.id ? 'Ход игрока' : undefined">
                  <small v-if="!player.connected && finalStage && finalStatus(player.id)">{{ finalStatus(player.id) }}</small>
                </PlayerIdentity>
                <b>{{ points(player.id) }}</b>
              </li>
            </ol>
          </component>
        </aside>
        <section v-if="showQuestionTools" class="question-tools" aria-labelledby="question-tools-title">
          <h3 id="question-tools-title">Управление вопросом</h3>
          <template v-if="replacement">
            <div class="question-history" :class="{ seen: replacement.plays }">
              <UiIcon name="history"/>В прошлых играх <b>{{ replacement.plays }}</b>
            </div>
            <button type="button" class="replace-question" :disabled="!connected || game.paused || !replacement.available"
              @click="emit('command', 'question.replace')">
              <UiIcon name="swap"/>
              <template v-if="replacement.available">
                Заменить
                <span>{{ replacement.fresh ? 'Новых ' + replacement.fresh : 'Повторных ' + replacement.available }}</span>
              </template>
              <template v-else>Нет замены</template>
            </button>
            <hr v-if="publicVisual">
          </template>
          <button v-if="publicVisual" type="button" class="expand-public" :disabled="!connected || game.paused"
            :aria-pressed="!!game.mediaExpanded" @click="expandMedia(!game.mediaExpanded)">
            <UiIcon :name="game.mediaExpanded ? 'shrink' : 'project'"/>
            {{ game.mediaExpanded ? 'Свернуть на общем экране' : 'На весь общий экран' }}
          </button>
        </section>
        <aside v-if="display && game.question && !game.paused" class="round-notes">
          <section v-if="game.displaySelection?.recipient">
            <small>Кот в мешке</small>
            <strong>{{ game.displaySelection.sender ? playerName(game.displaySelection.sender) : snapshot.hostName }} → {{ playerName(game.displaySelection.recipient) }}</strong>
          </section>
          <section v-if="game.auctionResult">
            <small>{{ game.auctionResult.winner ? 'Победитель торгов' : 'Торги завершены' }}</small>
            <strong>{{ game.auctionResult.winner ? playerName(game.auctionResult.winner) : 'Нет ставок' }} · {{ game.auctionResult.points }} очков</strong>
          </section>
          <section v-if="game.publicAnswer && !closing">
            <small>Вопрос</small><span><StyledText :text="game.question.prompt" :spans="game.question.textStyles?.prompt"/></span>
          </section>
          <section v-else-if="game.phase === 'review' && !game.publicAnswer && !game.autoReveal && !game.verdict?.correct">Ожидаем публикации ответа</section>
        </aside>
        <Transition name="display-swap">
          <SignalOrder v-if="host && game.signalOrder?.length" :order="game.signalOrder" :missing="game.signalMissing" :player-name="playerName"/>
          <SignalOrder v-else-if="showSignalCards" :order="game.signalOrder" :player-name="playerName"/>
        </Transition>
      </div>
      <section v-if="display && game.paused" class="game-board display-pause-board"><div class="game-panel-head"><h2>Игровое поле</h2></div><div class="display-paused">
        <div class="display-pause-grid" aria-hidden="true"><i v-for="n in (game.roundQuestions ?? 20)" :key="n"/></div>
        <div class="panel display-pause-card"><span class="pause-symbol"><UiIcon name="pause"/></span><h2>Игра на паузе</h2><small>Ожидаем продолжения игры</small></div></div>
      </section>
      <section v-else-if="game.paused && !game.question && !['field','building','waiting'].includes(game.phase)" class="game-board">
        <p>Игра приостановлена.</p>
        <button v-if="host && (['cat','auction'].includes(game.phase) || game.phase === 'preparing' && game.riskFree)" type="button" :disabled="!connected" @click="confirmAction = 'skip'">Пропустить вопрос</button>
      </section>
      <FinalRound v-else-if="game.finalRound" :final="game.finalRound" :snapshot="snapshot" :connected="connected"
        v-model:bet="finalBet" v-model:parts="finalParts" v-model:answer="finalAnswer" :remaining="time === null ? null : time * 1000"
        @command="(type, payload, phaseId) => emit('command', type, payload, phaseId)" />
      <section v-else-if="game.phase === 'preparing'" class="game-board preparation-board">
        <div class="game-panel-head"><h2>Вопрос</h2><small>{{ game.played }} / {{ game.roundQuestions }} сыграно</small></div>
        <div class="deck-opening">
          <DeckLayers v-if="display"/>
          <SpecialIntro v-if="intro" :intro="intro" :snapshot="snapshot" :remaining="remaining" :seconds="game.settings.prepare ?? 2" :penalty="game.settings.penalty"/>
          <QuestionPreparation v-else :seconds="game.settings.prepare ?? 2" :remaining="remaining"/>
        </div>
      </section>
      <DisplayStage :closing="closing" v-else-if="display && (game.event || game.question)" :game="game" :snapshot="snapshot" :remaining="remaining"/>
      <div v-else-if="['field','building','waiting'].includes(game.phase)" class="game-board"
        :class="{ building: game.phase === 'building', 'field-board': game.round !== 0 && !!game.rows?.length,
          'price-board': game.round !== 0 && !display, 'compact-price-board': game.round !== 0 && !display && (game.rows?.length ?? 0) < 5 }">
        <WarmupDecks v-if="game.round === 0" :last-column="lastCell?.column" :player="playerView" :game="game" :connected="connected" :turn="game.phase === 'field' && !playerView ? 'Выбирает ' + (game.chooser ? playerName(game.chooser) : snapshot.hostName) : playerBoardTitle" @choose="column => emit('command','board.choose',{row:0,column})"/>
        <template v-else><div v-if="playerBoard" class="player-field-head">
          <small class="player-kicker" role="status">{{ playerBoardTitle }}</small><h2>Игровое поле</h2><p>{{ playerBoardHint }}</p>
        </div>
        <div v-else class="game-panel-head"><h2>Игровое поле</h2><small v-if="!display">{{ game.phase === 'building' ? 'Открываем игровое поле' : game.phase === 'waiting' ? 'Ожидаем разрешения ведущего' : (game.played ?? 0) + ' / ' + (game.roundQuestions ?? 20) + ' сыграно' }}</small><small v-else-if="game.phase !== 'building'">{{ game.played ?? 0 }} / {{ game.roundQuestions ?? 20 }} сыграно</small></div>
        <div v-for="(row, i) in game.rows" :key="row.name" class="game-row" :class="{dense: row.cells.length > 5}" :style="{ '--row-index': i, '--questions': row.cells.length }">
          <strong :title="row.name">{{ row.name }}</strong>
          <button v-for="(cell, j) in row.cells" :key="j" :style="{ '--column-index': j, '--wave': (i + j) / Math.max(1, (game.rows?.length ?? 1) + row.cells.length - 2) }" :class="{spent:cell.used,'just-played':lastCell?.row===i && lastCell.column===j}" :disabled="!connected || game.paused || !game.canChoose || cell.used"
            :aria-label="row.name + ', ' + cell.points + (cell.used ? ', сыгран' : '')" @click="emit('command', 'board.choose', { row: i, column: j })"><template v-if="cell.used"><span class="spent-price">{{ cell.points }}</span><svg viewBox="0 0 32 32" aria-hidden="true"><path pathLength="1" d="M5 16l7 7L27 8"/></svg></template><template v-else>{{ cell.points }}</template></button>
        </div>
        </template>
      </div>
      <article v-else-if="game.event" class="live-question special-event" :class="{ 'host-event': host }">
        <div class="game-panel-head"><h2>Особое событие</h2><small>{{ game.played ?? 0 }} / {{ game.roundQuestions ?? 20 }} сыграно</small></div>
        <div class="question-meta"><span>{{ game.event.topic }}　/　{{ game.event.points }} очков</span><span v-if="game.phase === 'cat' && host">Передаёт <b>{{ game.chooser ? playerName(game.chooser) : snapshot.hostName }}</b></span><span v-else-if="clock">До конца торгов　<b>{{ clock }}</b></span></div>
        <div v-if="game.phase === 'auction' && remaining !== null" class="timer-track auction-timer" :class="{ expired: timerExpired }" role="progressbar" aria-label="До конца торгов" :aria-valuenow="Math.round(auctionProgress)"><i :style="{width:auctionProgress+'%'}"></i></div>
        <h3>{{ game.phase === 'cat' ? 'Кот в мешке' : 'Аукцион' }}</h3>
        <template v-if="game.phase === 'cat'">
          <p class="muted">{{ game.chooser ? playerName(game.chooser) : snapshot.hostName }} выбирает, кому передать вопрос.</p>
          <div class="cat-handoff"><div><small>От кого</small><strong>{{ game.chooser ? playerName(game.chooser) : snapshot.hostName }}</strong></div><UiIcon name="arrow"/><div><small>Кому</small><strong>{{ catRecipient ? playerName(catRecipient) : 'Ожидаем выбор' }}</strong></div></div>
          <template v-if="game.event.canAssign">
            <div class="cat-options" :class="{ 'player-cards': host }" role="group" aria-label="Кому передать вопрос">
              <button v-for="player in participants" :key="player.id" type="button"
                :class="{ 'player-card': host, highlighted: host && catRecipient === player.id, current: !host && catRecipient === player.id }"
                :aria-pressed="catRecipient === player.id" :disabled="!connected || !player.connected || player.id === game.chooser"
                @click="catRecipient = player.id">
                <template v-if="host">
                  <small><ConnectionDot v-if="host" :connected="player.connected"/>{{ player.name }}</small>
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
            <div class="top-bid"><small>Текущая ставка</small><strong>{{ game.event.top?.[1] ?? 100 }}</strong><p>{{ game.event.top ? playerName(game.event.top[0]) : 'Ожидаем первую ставку' }}</p></div>
            <div class="bid-history"><h4>Ход торгов</h4><ol><li v-for="([id, bid], index) in game.event.bids ?? (game.event.top ? [game.event.top] : [])" :key="index"><small>{{ String(index + 1).padStart(2, '0') }}</small><span>{{ playerName(id) }}</span><strong>{{ bid }}</strong></li></ol></div>
          </div>
          <div v-if="host" class="host-actions"><button class="primary" :disabled="!connected" @click="emit('command','phase.advance')">Закрыть торги</button></div>
        </template>
      </article>
      <article v-else-if="game.question" class="live-question" :class="{ 'host-question': host, 'player-question': playerView }">
        <div v-if="host || display && (reviewing || game.publicAnswer)" class="game-panel-head">
          <h2>{{ !host && game.publicAnswer ? 'Ответ' : host && questionKind && reading ? questionTitle : 'Вопрос' }}</h2>
          <SignalClock v-if="game.phase === 'buzz' && !game.paused && remaining !== null" :remaining="remaining" :seconds="game.settings.buzz"/>
          <small v-if="host">{{ game.played ?? 0 }} / {{ game.roundQuestions ?? 20 }} сыграно</small><small v-else-if="game.publicAnswer">Показан ведущим</small>
        </div>
        <div class="question-layout-live" :style="readTiming(game.settings.read)" :class="{ 'has-rail': readingTimer || judging, 'is-reading': readingTimer, 'is-judging': judging }">
          <div class="question-stack">
            <DeckCard class="question-stage" :auto-reveal="!game.paused ? game.autoReveal : null" :question="game.question" :position="game.boardPosition" :published="game.publicAnswer"/>
            <HostQuestionMedia v-if="host && hostPromptMedia" show-local-label v-model:reduced="promptReduced"
              :key="playableQuestion ? game.phaseId + ':' + continueRecording : hostPromptMedia" :idle="answerRecording && !continueRecording"
              :src="mediaPath(snapshot, hostPromptMedia)" :broadcast="promptBroadcast" :mime="game.question.promptMime" side="вопрос" :context="questionInfo"
              :caption="answerRecording ? 'Запись вопроса' : playableQuestion ? (promptCutoff ? 'Фрагмент вопроса' : 'Полный вопрос') : undefined"
              :timecode="promptCutoff ? timecode(promptCutoff) : undefined"
              :full-label="answerRecording && !continueRecording ? continueLabel : showingPrompt && promptCutoff ? 'Отключить таймкод' : undefined"
              :connected="connected" :reading="reading" :paused="game.paused"
              :start-ms="answerRecording ? game.question.answerClip?.startMs : fullPromptPlayback ? 0 : game.question.promptStartMs"
              :autoplay="answerRecording ? continueRecording : game.settings.autoplay && playableQuestion" :cutoff-ms="answerRecording ? game.question.answerClip?.endMs : promptCutoff"
              @full="answerRecording ? continueRecording = true : fullPromptPlayback = true" @skip="confirmAction = 'skip'"
              @advance="emit('command','phase.advance')"
              @ended="if (reading) finishedPrompt = game.phaseId; else if (game.mediaExpanded && game.publicAnswer === answerRecording) expandMedia(false)" />

            <section v-if="host" class="host-answer" :class="{ 'with-media': answerVisible && hostAnswerMedia }">
              <div class="answer-toolbar">
                <button class="icon-button answer-eye" :title="eyeLabel" :aria-label="eyeLabel" :aria-pressed="answerVisible" @click="answerVisible = !answerVisible"><UiIcon :name="answerVisible ? 'eye' : 'eyeOff'"/></button>
                <div v-if="showPrompt" class="answer-private">
                  <small>Вопрос</small><strong><StyledText :text="answerVisible ? game.question.prompt : 'Скрыт'" :spans="answerVisible ? game.question.textStyles?.prompt : undefined"/></strong>
                </div>
                <div v-else class="answer-private"><small>Ответ для ведущего</small><strong><StyledText :text="answerVisible ? game.question.answer : 'Скрыт'" :spans="answerVisible ? game.question.textStyles?.answer : undefined"/></strong>
                  <p v-if="answerVisible && game.publicAnswer && game.question.explanation" class="answer-explanation"><StyledText :text="game.question.explanation" :spans="game.question.textStyles?.explanation"/></p>
                </div>
                <button v-if="game.phase === 'reading' && !game.paused" :disabled="!connected" @click="emit('command','phase.advance')">{{ game.readingRecipient ? 'К ответу' : 'Открыть приём сигналов' }}</button>
                <button v-if="!game.publicAnswer && !game.paused && (reviewing || game.phase === 'answer' && timerExpired)" class="inline-icon" :disabled="!connected" @click="game.autoReveal || game.verdict?.correct ? emit('command', 'answer.publish') : confirmAction = 'publish'"><UiIcon name="share"/> Показать ответ</button>
                <span v-if="game.publicAnswer" class="published-answer" role="status">Ответ отображён</span>
                <button v-if="reviewing && game.publicAnswer && !game.paused" :disabled="!connected" @click="emit('command','phase.advance')">К полю →</button>
                <button v-if="['reading','buzz','answer'].includes(game.phase)" class="icon-button" title="Пропустить вопрос" aria-label="Пропустить вопрос" :disabled="!connected" @click="confirmAction = 'skip'"><UiIcon name="skip"/></button>
              </div>
              <div v-if="lostCatRecipient" class="host-actions">
                <label>{{ playerName(lostCatRecipient) }} отключился
                  <select v-model="catRecipient" :disabled="!connected || !turnCandidates.length">
                    <option value="" disabled>Выберите другого получателя</option>
                    <option v-for="player in turnCandidates" :key="player.id" :value="player.id">{{ player.name }}{{ player.connected ? '' : ' · нет связи' }}</option>
                  </select>
                </label>
                <button v-if="turnCandidates.length" :disabled="!connected || !canConfirmCat" @click="emit('command','cat.assign',{ player:catRecipient })">Сменить получателя</button>
              </div>
              <HostQuestionMedia v-if="answerVisible && hostAnswerMedia" show-local-label v-model:reduced="answerReduced"
                :start-ms="game.question.answerClip?.startMs" :cutoff-ms="game.question.answerClip?.endMs" :key="game.phaseId + String(game.publicAnswer && !hostAnswerMedia.mime?.startsWith('image/')) + hostAnswerMedia.id" :src="mediaPath(snapshot, hostAnswerMedia.id)" :broadcast="answerBroadcast" :mime="hostAnswerMedia.mime"
                side="ответ" :context="questionInfo" :connected="connected" :paused="game.paused" caption="Медиа ответа" @ended="game.publicAnswer && game.mediaExpanded && expandMedia(false)" />
            </section>
          </div>
          <div v-if="host" class="question-rail">
            <Transition name="reading-rail">
              <section v-if="readingTimer" class="timer-rail"><small>Чтение вопроса</small><div class="clock-ring" :class="{ expired: timerExpired }" :style="{ '--remaining': buzzProgress + '%' }"><strong>{{ clock }}</strong></div></section>
            </Transition>
            <Transition name="judge-rail">
            <section v-if="judging" class="decision-rail">
              <div class="decision-player"><i aria-hidden="true">{{ Array.from(playerName(game.speaker))[0] }}</i><small>Отвечает</small><strong>{{ playerName(game.speaker) }}</strong><span>{{ points(game.speaker || '') }} очков</span><b v-if="!game.settings.unlimitedAnswer">{{ clock || '0:00' }}</b></div>
              <div v-if="!game.settings.unlimitedAnswer" class="answer-time"><div class="timer-track" :class="{ expired: timerExpired }"><i :style="{ width: buzzProgress+'%' }"/></div></div>
              <small v-else>∞ Без лимита</small>
              <div class="decision-actions"><button class="accept-answer" :disabled="!connected" @click="emit('command','answer.judge',{correct:true})"><UiIcon name="check"/> Верно <b>+{{ game.question.points }}</b></button>
              <button class="reject-answer" :disabled="!connected" @click="emit('command','answer.judge',{correct:false})"><UiIcon name="close"/> Неверно <b>{{ game.settings.penalty && !game.riskFree ? '−' + game.question.points : '0' }}</b></button></div>
            </section>
            </Transition>
          </div>
        </div>
      </article>
    </div>
    <UiDialog v-if="host && adjusting" title="Управление очками" class="score-dialog" @close="adjusting = false">
      <div class="segmented score-modes">
        <button :aria-pressed="correctionMode === 'add'" @click="correctionMode = 'add'">Начислить</button>
        <button :aria-pressed="correctionMode === 'subtract'" @click="correctionMode = 'subtract'">Снять</button>
        <button :aria-pressed="correctionMode === 'transfer'" @click="correctionMode = 'transfer'">Передать</button>
      </div>
      <form id="score-form" class="edit" @submit.prevent="applyCorrection">
        <label>Игрок<select v-model="correction.player" required @change="correction.recipient = ''"><option value="" disabled>Выберите игрока</option><option v-for="player in participants" :key="player.id" :value="player.id">{{ player.name }}{{ player.connected ? '' : ' · нет связи' }}</option></select></label>
        <label v-if="correctionMode === 'transfer'">Получатель<select v-model="correction.recipient" required><option value="" disabled>Выберите игрока</option>
          <option v-for="player in participants.filter(p=>p.id !== correction.player)" :key="player.id" :value="player.id">{{ player.name }}{{ player.connected ? '' : ' · нет связи' }}</option>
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
          <tbody><tr v-for="(item,i) in journal" :key="i"><th scope="row">{{ playerName(item.player) }}</th><td>{{ item.reason }}</td><td :class="{'gain-amount':item.delta > 0, 'loss-amount':item.delta < 0}">{{ journalDelta(item.delta) }}</td></tr></tbody>
        </table>
        <ol v-else class="journal-cards"><li v-for="(item,i) in journal" :key="i">
          <div><small v-if="item.round != null">{{ item.round === 0 ? 'Разминка' : 'Раунд ' + item.round }}</small><strong>{{ item.reason }}</strong><small>{{ item.from ? playerName(item.from) + ' → ' : '' }}{{ playerName(item.player) }}</small></div><b v-if="item.delta" :class="item.delta > 0 ? 'gain-amount' : 'loss-amount'">{{ journalDelta(item.delta) }}</b>
        </li></ol>
      </div>
      <UiToast v-else-if="journalFailed" require-action message="Не удалось открыть журнал."><button @click="journalRetry++">Повторить</button></UiToast><p v-else>{{ journal ? 'Действий пока нет.' : 'Открываем журнал…' }}</p>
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
        <div><p>Сейчас выбирает</p><div class="turn-source"><span class="player-avatar" aria-hidden="true">{{ playerName(game.chooser).slice(0,1) }}</span><strong>{{ game.chooser ? playerName(game.chooser) : snapshot.hostName }}</strong></div></div>
        <UiIcon name="arrow"/>
        <label>Следующим выбирает<select v-model="turnRecipient" :class="{ chosen: turnRecipient }"><option value="" disabled>Выберите игрока</option><option v-for="player in turnCandidates" :key="player.id" :value="player.id">{{ player.name }}{{ player.connected ? '' : ' · нет связи' }}</option></select></label>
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
    <div v-if="host && (game.phase !== 'finished' || $slots['display-link'])" class="lobby-foot round-toolbar">
      <slot v-if="host" name="display-link"/>
      <button v-if="host && game.phase === 'finished' && game.settings.riskFree" @click="showJournal = true">Журнал</button>
      <template v-if="host && game.phase !== 'finished'">
        <button :disabled="!connected" @click="adjusting = !adjusting">± Очки</button>
        <button :disabled="!connected || game.phase !== 'field' || !turnCandidates.length" @click="turnRecipient = ''; transferOpen = true">Передать ход</button>
        <button @click="showJournal = !showJournal">Журнал</button>
        <button :disabled="!connected" class="danger" @click="confirmAction = 'finish'">Завершить игру</button>
        <UiToast v-if="offlineReadingRecipient" :message="offlineReadingRecipient.name + ' вне сети. Можно дождаться игрока или пропустить вопрос.'"/>
        <button class="pause-action" :disabled="!connected || !!offlineReadingRecipient" @click="emit('command','game.pause')"><UiIcon :name="game.paused ? 'play' : 'pause'"/> {{ game.paused ? 'Продолжить' : 'Пауза' }}</button>
      </template>
    </div>
  </section>
</template>

<style scoped>
.round-toolbar{flex-wrap:wrap}
.question-tools{display:grid;grid-template-columns:minmax(0,1fr);gap:10px;min-width:0;padding:15px 13px 14px;border:1px solid #32323c;border-radius:12px;background:#17171d}
.question-tools h3{margin:0;font-size:15px;letter-spacing:-.4px;text-wrap:balance}
.question-history,.question-tools button{display:flex;align-items:center;gap:8px;font-size:13px;line-height:1.35}
.question-history{margin-top:4px;color:#b8b9c8;font-weight:500}
.question-history b{margin-left:auto;padding:2px 7px;background:#2c2c35;color:#e1e2ee;border-radius:5px;font-variant-numeric:tabular-nums}
.question-history.seen,.question-history.seen b{color:#ffcf86}
.question-history.seen b{background:#48351f}
.question-tools button{justify-content:center;min-height:37px;padding:6px;font-weight:600;white-space:normal;border:1px solid #414352;border-radius:9px;background:#24252f;color:#efeffa}
.replace-question{flex-wrap:wrap}
.replace-question .ui-icon{transform:rotate(90deg)}
.replace-question span{font-size:12px;padding:3px 7px;border-radius:5px;color:#cdd2ff;background:#353857}
.question-tools hr{border:0;height:1px;margin:2px 0;background:#32323e}
.question-tools .expand-public{background:#292e53;border-color:#525d9f;color:#e0e3ff;text-wrap:balance}
.question-tools .expand-public[aria-pressed=true]{background:#17372f;border-color:#437e6c;color:#a4efd2}
.question-tools button:enabled:hover{filter:brightness(1.18)}
.host-question .game-panel-head{justify-content:flex-start;gap:14px;flex-wrap:wrap}
@media(min-width:691px){
  .game-roster:has(+ .question-tools) .round-roster{max-height:clamp(120px,calc(100dvh - 500px),480px);overflow-y:auto}
}
@media(min-width:691px) and (max-width:1170px){
  .question-tools{padding:12px 9px}
  .question-tools .ui-icon{width:15px;height:15px}
  .replace-question span{padding-inline:5px}
  .question-history,.question-tools button{gap:5px;font-size:12px}
}
@media(min-width:691px) and (max-width:1024px){
  .host-round .round-roster li{flex-wrap:wrap;gap:3px}
  .host-round .round-roster li>b{margin-left:auto}
  .host-round .round-roster :deep(.identity-copy){overflow-wrap:anywhere}
}
@media(max-width:690px){
  .question-tools{order:-1}
  .question-tools button{min-height:44px}
}
@media(prefers-reduced-motion:no-preference){
  .question-tools{animation:tools-in .18s ease-out}
  .question-tools button{transition:background-color .15s,border-color .15s,filter .15s}
  @keyframes tools-in{from{opacity:0;transform:translateY(-5px)}}
}
</style>
