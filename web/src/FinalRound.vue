<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import MediaView from './MediaView.vue'
import { mediaPath, type FinalView, type Snapshot } from './api'

const props = defineProps<{ final: FinalView; snapshot: Snapshot; connected: boolean }>()
const emit = defineEmits<{command: [type: string, payload?: object]}>()
const bet = ref<number>(0)
const answer = ref('')
const showList = ref(false)
const me = computed(() => props.snapshot.playerId ?? '')
const host = computed(() => props.snapshot.role === 'host')
const points = computed(() => Math.max(0, props.snapshot.game?.scores[me.value] ?? 0))
const ready = computed(() => props.final.stage === 'bets' ? props.final.betReady : props.final.answerReady)
const name = (id: string) => props.snapshot.players.find(player => player.id === id)?.name ?? '—'
watch(() => props.final.stage, () => { showList.value = false })
</script>

<template>
  <article class="live-question final-scene">
    <small>Финал</small>
    <h2>{{ final.stage === 'themes' ? 'Исключение тем' : final.stage === 'bets' ? 'Закрытые ставки' : final.stage === 'answers' ? 'Последний вопрос' : 'Пошаговый разбор' }}</h2>
    <template v-if="final.stage === 'themes'">
      <p>Исключает тему · {{ name(final.turn ?? '') }}</p>
      <div class="topicCards">
        <button v-for="(theme, index) in final.themes" :key="theme" :disabled="!connected || final.turn !== me"
          @click="emit('command','final.exclude',{index})">{{ theme }}</button>
      </div>
    </template>
    <template v-else>
      <p>{{ final.themes[0] }}</p>
      <h3 v-if="final.prompt">{{ final.prompt }}</h3>
      <MediaView v-if="final.promptPhoto && (host || !final.promptMime || final.promptMime.startsWith('image/'))"
        :src="mediaPath(snapshot,final.promptPhoto)" :mime="final.promptMime" label="Медиа финального вопроса" />
      <div v-if="final.stage === 'bets' || final.stage === 'answers'" class="question-meta">
        <span>Готовы · {{ ready.length }} / {{ final.participants.length }}</span>
        <button v-if="host" title="Открыть список" aria-label="Открыть список" :aria-expanded="showList" @click="showList = !showList">☷</button>
      </div>
      <ul v-if="host && showList" class="players">
        <li v-for="id in final.participants" :key="id">
          <strong>{{ name(id) }}</strong>
          <span v-if="final.stage === 'bets'">{{ final.bets?.[id] ?? 'Ожидаем ставку' }}</span>
          <span v-else>{{ ready.includes(id) ? final.answers?.[id] ?? 'Пропуск' : 'Ожидаем ответ' }}</span>
        </li>
      </ul>
      <form v-if="!host && final.stage === 'bets' && !final.betReady.includes(me)" class="edit" @submit.prevent="emit('command','final.bet',{amount:bet})">
        <label>Ваша ставка<input v-model.number="bet" type="number" min="0" :max="points" required></label>
        <button class="primary" :disabled="!connected">Подтвердить ставку</button>
      </form>
      <form v-if="!host && final.stage === 'answers' && !final.answerReady.includes(me)" class="edit" @submit.prevent="emit('command','final.answer',{answer})">
        <label>Ваш ответ<textarea v-model="answer" required maxlength="4000"></textarea></label>
        <div class="host-actions"><button type="button" :disabled="!connected" @click="emit('command','final.answer',{answer:null})">Пропустить</button>
          <button class="primary" :disabled="!connected">Отправить</button></div>
      </form>
      <template v-if="final.stage === 'reveal'">
        <p v-if="final.solution">Ответ · {{ final.solution }}</p>
        <MediaView v-if="final.answerPhoto && (host || !final.answerMime || final.answerMime.startsWith('image/'))"
          :src="mediaPath(snapshot,final.answerPhoto)" :mime="final.answerMime" label="Медиа финального ответа" />
        <div v-if="final.revealed" class="revealed">
          <h3>{{ name(final.revealed.player) }}</h3>
          <p>{{ final.revealed.answer ?? 'Пропуск' }}</p>
          <small>Ставка · {{ final.revealed.bet }}</small>
          <strong v-if="final.revealed.delta !== null">{{ final.revealed.delta > 0 ? '+' : '' }}{{ final.revealed.delta }} очков</strong>
        </div>
        <div v-if="host" class="host-actions">
          <template v-if="final.revealed && final.revealed.delta === null">
            <button :disabled="!connected || final.revealed.answer === null" @click="emit('command','final.judge',{correct:true})">✓ Верно</button>
            <button :disabled="!connected" @click="emit('command','final.judge',{correct:false})">× Неверно</button>
          </template>
          <button v-else class="primary" :disabled="!connected" @click="emit('command','final.next')">
            {{ final.canFinish ? 'Подвести итоги' : final.revealed ? 'Показать следующий ответ' : 'Показать первый ответ' }}
          </button>
        </div>
        <p v-else-if="!final.revealed">Ведущий открывает ответы по очереди.</p>
      </template>
    </template>
  </article>
</template>
