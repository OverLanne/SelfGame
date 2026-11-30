<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { api, mediaPath, type GameView, type JournalEntry, type Snapshot } from './api'
import FinalRound from './FinalRound.vue'
import Results from './Results.vue'
import MediaView from './MediaView.vue'

const props = defineProps<{ snapshot: Snapshot; game: GameView; connected: boolean; receivedAt: number; error: string }>()
const emit = defineEmits<{ command: [type: string, payload?: object] }>()
const host = computed(() => props.snapshot.role === 'host')
const wideScreen = matchMedia('(min-width: 641px)').matches
const now = ref(performance.now())
const sent = ref('')
const amount = ref<number>()
const mediaPosition = ref(0)
watch(() => props.game.phaseId, () => { mediaPosition.value = 0 })
const playableQuestion = computed(() => !!props.game.question?.promptMime && !props.game.question.promptMime.startsWith('image/'))
const showJournal = ref(false)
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
const correction = ref({ player: '', delta: 0, reason: '' })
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
function confirmFinish() {
  if (window.confirm('Завершить игру досрочно и подвести итоги?')) emit('command', 'game.finish')
}
function buzz() {
  sent.value = props.game.phaseId
  emit('command', 'buzz.press')
}
</script>

<template>
  <section v-if="game.paused && !host" class="panel upload">
    <h1>Игра на паузе</h1><p>Ведущий приостановил игру.</p>
  </section>
  <div v-else-if="!game.paused && (game.phase === 'round' || game.phase === 'themes')" class="round-wrap">
    <section class="panel announcement" :key="game.phaseId">
      <small>{{ game.phase === 'themes' ? 'Раунд ' + game.round + ' · Темы' : snapshot.packName }}</small>
      <h1>{{ game.phase === 'round' ? 'Раунд ' + game.round : 'Темы раунда' }}</h1>
      <p v-if="game.phase === 'round'" class="firstTurn">Первым выбирает <b>{{ playerName(game.chooser) }}</b></p>
      <div v-else class="topicCards"><b v-for="(row, i) in game.rows" :key="row.name" :style="{ '--i': i }">{{ row.name }}</b></div>
    </section>
    <div v-if="host" class="hostRoundActions">
      <button :disabled="!connected" @click="emit('command','game.pause')">Ⅱ Пауза</button>
      <button :disabled="!connected" @click="emit('command', 'phase.advance')">{{ game.phase === 'round' ? 'К темам →' : 'Открыть поле →' }}</button>
    </div>
  </div>
  <section v-else class="panel round-game">
    <div class="panel-head"><div><small>{{ snapshot.packName }}</small><h1>{{ game.phase === 'finished' ? 'Итоги игры' : game.phase === 'final' ? 'Финал' : 'Раунд ' + game.round + ' из ' + game.rounds }}</h1></div>
      <span v-if="!connected" class="status">Соединение восстанавливается…</span>
      <span v-else-if="game.phase === 'field'" class="status">Выбирает {{ playerName(game.chooser) }}</span>
    </div>
    <Results v-if="game.phase === 'finished'" :players="snapshot.players" :game="game" />
    <div v-else class="columns round-columns" :class="{ 'player-round': !host }">
      <aside class="game-roster">
        <details :open="host || wideScreen">
          <summary>Игроки <small>{{ results.length }}</small></summary>
          <ol class="players round-roster">
            <li v-for="player in results" :key="player.id">
              <span>
                <span v-if="game.finalRound?.betReady.includes(player.id) && game.finalRound.stage === 'bets' || game.finalRound?.answerReady.includes(player.id) && game.finalRound.stage === 'answers'" class="ready-check" aria-label="Готово">✓</span>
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
          <button v-if="game.phase === 'reading'" :disabled="!connected" @click="emit('command','board.skip')">Пропустить вопрос</button>
          <button class="primary" :disabled="!connected" @click="emit('command','game.pause')">Продолжить</button>
        </div>
      </section>
      <FinalRound v-else-if="game.finalRound" :final="game.finalRound" :snapshot="snapshot" :connected="connected"
        @command="(type, payload) => emit('command', type, payload)" />
      <div v-else-if="game.phase === 'field'" class="game-board">
        <div v-for="(row, i) in game.rows" :key="row.name" class="game-row">
          <strong>{{ row.name }}</strong>
          <button v-for="(cell, j) in row.cells" :key="j" :disabled="!connected || !game.canChoose || cell.used"
            :aria-label="row.name + ', ' + cell.points" @click="emit('command', 'board.choose', { row: i, column: j })">{{ cell.used ? '—' : cell.points }}</button>
        </div>
      </div>
      <article v-else-if="game.event" class="live-question">
        <div class="question-meta"><span>{{ game.event.topic }} · {{ game.event.points }} очков</span><span v-if="time !== null">{{ time }} с</span></div>
        <h2>{{ game.phase === 'cat' ? 'Кот в мешке' : 'Аукцион' }}</h2>
        <template v-if="game.phase === 'cat'">
          <p>Передаёт {{ playerName(game.chooser) }}</p>
          <div v-if="game.event.canAssign" class="host-actions">
            <button v-for="player in snapshot.players.filter(item => item.id !== game.chooser)" :key="player.id" :disabled="!connected"
              @click="emit('command','cat.assign',{ player: player.id })">{{ player.name }}</button>
          </div>
        </template>
        <template v-else>
          <p>{{ game.event.top ? playerName(game.event.top[0]) + ' · ' + game.event.top[1] + ' очков' : 'Ожидаем первую ставку' }}</p>
          <form v-if="game.event.canBid && maximumBid >= (game.event.top ? game.event.top[1] + 1 : game.event.points)" class="edit"
            @submit.prevent="emit('command','auction.bid',{ amount })">
            <label>Ваша ставка<input v-model.number="amount" type="number" required
              :min="game.event.top ? game.event.top[1] + 1 : game.event.points" :max="maximumBid"></label>
            <button :disabled="!connected">Поставить</button>
          </form>
          <button v-if="host" class="primary" :disabled="!connected" @click="emit('command','phase.advance')">Закрыть торги</button>
        </template>
      </article>
      <article v-else-if="game.question" class="live-question">
        <div class="question-meta"><span>{{ game.question.points }} очков</span><span v-if="time !== null">{{ time }} с</span></div>
        <h2>{{ game.question.prompt }}</h2>
        <p v-if="game.speaker && game.phase === 'answer'" class="speaker">{{ answered ? 'Ваш ответ' : 'Отвечает ' + playerName(game.speaker) }}</p>
        <div v-if="!host && ['reading','buzz','answer'].includes(game.phase)" class="buzz-wrap">
          <div class="buzz-ring" :style="{ '--remaining': buzzProgress + '%' }">
            <button class="buzz" :disabled="!connected || !game.canBuzz || sent === game.phaseId" @click="buzz">
              {{ game.phase === 'answer' ? (time === null ? 'Ожидаем решения' : 'Сигнал закрыт') : 'Ответить' }}
            </button>
          </div>
        </div>
        <div v-if="game.question.promptPhoto || game.question.answer || game.question.answerPhoto || (playableQuestion && game.phase === 'reading')" class="question-content">
          <MediaView v-if="game.question.promptPhoto && (!playableQuestion || host && game.phase === 'reading')"
            :src="mediaPath(snapshot,game.question.promptPhoto)" :mime="game.question.promptMime" label="Медиа вопроса"
            :autoplay="game.settings.autoplay && playableQuestion" :position="mediaPosition" :cutoff-ms="game.question.cutoffMs"
            @position="mediaPosition = $event" @ended="game.phase === 'reading' && emit('command','phase.advance')" />
          <p v-else-if="playableQuestion && game.phase === 'reading'">Запись воспроизводится у ведущего.</p>
          <div v-if="game.question.answer || game.question.answerPhoto" class="question-answer">
            <p v-if="game.question.answer">Ответ · {{ game.question.answer }}</p>
            <MediaView v-if="game.question.answerPhoto && (host || !game.question.answerMime || game.question.answerMime.startsWith('image/'))"
              :src="mediaPath(snapshot,game.question.answerPhoto)" :mime="game.question.answerMime" label="Медиа ответа" />
          </div>
        </div>
        <div v-if="host" class="host-actions">
          <button v-if="game.phase === 'reading'" :disabled="!connected" @click="emit('command', 'phase.advance')">Открыть приём сигналов</button>
          <template v-if="game.phase === 'answer'">
            <button :disabled="!connected" @click="emit('command', 'answer.judge', { correct: true })">✓ Верно</button>
            <button :disabled="!connected" @click="emit('command', 'answer.judge', { correct: false })">× Неверно</button>
          </template>
          <button v-if="game.phase === 'review'" :disabled="!connected" @click="emit('command', 'phase.advance')">Продолжить →</button>
          <button v-if="game.phase === 'review' && !game.publicAnswer" :disabled="!connected" @click="emit('command','answer.publish')">Показать ответ всем</button>
          <button v-if="['reading','buzz','answer'].includes(game.phase)" :disabled="!connected" @click="emit('command','board.skip')">Пропустить</button>
        </div>
        <section v-if="game.signalOrder?.length" class="signal-order">
          <h3>Порядок сигналов</h3>
          <ol><li v-for="([id, delay], index) in game.signalOrder" :key="id">
            <span>{{ playerName(id) }}</span><b>{{ index === 0 ? 'Первый сигнал' : '+' + (delay / 1000).toLocaleString('ru-RU', { minimumFractionDigits: 3 }) + ' с' }}</b>
          </li></ol>
          <small v-if="game.signalMissing?.length">Без сигнала · {{ game.signalMissing.map(playerName).join(', ') }}</small>
          <small v-else-if="game.signalMissing === null">Принимаем сигналы, отправленные до блокировки…</small>
        </section>
      </article>
    </div>
    <form v-if="host && adjusting && game.phase !== 'finished'" class="lobby-settings edit" @submit.prevent="emit('command','score.adjust',correction); adjusting = false">
      <h2>Коррекция счёта</h2>
      <label>Игрок<select v-model="correction.player" required><option value="" disabled>Выберите игрока</option>
        <option v-for="player in snapshot.players" :key="player.id" :value="player.id">{{ player.name }}</option></select></label>
      <label>Изменение очков<input v-model.number="correction.delta" type="number" min="-100000" max="100000" required></label>
      <label>Причина<input v-model.trim="correction.reason" maxlength="120" required></label>
      <button :disabled="!connected">Применить</button>
    </form>
    <section v-if="host && showJournal" class="lobby-settings"><h2>Журнал игры</h2>
      <ol v-if="journal?.length"><li v-for="(item,i) in journal" :key="i">{{ playerName(item.player) }} · {{ item.reason }} · {{ item.delta > 0 ? '+' : '' }}{{ item.delta }}</li></ol>
      <p v-else-if="journalFailed" role="alert">Не удалось открыть журнал.</p>
      <p v-else>{{ journal ? 'Действий пока нет.' : 'Открываем журнал…' }}</p>
    </section>
    <div v-if="error || (host && game.phase !== 'finished')" class="lobby-foot">
      <p v-if="error" role="alert" class="error">{{ error }}</p>
      <template v-if="host && game.phase !== 'finished'">
        <button :disabled="!connected" @click="adjusting = !adjusting">± Очки</button>
        <button @click="showJournal = !showJournal">Журнал</button>
        <button :disabled="!connected" @click="confirmFinish()">Завершить игру</button>
        <button v-if="!game.paused" :disabled="!connected" @click="emit('command','game.pause')">Ⅱ Пауза</button>
      </template>
    </div>
  </section>
</template>
