<script setup lang="ts">
import QuizOptions from './QuizOptions.vue'
import RiskFreeTicket from "./RiskFreeTicket.vue"
import QuestionPreparation from "./QuestionPreparation.vue"
import { computed } from 'vue'
import type { GameView, Snapshot } from './api'
import { mediaPath } from './api'
import { clockLabel } from './gameLabels'
import UiIcon from './UiIcon.vue'
import MediaView from './MediaView.vue'

const props = defineProps<{ game: GameView; snapshot: Snapshot; remaining: number | null; showSignals: boolean }>()
const name = (id?: string | null) => props.snapshot.players.find(player => player.id === id)?.name ?? '—'
const recipient = computed(() => props.game.displaySelection?.recipient)
const cat = computed(() => props.game.phase === 'cat' || !!recipient.value && ['preparing','reading','answer'].includes(props.game.phase) && !props.game.publicAnswer)
const auction = computed(() => props.game.phase === 'auction')
const meta = computed(() => props.game.question ?? props.game.event ?? props.game.displaySelection)
const timerLabel = computed(() => ({
  auction: 'До конца торгов', reading: 'Время на чтение', buzz: 'До конца приёма сигналов', answer: 'Время на ответ',
} as Record<string,string>)[props.game.phase])
const duration = computed(() => props.game.phase === 'reading' ? props.game.settings.read :
  props.game.phase === 'answer' ? props.game.settings.answer : props.game.settings.buzz)
const timed = computed(() => !props.game.publicAnswer && !props.showSignals && timerLabel.value &&
  (props.remaining !== null || props.game.phase === 'answer' && !props.game.settings.unlimitedAnswer))
const clock = computed(() => clockLabel(Math.ceil((props.remaining ?? 0) / 1000) * 1000))
const progress = computed(() => Math.min(100,(props.remaining ?? 0) / (duration.value * 10)))
const q = computed(() => props.game.question)
const media = computed(() => props.game.publicAnswer ? q.value?.answerPhoto : q.value?.promptPhoto)
const mime = computed(() => props.game.publicAnswer ? q.value?.answerMime : q.value?.promptMime)
</script>

<template>
  <article class="game-board display-stage" :class="{ 'event-option': cat || auction }">
    <div v-if="cat || auction" class="event-heading"><span class="stage-icon"><UiIcon :name="cat ? 'cat' : 'auction'"/></span>
      <div><small>Особое событие</small><h2>{{ cat ? 'Кот в мешке' : 'Аукцион' }}</h2></div>
      <span v-if="meta" class="q-tag">{{ meta.topic }} · {{ meta.points }} очков</span>
    </div>
    <div v-else class="game-panel-head"><h2>{{ game.publicAnswer ? 'Разбор вопроса' : 'Вопрос' }}</h2>
      <span v-if="meta" class="q-tag">{{ meta.topic }} · {{ meta.points }} очков</span>
    </div>
    <template v-if="cat">
      <div class="event-ticket"><div class="ticket-stub"><strong>{{ meta?.points }}</strong><small>очков</small></div>
        <div><small>{{ meta?.topic }}</small><h3>{{ q?.prompt || (recipient ? 'Вопрос передан' : 'Кому достанется вопрос?') }}</h3><QuizOptions :options="q?.options"/></div></div>
      <div class="cat-route"><div class="person-box"><small>От кого</small><b>{{ game.chooser ? name(game.chooser) : snapshot.hostName }}</b></div>
        <span aria-hidden="true">→</span><div class="person-box" :class="{ pending: !recipient }"><small>Кому</small><b>{{ recipient ? name(recipient) : 'Ещё не выбран' }}</b></div></div>
    </template>
    <div v-if="timed" class="phase-timer"><div><span>{{ timerLabel }}<template v-if="cat && game.phase === 'answer'"> · {{ name(recipient) }}</template></span><b>{{ clock }}</b></div>
      <div class="timer-track" role="progressbar" :aria-label="timerLabel" :aria-valuenow="Math.round(progress)" aria-valuemin="0" aria-valuemax="100"><i :style="{width:progress+'%'}"/></div>
    </div>
    <div v-if="auction && game.event" class="auction-split host-event">
      <div class="event-hero"><small>{{ game.event.top ? 'Текущая ставка' : 'Начальная ставка' }}</small><h3>{{ game.event.top?.[1] ?? game.event.points }} <small>очков</small></h3>
        <p>{{ game.event.top ? 'Лидирует ' + name(game.event.top[0]) : 'Ожидаем первую ставку' }}</p></div>
      <section class="bid-history"><h4>Ход торгов</h4><ol v-if="game.event.bids?.length || game.event.top">
        <li v-for="([id,bid],i) in game.event.bids ?? (game.event.top ? [game.event.top] : [])" :key="i"><small>{{ String(i+1).padStart(2,'0') }}</small><span>{{ name(id) }}</span><strong>{{ bid }}</strong></li></ol>
        <small v-else>Ставок пока нет</small></section>
    </div>
    <template v-if="!cat && !auction">
      <div v-if="game.phase === 'answer' && !game.publicAnswer && !showSignals" class="display-answerer"><small>Отвечает</small><strong>{{ name(game.speaker) }}</strong></div>
      <RiskFreeTicket v-if="game.riskFree && q" :event="game.riskFree" :title="'Личный вопрос · ' + name(game.riskFree.recipient)"/>
      <div class="phase-stage">
        <RiskFreeTicket v-if="game.phase === 'preparing' && game.riskFree" :event="game.riskFree" intro :title="'Личный вопрос · ' + name(game.riskFree.recipient)"/>
        <QuestionPreparation v-else-if="game.phase === 'preparing'" :seconds="game.settings.prepare ?? 2" :remaining="remaining"/>
        <template v-else><small v-if="game.publicAnswer">Правильный ответ</small><h3>{{ game.publicAnswer ? q?.answer : q?.prompt }}</h3><QuizOptions v-if="!game.publicAnswer" :options="q?.options"/></template>
      </div>
      <div v-if="game.publicAnswer" class="phase-foot"><strong>Вопрос</strong><span>{{ q?.prompt }}</span></div>
      <div v-else-if="game.phase === 'review'" class="phase-foot"><strong>Ответ скрыт</strong><span>Ожидаем решения ведущего</span></div>
      <div v-else-if="showSignals" class="phase-foot"><strong>Первый сигнал</strong><span>{{ name(game.signalOrder?.[0]?.[0]) }}</span></div>
    </template>
    <MediaView v-if="media" :key="String(game.publicAnswer) + media" :start-ms="game.publicAnswer ? q?.answerClip?.startMs : q?.promptStartMs" :cutoff-ms="game.publicAnswer ? q?.answerClip?.endMs : q?.cutoffMs" :src="mediaPath(snapshot,media)" :mime="mime ?? null" :label="game.publicAnswer ? 'Медиа ответа' : 'Медиа вопроса'"/>
    <p v-else-if="game.phase === 'reading' && mime && !mime.startsWith('image/')">Запись воспроизводится у ведущего.</p>
    <div v-if="game.verdict" class="verdict" :class="{good:game.verdict.correct}"><strong>{{ name(game.verdict.player) }} · {{ game.verdict.correct ? 'Верно' : 'Неверно' }}</strong><b>{{ game.verdict.delta > 0 ? '+' : '' }}{{ game.verdict.delta }}</b></div>
  </article>
</template>

<style scoped>
.q-tag { display: inline-flex; align-items: center; gap: 9px; color: #c4cbff; font-size: 14px; font-weight: 600; }
.phase-stage { display: grid; min-height: 228px; align-content: center; justify-items: center; gap: 12px; text-align: center; border: 1px solid #343749; border-radius: 9px; padding: 24px 16px; background: radial-gradient(ellipse at 50% 120%,#292e4c,#1a1b23 76%); }
.phase-stage h3 { max-width: 23ch; margin: 0; font-size: clamp(26px,3.4vw,46px); line-height: 1.12; letter-spacing: -.035em; }
.phase-stage p { color: #c0c1ce; }
.stage-icon { display: grid; place-items: center; width: 40px; height: 40px; border: 1px solid #454b6d; border-radius: 9px; color: #c5ccff; background: #292d46; }
.stage-icon .ui-icon { width: 23px; height: 23px; }
.phase-timer { margin: 0 0 13px; }
.phase-timer > div:first-child,.phase-foot { display: flex; justify-content: space-between; align-items: baseline; gap: 8px; flex-wrap: wrap; }
.phase-timer > div:first-child { margin-bottom: 5px; color: #c4c6d7; font-size: 14px; }
.phase-timer b { color: #edefff; font-variant-numeric: tabular-nums; }
.phase-foot { background: #1d1e29; border: 1px solid #383b4e; border-radius: 8px; padding: 11px 15px; margin-top: 12px; }
.phase-foot span { color: #b9bccc; }
.event-option { --edge: #393c50; --card: #1d1e29; }
.event-heading { display: flex; gap: 12px; align-items: center; }
.event-heading { margin-bottom: 20px; }
.event-heading h2,.event-option h3,.event-option p { margin: 0; }
.event-heading h2 { font-size: 23px; line-height: 1.15; }
.event-heading .q-tag { margin-left: auto; }
.event-heading small,.event-option p { color: #b7bacb; }
.person-box,.event-hero,.event-ticket { background: var(--card); border: 1px solid var(--edge); border-radius: 10px; padding: 18px; }
.person-box { display: grid; gap: 6px; }
.person-box b { font-size: 22px; }
.person-box.pending { border-style: dashed; color: #c6c8d6; }
.auction-split { grid-template-columns: minmax(0,1fr) minmax(0,1.3fr); }
.event-hero { display: grid; gap: 7px; align-content: center; background: radial-gradient(ellipse at bottom,#292f4e,#1a1b26 85%); }
.event-hero h3 { font-size: 36px; }
.event-hero h3 small { font-size: 16px; }
.event-ticket { display: grid; grid-template-columns: 27% 1fr; align-items: center; gap: 20px; margin-bottom: 12px; background: linear-gradient(125deg,#292d48,#1a1b24); }
.ticket-stub { display: grid; align-content: center; border-right: 1px dashed #606785; min-height: 110px; }
.ticket-stub strong { font-size: 48px; line-height: 1.15; color: #c5cdff; }
.event-ticket h3 { font-size: 25px; margin: 4px 0; }
.cat-route { display: grid; grid-template-columns: 1fr auto 1fr; align-items: center; gap: 12px; }
.event-option .auction-split .bid-history { border: 0; border-radius: 0; padding: 0; background: transparent; }
.display-stage { display: block; min-width: 0; }
.display-stage .game-panel-head { min-height: 29px; margin-bottom: 16px; }
.auction-split { display: grid; gap: 12px; }
.cat-route + .phase-timer { margin: 16px 0 0; }
.display-stage :is(h2,h3,b,strong,p) { overflow-wrap: anywhere; }
@media(max-width:600px){
  .event-heading { flex-wrap: wrap; }
  .auction-split { grid-template-columns: 1fr; }
  .cat-route { gap: 6px; }
  .cat-route .person-box { padding: 10px; min-width: 0; }
  .cat-route .person-box b { font-size: 16px; }
  .phase-stage { min-height: 195px; }
}
</style>
