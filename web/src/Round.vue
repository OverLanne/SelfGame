<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import type { GameView, Snapshot } from './api'

const props = defineProps<{ snapshot: Snapshot; game: GameView; connected: boolean; receivedAt: number }>()
const emit = defineEmits<{ command: [type: string, payload?: object] }>()
const host = computed(() => props.snapshot.role === 'host')
const now = ref(performance.now())
const sent = ref('')
const playerName = (id: string | null) => props.snapshot.players.find(player => player.id === id)?.name ?? '—'
const time = computed(() => props.game.remainingMs === null ? null :
  Math.max(0, Math.ceil((props.game.remainingMs - Math.max(0, now.value - props.receivedAt)) / 1000)))
const results = computed(() => [...props.snapshot.players].sort((a, b) => points(b.id) - points(a.id)))
const points = (id: string) => props.game.scores[id] ?? 0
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
  <div v-if="game.phase === 'round' || game.phase === 'themes'" class="round-wrap">
    <section class="panel announcement" :key="game.phaseId">
      <small>{{ game.phase === 'themes' ? 'Раунд ' + game.round + ' · Темы' : snapshot.packName }}</small>
      <h1>{{ game.phase === 'round' ? 'Раунд ' + game.round : 'Темы раунда' }}</h1>
      <p v-if="game.phase === 'round'" class="firstTurn">Первым выбирает <b>{{ playerName(game.chooser) }}</b></p>
      <div v-else class="topicCards"><b v-for="(row, i) in game.rows" :key="row.name" :style="{ '--i': i }">{{ row.name }}</b></div>
    </section>
    <div v-if="host" class="hostRoundActions">
      <button :disabled="!connected" @click="emit('command', 'phase.advance')">{{ game.phase === 'round' ? 'К темам →' : 'Открыть поле →' }}</button>
    </div>
  </div>
  <section v-else class="panel round-game">
    <div class="panel-head"><div><small>{{ snapshot.packName }}</small><h1>{{ game.phase === 'finished' ? 'Итоги игры' : 'Раунд ' + game.round + ' из ' + game.rounds }}</h1></div>
      <span v-if="!connected" class="status">Соединение восстанавливается…</span>
      <span v-else-if="game.phase === 'field'" class="status">Выбирает {{ playerName(game.chooser) }}</span>
    </div>
    <div class="columns round-columns">
      <aside><h2>Игроки</h2><ol class="players round-roster"><li v-for="player in results" :key="player.id">{{ player.name }}<b>{{ points(player.id) }}</b></li></ol></aside>
      <div v-if="game.phase === 'field'" class="game-board">
        <div v-for="(row, i) in game.rows" :key="row.name" class="game-row">
          <strong>{{ row.name }}</strong>
          <button v-for="(cell, j) in row.cells" :key="j" :disabled="!connected || !game.canChoose || cell.used"
            :aria-label="row.name + ', ' + cell.points" @click="emit('command', 'board.choose', { row: i, column: j })">{{ cell.used ? '—' : cell.points }}</button>
        </div>
      </div>
      <article v-else-if="game.question" class="live-question">
        <div class="question-meta"><span>{{ game.question.points }} очков</span><span v-if="time !== null">{{ time }} с</span></div>
        <h2>{{ game.question.prompt }}</h2>
        <p v-if="game.question.answer">Ответ · {{ game.question.answer }}</p>
        <p v-if="game.speaker && game.phase === 'answer'" class="speaker">{{ answered ? 'Ваш ответ' : 'Отвечает ' + playerName(game.speaker) }}</p>
        <div v-if="!host && ['reading','buzz','answer'].includes(game.phase)" class="buzz-wrap">
          <button class="buzz" :disabled="!connected || !game.canBuzz || sent === game.phaseId" @click="buzz">
            {{ game.phase === 'answer' ? 'Сигнал закрыт' : 'Ответить' }}
          </button>
        </div>
        <div v-if="host" class="host-actions">
          <button v-if="game.phase === 'reading'" :disabled="!connected" @click="emit('command', 'phase.advance')">Открыть приём сигналов</button>
          <template v-if="game.phase === 'answer'">
            <button :disabled="!connected" @click="emit('command', 'answer.judge', { correct: true })">✓ Верно</button>
            <button :disabled="!connected" @click="emit('command', 'answer.judge', { correct: false })">× Неверно</button>
          </template>
          <button v-if="game.phase === 'review'" :disabled="!connected" @click="emit('command', 'phase.advance')">Продолжить →</button>
        </div>
        <section v-if="game.signalOrder?.length" class="signal-order">
          <h3>Порядок сигналов</h3>
          <ol><li v-for="([id, delay], index) in game.signalOrder" :key="id">
            <span>{{ playerName(id) }}</span><b>{{ index === 0 ? 'Первый сигнал' : '+' + (delay / 1000).toLocaleString('ru-RU', { minimumFractionDigits: 3 }) + ' с' }}</b>
          </li></ol>
        </section>
      </article>
    </div>
  </section>
</template>
