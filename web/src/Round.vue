<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { api, mediaPath, type GameView, type JournalEntry, type Snapshot } from './api'
import FinalRound from './FinalRound.vue'
import Results from './Results.vue'
import MediaView from './MediaView.vue'
import UiDialog from './UiDialog.vue'
import UiIcon from './UiIcon.vue'

const props = defineProps<{ snapshot: Snapshot; game: GameView; connected: boolean; receivedAt: number; error: string }>()
const emit = defineEmits<{ command: [type: string, payload?: object]; lobby: [] }>()
const host = computed(() => props.snapshot.role === 'host')
const display = computed(() => props.snapshot.role === 'display')
const playerView = computed(() => props.snapshot.role === 'player')
const wideScreen = matchMedia('(min-width: 641px)').matches
const now = ref(performance.now())
const sent = ref('')
const amount = ref<number>()
const mediaPosition = ref(0)
watch(() => props.game.phaseId, () => { mediaPosition.value = 0 })
const playableQuestion = computed(() => !!props.game.question?.promptMime && !props.game.question.promptMime.startsWith('image/'))
const showJournal = ref(false)
const confirmAction = ref<'publish' | 'skip' | 'finish' | null>(null)
const answerVisible = ref(true)
const transferOpen = ref(false)
const turnRecipient = ref('')
const catRecipient = ref('')
watch(() => props.game.phaseId, () => { catRecipient.value = ''; answerVisible.value = true })
const confirmationDetails = {
  publish: { title: 'Показать ответ всем?', body: 'Ответ увидят игроки и общий экран.', button: 'Показать ответ', command: 'answer.publish' },
  skip: { title: 'Пропустить вопрос?', body: 'Эта ячейка будет закрыта без начисления очков.', button: 'Пропустить вопрос', command: 'board.skip' },
  finish: { title: 'Завершить игру досрочно?', body: 'Партия завершится. На экране появится таблица с текущим счётом.', button: 'Завершить игру', command: 'game.finish' },
}
function confirmCommand() {
  if (!confirmAction.value) return
  emit('command', confirmationDetails[confirmAction.value].command)
  confirmAction.value = null
}
const clock = computed(() => time.value === null ? '' : Math.floor(time.value / 60) + ':' + String(time.value % 60).padStart(2,'0'))
const timerLabel = computed(() => props.game.phase === 'reading' ? 'Чтение вопроса'
  : props.game.phase === 'buzz' ? 'Приём сигналов'
  : time.value === null ? 'Ожидание решения' : 'Устный ответ')
const own = computed(() => props.snapshot.players.find(player => player.id === props.snapshot.playerId))
const finalStage = computed(() => props.game.finalRound?.stage)
const roundWrap = computed(() => host.value ? 'host-round' : display.value ? 'display-round' : 'player-game')

const journal = ref<JournalEntry[]>()
const journalFailed = ref(false)
watch([showJournal, () => props.game.journalCount], async ([shown], _, onCleanup) => {
  if (!shown || !host.value) return
  let current = true
  onCleanup(() => { current = false })
  journalFailed.value = false
  try {
    const entries = await api<JournalEntry[]>('/rooms/' + props.snapshot.roomId + '/journal')
    if (current) journal.value = entries
  } catch { if (current) journalFailed.value = true }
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
const playerName = (id: string | null) => props.snapshot.players.find(player => player.id === id)?.name ?? '—'
const time = computed(() => props.game.remainingMs === null ? null :
  Math.max(0, Math.ceil((props.game.remainingMs - Math.max(0, now.value - props.receivedAt)) / 1000)))
const buzzProgress = computed(() => {
  if (time.value === null) return 0
  const total = props.game.phase === 'reading' ? props.game.settings.read
    : props.game.phase === 'answer' ? props.game.settings.answer : props.game.settings.buzz
  return Math.min(100, (time.value / total) * 100)
})
const results = computed(() => [...props.snapshot.players].sort((a, b) => points(b.id) - points(a.id)))
const points = (id: string) => props.game.scores[id] ?? 0
const maximumBid = computed(() => props.game.event?.bidLimit ?? 0)
const answered = computed(() => props.game.speaker === props.snapshot.playerId)
let tick: number | undefined
onMounted(() => { tick = window.setInterval(() => { now.value = performance.now() }, 100) })
onUnmounted(() => window.clearInterval(tick))
function buzz() {
  sent.value = props.game.phaseId
  emit('command', 'buzz.press')
}
</script>

<template>
  <section v-if="game.paused && !host" class="panel pause-stage">
    <span class="pause-symbol"><UiIcon name="pause"/></span><h1>Игра на паузе</h1><p>Ведущий приостановил игру.</p>
  </section>
  <div v-else-if="!game.paused && (['round','themes','roundComplete'].includes(game.phase))" class="round-wrap">
    <section class="panel announcement" :key="game.phaseId">
      <small>{{ game.phase === 'themes' ? 'Раунд ' + game.round + ' · Темы' : snapshot.packName }}</small>
      <h1>{{ game.phase === 'roundComplete' ? 'Раунд ' + game.round + ' завершён' : game.phase === 'round' ? 'Раунд ' + game.round : 'Темы раунда' }}</h1>
      <p v-if="game.phase === 'round'" class="firstTurn">Первым выбирает <b>{{ playerName(game.chooser) }}</b></p>
      <div v-else-if="game.phase === 'themes'" class="topicCards"><b v-for="(row, i) in game.rows" :key="row.name" :style="{ '--i': i }">{{ row.name }}</b></div>
    </section>
    <div v-if="host" class="hostRoundActions">
      <button :disabled="!connected" @click="emit('command','game.pause')">Ⅱ Пауза</button>
      <button :disabled="!connected" @click="emit('command', 'phase.advance')">{{ game.phase === 'roundComplete' ? 'Промежуточный итог →' : game.phase === 'round' ? 'К темам →' : 'Открыть поле →' }}</button>
    </div>
  </div>
  <section v-else class="round-game" :class="roundWrap">
    <div class="round-title">
      <div v-if="!playerView"><small>{{ snapshot.packName }}</small><h1>{{ game.phase === 'finished' ? 'Итоги игры' : game.phase === 'final' ? 'Финал' : game.phase === 'roundSummary' ? 'Промежуточный итог' : 'Раунд ' + game.round + ' из ' + game.rounds }}</h1></div>
      <div v-else class="player-score"><strong>{{ own?.name }}</strong><small>{{ points(own?.id || '') }} очков</small></div>
      <span v-if="!connected" class="status">Соединение восстанавливается…</span>
      <button v-else-if="game.phase === 'finished' && host" @click="emit('lobby')">В лобби</button>
      <div v-else-if="finalStage && host" class="final-steps"><span v-for="item in [['themes','Темы'],['bets','Ставки'],['answers','Вопрос'],['reveal','Разбор']]" :key="item[0]" :class="{ active: game.finalRound?.stage === item[0] }">{{ item[1] }}</span></div>
      <span v-else-if="host && game.phase === 'answer'" class="status">Отвечает <strong>{{ playerName(game.speaker) }}</strong></span>
      <span v-else-if="game.phase === 'field' && !playerView" class="status">Выбирает <strong>{{ playerName(game.chooser) }}</strong></span>
      <small v-else-if="playerView">Раунд {{ game.round }} из {{ game.rounds }}</small>
    </div>
    <Results v-if="game.phase === 'finished'" :players="snapshot.players" :game="game" />
    <section v-else-if="game.phase === 'roundSummary'" class="builder-panel round-results">
      <table class="matrix-table"><thead><tr><th>Игрок</th><th>За раунд</th><th>Общий счёт</th></tr></thead><tbody>
      <tr v-for="player in results" :key="player.id"><th>{{ player.name }}</th><td :class="{good:(game.roundChanges?.[player.id] ?? 0)>0}">{{ (game.roundChanges?.[player.id] ?? 0)>0 ? '+' : '' }}{{ game.roundChanges?.[player.id] ?? 0 }}</td><td>{{ points(player.id) }}</td></tr>
      </tbody></table>
      <div v-if="host" class="host-actions"><button class="primary" :disabled="!connected" @click="emit('command','phase.advance')">{{ game.round === game.rounds ? 'К финалу →' : 'Начать следующий раунд →' }}</button></div>
    </section>
    <div v-else class="columns round-columns" :class="{ 'player-round': playerView, 'question-active': playerView && game.question }">
      <aside class="game-roster">
        <details :open="host || wideScreen">
          <summary>Игроки <small>{{ results.length }}<template v-if="host"> / 8</template></small></summary>
          <ol class="players round-roster">
            <li v-for="player in results" :key="player.id" :class="{ selected: game.chooser === player.id || game.speaker === player.id }">
              <span>
                <span v-if="game.finalRound?.betReady.includes(player.id) && game.finalRound.stage === 'bets' || game.finalRound?.answerReady.includes(player.id) && game.finalRound.stage === 'answers'" class="ready-check" aria-label="Готово">✓</span>
                <span v-else-if="finalStage" class="player-avatar">{{ player.name.slice(0,1).toUpperCase() }}</span>
                <span v-else-if="!player.connected" class="offline" aria-label="Нет соединения" title="Нет соединения">○</span>
                {{ player.name }}
              </span>
              <b>{{ points(player.id) }}</b>
            </li>
          </ol>
        </details>
      </aside>
      <section v-if="game.paused" class="panel upload">
        <h2>Игра на паузе</h2>
        <div class="host-actions">
          <button v-if="game.phase === 'reading'" :disabled="!connected" @click="confirmAction = 'skip'">Пропустить вопрос</button>
          <button class="primary" :disabled="!connected" @click="emit('command','game.pause')">Продолжить</button>
        </div>
      </section>
      <FinalRound v-else-if="game.finalRound" :final="game.finalRound" :snapshot="snapshot" :connected="connected"
        @command="(type, payload) => emit('command', type, payload)" />
      <div v-else-if="['field','building','waiting'].includes(game.phase)" class="game-board" :class="{ building: game.phase === 'building' }">
        <div class="game-panel-head"><h2>Игровое поле</h2><small>{{ game.phase === 'building' ? 'Открываем игровое поле' : game.phase === 'waiting' ? 'Ожидаем разрешения ведущего' : playerView ? (game.canChoose ? 'Ваш ход' : 'Выбирает ' + playerName(game.chooser)) : (game.played ?? 0) + ' / 20 сыграно' }}</small></div>
        <div v-for="(row, i) in game.rows" :key="row.name" class="game-row" :style="{ '--row-index': i }">
          <strong>{{ row.name }}</strong>
          <button v-for="(cell, j) in row.cells" :key="j" :disabled="!connected || !game.canChoose || cell.used"
            :aria-label="row.name + ', ' + cell.points" @click="emit('command', 'board.choose', { row: i, column: j })">{{ cell.used ? '—' : cell.points }}</button>
        </div>
        <div v-if="host && game.phase === 'waiting'" class="host-actions"><button class="primary" :disabled="!connected" @click="emit('command','phase.advance')">Разрешить выбор</button></div>
      </div>
      <article v-else-if="game.event" class="live-question special-event">
        <div class="game-panel-head"><h2>Особое событие</h2><small>{{ game.played ?? 0 }} / 20 сыграно</small></div>
        <div class="question-meta"><span>{{ game.event.topic }}　/　{{ game.event.points }} очков</span><span v-if="clock">До конца торгов　{{ clock }}</span></div>
        <h3>{{ game.phase === 'cat' ? 'Кот в мешке' : 'Аукцион' }}</h3>
        <template v-if="game.phase === 'cat'">
          <p class="muted">{{ playerName(game.chooser) }} выбирает, кому передать вопрос.</p>
          <div class="cat-handoff"><div><small>От кого</small><strong>{{ playerName(game.chooser) }}</strong></div><span>→</span><div><small>Кому</small><strong>{{ catRecipient ? playerName(catRecipient) : 'Ожидаем выбор' }}</strong></div></div>
          <template v-if="game.event.canAssign">
            <div class="cat-options"><button v-for="player in snapshot.players" :key="player.id" :class="{current:catRecipient === player.id}" :disabled="!connected || !player.connected || player.id === game.chooser" @click="catRecipient = player.id">{{ player.name }} <small>{{ points(player.id) }} очк.</small></button></div>
            <div class="host-actions"><button class="primary" :disabled="!connected || !catRecipient" @click="emit('command','cat.assign',{ player: catRecipient })">Подтвердить передачу</button></div>
          </template>
        </template>
        <template v-else>
          <div class="auction-body">
            <div class="top-bid"><small>Текущая ставка</small><strong>{{ game.event.top?.[1] ?? game.event.points }}</strong><p>{{ game.event.top ? playerName(game.event.top[0]) : 'Ожидаем первую ставку' }}</p></div>
            <div class="bid-history"><h4>Ход торгов</h4><ol><li v-for="([id, bid], index) in game.event.bids ?? (game.event.top ? [game.event.top] : [])" :key="index"><span>{{ playerName(id) }}</span><strong>{{ bid }}</strong></li></ol></div>
          </div>
          <form v-if="game.event.canBid && maximumBid >= (game.event.top ? game.event.top[1] + 1 : game.event.points)" class="bid-form" @submit.prevent="emit('command','auction.bid',{ amount })">
            <label>Ваша ставка<input v-model.number="amount" type="number" required :min="game.event.top ? game.event.top[1] + 1 : game.event.points" :max="maximumBid"></label>
            <button class="primary" :disabled="!connected">Поставить</button>
          </form>
          <div v-if="host" class="host-actions"><button class="primary" :disabled="!connected" @click="emit('command','phase.advance')">Закрыть торги</button></div>
        </template>
      </article>
      <article v-else-if="game.question" class="live-question" :class="{ 'host-question': host, 'player-question': playerView }">
        <div v-if="host || display" class="game-panel-head"><h2>{{ game.phase === 'review' && game.publicAnswer ? 'Ответ' : 'Вопрос' }}</h2><small>{{ game.played ?? 0 }} / 20 сыграно</small></div>
        <div v-if="!playerView && game.phase !== 'reading' && clock" class="linear-timer">
          <div><small>{{ timerLabel }}</small><strong>{{ clock }}</strong></div><div class="timer-track"><i :style="{width:buzzProgress+'%'}"></i></div>
        </div>
        <div class="question-main" :class="{ 'with-rail': host && (game.phase === 'answer' || game.phase === 'reading' && clock) }">
          <section class="question-stage">
            <div class="question-meta"><span>{{ game.question.topic ? game.question.topic + '　/　' : '' }}{{ game.question.points }} очков</span></div>
            <h3>{{ game.publicAnswer && !host && game.question.answer ? game.question.answer : game.question.prompt }}</h3>
            <MediaView v-if="game.question.promptPhoto && (host || !game.publicAnswer) && (!playableQuestion || host && game.phase === 'reading')"
              :src="mediaPath(snapshot,game.question.promptPhoto)" :mime="game.question.promptMime" label="Медиа вопроса" :show-error-dialog="host"
              :autoplay="game.settings.autoplay && playableQuestion" :position="mediaPosition" :cutoff-ms="game.question.cutoffMs"
              @position="mediaPosition = $event" @ended="game.phase === 'reading' && emit('command','phase.advance')" />
            <p v-else-if="playableQuestion && game.phase === 'reading' && !host">Запись воспроизводится у ведущего.</p>
            <MediaView v-if="!host && game.publicAnswer && game.question.answerPhoto" :src="mediaPath(snapshot,game.question.answerPhoto)" :mime="game.question.answerMime" label="Медиа ответа" />
          </section>
          <section v-if="host && game.phase === 'reading' && clock" class="timer-rail"><small>Чтение вопроса</small><div class="clock-ring" :style="{ '--remaining': buzzProgress + '%' }"><strong>{{ clock }}</strong></div></section>
          <section v-if="host && game.phase === 'answer'" class="decision-rail">
            <small>Отвечает</small><strong>{{ playerName(game.speaker) }}</strong><small>{{ points(game.speaker || '') }} очков</small>
            <button class="accept-answer" :disabled="!connected" @click="emit('command','answer.judge',{correct:true})">✓ Верно <span>+{{ game.question.points }}</span></button>
            <button class="reject-answer" :disabled="!connected" @click="emit('command','answer.judge',{correct:false})">× Неверно <span>{{ game.settings.penalty ? '−' + game.question.points : '0' }}</span></button>
          </section>
        </div>
        <section v-if="playerView && ['reading','buzz','answer'].includes(game.phase)" class="player-buzzer">
          <div class="buzz-ring" :style="{ '--remaining': buzzProgress + '%' }">
            <button class="buzz" :disabled="!connected || !game.canBuzz || sent === game.phaseId" @click="buzz">
              <span aria-hidden="true">{{ game.phase === 'buzz' ? 'ϟ' : '◷' }}</span>{{ game.phase === 'answer' ? (time === null ? 'Ожидаем' : 'Сигнал закрыт') : 'Ответить' }}
            </button>
          </div>
          <div><small>{{ timerLabel }}</small><strong v-if="clock">{{ clock }}</strong><p>{{ game.phase === 'buzz' ? 'Можно отвечать' : game.phase === 'reading' ? 'Дождитесь сигнала' : time === null ? 'Ведущий оценивает ответ' : answered ? 'Ваш ответ' : 'Отвечает ' + playerName(game.speaker) }}</p></div>
        </section>
        <p v-if="display && game.phase === 'answer'" class="display-speaker">Отвечает <strong>{{ playerName(game.speaker) }}</strong></p>
        <div v-if="game.verdict" class="verdict" :class="{good:game.verdict.correct}"><span>{{ game.verdict.correct ? '✓ Верно' : '× Неверно' }} · {{ playerName(game.verdict.player) }}</span><strong>{{ game.verdict.delta > 0 ? '+' : '' }}{{ game.verdict.delta }} очков</strong></div>
        <div v-if="host" class="answer-toolbar">
          <button class="icon-button" :title="answerVisible ? 'Скрыть ответ' : 'Показать ответ'" :aria-label="answerVisible ? 'Скрыть ответ' : 'Показать ответ'" @click="answerVisible = !answerVisible"><UiIcon :name="answerVisible ? 'eye' : 'eyeOff'"/></button>
          <div class="answer-private"><small>Ответ для ведущего</small><strong>{{ answerVisible ? game.question.answer : 'Скрыт' }}</strong></div>
          <button v-if="game.phase === 'reading'" :disabled="!connected" @click="emit('command','phase.advance')">Открыть приём сигналов</button>
          <button v-if="game.phase === 'review'" class="primary" :disabled="!connected" @click="emit('command','phase.advance')">Продолжить →</button>
          <button v-if="game.phase === 'review' && !game.publicAnswer" class="icon-button" title="Показать ответ всем" aria-label="Показать ответ всем" :disabled="!connected" @click="confirmAction = 'publish'"><UiIcon name="share"/></button>
          <button v-if="['reading','buzz','answer'].includes(game.phase)" class="icon-button" title="Пропустить вопрос" aria-label="Пропустить вопрос" :disabled="!connected" @click="confirmAction = 'skip'"><UiIcon name="skip"/></button>
        </div>
        <MediaView v-if="host && answerVisible && game.question.answerPhoto" :src="mediaPath(snapshot,game.question.answerPhoto)" :mime="game.question.answerMime" label="Медиа ответа" />
        <section v-if="host && game.signalOrder?.length" class="signal-order">
          <h3>Порядок сигналов</h3>
          <ol><li v-for="([id, delay], index) in game.signalOrder" :key="id"><span>{{ playerName(id) }}</span><b>{{ index === 0 ? 'Первый сигнал' : '+' + (delay / 1000).toLocaleString('ru-RU', { minimumFractionDigits: 3 }) + ' с' }}</b></li></ol>
          <small v-if="game.signalMissing?.length">Без сигнала · {{ game.signalMissing.map(playerName).join(', ') }}</small>
          <small v-else-if="game.signalMissing === null">Принимаем сигналы, отправленные до блокировки…</small>
        </section>
      </article>
    </div>
    <UiDialog v-if="host && adjusting" title="Управление очками" @close="adjusting = false">
      <div class="segmented score-modes">
        <button :aria-pressed="correctionMode === 'add'" @click="correctionMode = 'add'">Начислить</button>
        <button :aria-pressed="correctionMode === 'subtract'" @click="correctionMode = 'subtract'">Снять</button>
        <button :aria-pressed="correctionMode === 'transfer'" @click="correctionMode = 'transfer'">Передать</button>
      </div>
      <form id="score-form" class="edit" @submit.prevent="applyCorrection">
        <label>Игрок<select v-model="correction.player" required><option value="" disabled>Выберите игрока</option><option v-for="player in snapshot.players" :key="player.id" :value="player.id">{{ player.name }}</option></select></label>
        <label v-if="correctionMode === 'transfer'">Получатель<select v-model="correction.recipient" required><option value="" disabled>Выберите игрока</option>
          <option v-for="player in snapshot.players.filter(p=>p.id !== correction.player)" :key="player.id" :value="player.id">{{ player.name }}</option>
        </select></label>
        <label>Количество очков<input v-model.number="correction.amount" type="number" min="1" max="100000" required></label>
        <label>Причина<input v-model.trim="correction.reason" maxlength="120" required></label>
      </form>
      <template #actions><button @click="adjusting = false">Отмена</button><button class="primary" form="score-form" :disabled="!connected">Применить</button></template>
    </UiDialog>
    <UiDialog v-if="host && showJournal" title="Журнал игры" wide @close="showJournal = false">
      <ol v-if="journal?.length" class="game-journal"><li v-for="(item,i) in journal" :key="i"><strong>{{ playerName(item.player) }}</strong><span>{{ item.reason }}</span><b>{{ item.delta > 0 ? '+' : '' }}{{ item.delta }}</b></li></ol>
      <p v-else-if="journalFailed" role="alert">Не удалось открыть журнал.</p><p v-else>{{ journal ? 'Действий пока нет.' : 'Открываем журнал…' }}</p>
      <template #actions><button @click="showJournal = false">Закрыть</button></template>
    </UiDialog>
    <UiDialog v-if="host && transferOpen" title="Передача хода" @close="transferOpen = false">
      <p>Сейчас выбирает <strong>{{ playerName(game.chooser) }}</strong></p>
      <label>Кому передать<select v-model="turnRecipient"><option value="" disabled>Выберите игрока</option><option v-for="player in snapshot.players.filter(p => p.id !== game.chooser)" :key="player.id" :value="player.id">{{ player.name }}</option></select></label>
      <template #actions><button @click="transferOpen = false">Отмена</button><button class="primary" :disabled="!connected || !turnRecipient" @click="emit('command','turn.transfer',{player:turnRecipient}); transferOpen = false">Передать ход</button></template>
    </UiDialog>
    <UiDialog v-if="host && confirmAction" :title="confirmationDetails[confirmAction].title" @close="confirmAction = null">
      <p>{{ confirmationDetails[confirmAction].body }}</p><template #actions><button @click="confirmAction = null">Отмена</button><button :class="confirmAction === 'publish' ? 'primary' : 'danger'" :disabled="!connected" @click="confirmCommand">{{ confirmationDetails[confirmAction].button }}</button></template>
    </UiDialog>
    <div v-if="error || (host && game.phase !== 'finished')" class="lobby-foot round-toolbar">
      <p v-if="error" role="alert" class="error">{{ error }}</p>
      <template v-if="host && game.phase !== 'finished'">
        <button :disabled="!connected" @click="adjusting = !adjusting">± Очки</button>
        <button :disabled="!connected || game.phase !== 'field'" @click="turnRecipient = ''; transferOpen = true">Передать ход</button>
        <button @click="showJournal = !showJournal">Журнал</button>
        <button :disabled="!connected" class="danger" @click="confirmAction = 'finish'">Завершить игру</button>
        <button v-if="!game.paused" class="pause-action" :disabled="!connected" @click="emit('command','game.pause')"><UiIcon name="pause"/> Пауза</button>
      </template>
    </div>
  </section>
</template>
