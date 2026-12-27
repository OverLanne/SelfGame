<script setup lang="ts">
import SignalClock from './SignalClock.vue'
import { readTiming } from './useDeckMotion'
import DeckLayers from './DeckLayers.vue'
import DeckCard from './DeckCard.vue'
import AnswerRail from './AnswerRail.vue'
import DeckGlyph from './DeckGlyph.vue'
import { computed, ref, watch } from 'vue'
import type { GameView, Snapshot } from './api'
import { mediaPath } from './api'
import { clockLabel } from './gameLabels'

import MediaView from './MediaView.vue'

const props = defineProps<{ closing: boolean; game: GameView; snapshot: Snapshot; remaining: number | null }>()
const name = (id?: string | null) => props.snapshot.players.find(player => player.id === id)?.name ?? '—'
const cat = computed(() => props.game.phase === 'cat')
const auction = computed(() => props.game.phase === 'auction')
const meta = computed(() => props.game.question ?? props.game.event ?? props.game.displaySelection)
const timerLabel = 'До конца торгов'
const timed = computed(() => !props.game.publicAnswer && props.remaining !== null)
const clock = computed(() => clockLabel(props.remaining ?? 0))
const progress = computed(() => Math.min(100,(props.remaining ?? 0) / (props.game.settings.buzz * 10)))
const bids = computed(() => {
  const event = props.game.event
  const history = event?.bids ?? (event?.top ? [event.top] : [])
  return history.slice(-4).map(([id,bid], i, list) => ({
    id, bid, number: String(history.length - list.length + i + 1).padStart(2, '0'),
  }))
})
const q = computed(() => props.game.question)
// Keep the question and its attachment on the same face until the winner rail folds.
const published = computed(() => props.game.publicAnswer && !props.closing)
// The host can start playback during the fold, before the answer player mounts.
const answerReceivedAt = ref(performance.now())
watch(() => props.game.mediaPlayback?.answer, () => { answerReceivedAt.value = performance.now() })
const media = computed(() => published.value ? q.value?.answerPhoto : q.value?.promptPhoto)
const mime = computed(() => published.value ? q.value?.answerMime : q.value?.promptMime)
// Keep the same picture through reading, buzz and judging. Only recordings
// need a new player when the server clears playback for a new phase.
const mediaKey = computed(() => {
  const phase = mime.value && !mime.value.startsWith('image/') ? props.game.phaseId : ''
  return phase + ':' + published.value + ':' + media.value
})
const nominees = computed(() => props.snapshot.players.filter(p => p.id !== props.game.chooser &&
  (props.game.participants?.includes(p.id) ?? true)))
const missed = ref(false)
watch([() => props.game.verdict?.player, () => props.game.phase, () => props.game.publicAnswer], (_, __, cleanup) => {
  const g = props.game
  missed.value = !!g.verdict && !g.verdict.correct && !g.publicAnswer && ['buzz','review'].includes(g.phase)
  if (missed.value) {
    const id = setTimeout(() => { missed.value = false }, 1250)
    cleanup(() => clearTimeout(id))
  }
}, { immediate: true })
const rail = computed(() => {
  const g = props.game
  if (g.publicAnswer) return ''
  if (g.phase === 'reading' && timed.value) return 'reading'
  if (g.phase === 'answer') return 'answer'
  if (g.phase === 'review' && g.verdict?.correct) return 'right'
  return missed.value ? 'wrong' : ''
})
</script>

<template>
  <article class="game-board display-stage" :class="{ 'event-option': cat || auction, 'answer-with-visual': published && media && !mime?.startsWith('audio/') }">
    <div class="game-panel-head"><h2>{{ published ? 'Разбор вопроса' : 'Вопрос' }}</h2>
      <SignalClock v-if="game.phase === 'buzz' && !game.paused && remaining !== null" :remaining="remaining" :seconds="game.settings.buzz"/>
      <small>{{ game.played }} / {{ game.roundQuestions }} сыграно</small></div>
    <div v-if="cat || auction" class="match">
      <DeckLayers/>
    <div class="event-heading"><DeckGlyph :kind="game.phase"/>
      <div><h2>{{ cat ? 'Кот в мешке' : 'Аукцион' }}</h2></div>
      <span v-if="meta" class="q-tag">{{ meta.topic }} · {{ meta.points }} очков</span>
    </div>
    <template v-if="cat">
      <div class="cat-route"><div class="person-box"><small>Передаёт</small><b>{{ game.chooser ? name(game.chooser) : snapshot.hostName }}</b><span v-if="game.chooser">{{ game.scores[game.chooser] ?? 0 }} очков</span></div>
        <span aria-hidden="true">→</span><div class="person-box" :class="{ pending: !game.event?.nominee }"><small>Кому</small><b>{{ game.event?.nominee ? name(game.event.nominee) : 'Выбор…' }}</b><span v-if="game.event?.nominee">{{ game.scores[game.event.nominee] ?? 0 }} очков</span></div></div>
      <div class="nominees"><b v-for="p in nominees" :key="p.id" :class="{ nominated: p.id===game.event?.nominee }">{{ p.name }} · {{ game.scores[p.id] ?? 0 }}</b></div>
      <p>{{ game.event?.nominee ? 'Ожидаем подтверждения ведущего' : 'Выбирают получателя вопроса' }}</p>
    </template>
    <div v-if="timed && auction" class="phase-timer"><div><span>{{ timerLabel }}</span><b>{{ clock }}</b></div>
      <div class="timer-track" role="progressbar" :aria-label="timerLabel" :aria-valuenow="Math.round(progress)" aria-valuemin="0" aria-valuemax="100"><i :style="{width:progress+'%'}"/></div>
    </div>
    <div v-if="auction && game.event" class="auction-split host-event">
      <div class="event-hero"><small>{{ game.event.top ? 'Текущая ставка' : 'Начальная ставка' }}</small><h3>{{ game.event.top?.[1] ?? 100 }} <small>очков</small></h3>
        <p>{{ game.event.top ? 'Лидирует ' + name(game.event.top[0]) : 'Ожидаем первую ставку' }}</p></div>
      <section class="bid-history"><h4>Ход торгов</h4><ol v-if="bids.length">
        <li v-for="{id,bid,number} in bids" :key="bid" :class="{ nominated: bid===game.event.top?.[1] }"><small>{{ number }}</small><span>{{ name(id) }}</span><strong>{{ bid }}</strong></li></ol>
        <small v-else>Ставок пока нет</small></section>
    </div>
    </div>
    <template v-if="q">
      <div class="display-deck" :style="readTiming(game.settings.read)" :class="[rail, { 'with-media': media }]">
        <DeckCard :auto-reveal="game.autoReveal" :question="q" :position="game.boardPosition" :published="published"><DeckLayers/></DeckCard>
        <Transition name="withdraw" :css="!game.publicAnswer"><AnswerRail v-if="rail || closing" :mode="closing ? 'right' : rail" :game="game" :snapshot="snapshot" :remaining="remaining"/></Transition>
      </div>
    </template>
    <figure v-if="media" class="display-question-media">
      <MediaView :expanded="game.mediaExpanded && published === game.publicAnswer" :key="mediaKey"
        :start-ms="published ? q?.answerClip?.startMs : game.mediaPlayback?.prompt?.full ? 0 : q?.promptStartMs"
        :cutoff-ms="published ? q?.answerClip?.endMs : game.mediaPlayback?.prompt?.full ? null : q?.cutoffMs"
        :initial-playback-at="published ? answerReceivedAt : undefined"
        :playback="published ? game.mediaPlayback?.answer : game.mediaPlayback?.prompt"
        :src="mediaPath(snapshot,media)" :mime="mime ?? null" :label="published ? 'Медиа ответа' : 'Медиа вопроса'" :paused="closing" remote/>
      <figcaption v-if="mime && !mime.startsWith('image/')">{{ mime.startsWith('audio/') ? 'Аудио' : 'Видео' }}{{ published ? ' ответа' : ' вопроса' }}</figcaption>
    </figure>
  </article>
</template>

<style scoped>
.display-question-media { width:fit-content; max-width:min(720px,100%); margin:12px auto 0; overflow:hidden; background:#16171f; border:1px solid #37394a; border-radius:8px; }
.display-question-media :deep(.audio-view) { width:min(560px,75vw); max-width:100%; }
.display-question-media :deep(img),.display-question-media :deep(video) {
  display:block; width:auto; height:auto; max-width:100%; max-height:min(27vh,380px);
  margin:0 auto; object-fit:contain;
}
.display-question-media :deep(.video-playback) { display:grid; justify-items:center; }
.display-question-media figcaption { padding:8px 12px; color:#c8cadd; border-top:1px solid #343544; font-size:13px; }
.q-tag { display: inline-flex; align-items: center; gap: 9px; color: #c4cbff; font-size: 14px; font-weight: 600; }
.phase-timer { margin: 0 0 13px; }
.phase-timer > div:first-child { display: flex; justify-content: space-between; align-items: baseline; gap: 8px; flex-wrap: wrap; }
.phase-timer > div:first-child { margin-bottom: 5px; color: #c4c6d7; font-size: 14px; }
.phase-timer b { color: #edefff; font-variant-numeric: tabular-nums; }
.event-heading { display: flex; gap: 12px; align-items: center; }
.event-heading { margin-bottom: 20px; }
.event-heading h2,.event-option h3,.event-option p { margin: 0; }
.event-heading h2 { font-size: 23px; line-height: 1.15; }
.event-heading .q-tag { margin-left: auto; }
.event-heading small,.event-option p { color: #b7bacb; }
.person-box,.event-hero { background: var(--card); border: 1px solid var(--edge); border-radius: 10px; padding: 18px; }
.person-box { display: grid; gap: 6px; }
.person-box b { font-size: 22px; }
.person-box.pending { border-style: dashed; color: #c6c8d6; }
.auction-split { grid-template-columns: minmax(0,1fr) minmax(0,1.3fr); }
.event-hero { display: grid; gap: 7px; align-content: center; background: radial-gradient(ellipse at bottom,#292f4e,#1a1b26 85%); }
.event-hero h3 { font-size: 36px; }
.event-hero h3 small { font-size: 16px; }
.cat-route { display: grid; grid-template-columns: 1fr auto 1fr; align-items: center; gap: 12px; }
.event-option .auction-split .bid-history { border: 0; border-radius: 0; padding: 0; background: transparent; }
.display-stage { display: flex;flex-direction:column;gap:0; min-width: 0; }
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
}
/* One animated width drives the track and its contents, including reversals. */
@property --rail-span {syntax:"<number>";inherits:true;initial-value:0}
.display-stage{container-type:inline-size}
.display-deck{display:flex;flex:none;min-width:0;--rail-span:0}
.display-deck:is(.reading,.answer,.wrong){--rail-span:31}
.display-deck.right{--rail-span:69}
@media(prefers-reduced-motion:no-preference){
  .display-deck{transition:--rail-span .54s ease-in-out}
  .display-deck.answer{transition-duration:.46s}
  .display-deck.right{transition-duration:.76s;transition-delay:.146s}
  .display-deck:has(.right):not(.right){transition-duration:.66s}
  .display-deck .withdraw-leave-active{transition:opacity .54s}
  .withdraw-leave-to{opacity:0}
  .display-deck.reading .answer-rail{animation:reveal-clock var(--read-duration) var(--read-delay) backwards}
  @keyframes reveal-clock{0%,15%{opacity:0}78%,100%{opacity:1}}
  .display-deck.reading{animation:read-in var(--read-duration) var(--read-delay) ease-in-out backwards}
  @keyframes read-in{from{--rail-span:0}}
}
@container(max-width:540px){
  .display-deck{display:block}
}
@media(min-width:1100px){
  .display-stage.answer-with-visual {
    display:grid; grid-template-columns:minmax(0,1.6fr) minmax(0,1fr); align-items:center; column-gap:clamp(12px,1.5vw,24px);
  }
  .answer-with-visual .game-panel-head { grid-column:1 / -1; }
  .answer-with-visual .display-question-media { margin:0 auto; }
  .answer-with-visual .display-question-media :deep(img),
  .answer-with-visual .display-question-media :deep(video) { max-height:min(43vh,540px); }
}
.nominees{display:flex;justify-content:center;gap:10px;margin:20px 0;flex-wrap:wrap}
.nominees b,.bid-history li{padding:10px;background:#ffffff08;border-radius:8px}
.nominated{color:var(--tone);box-shadow:inset 0 0 0 1px currentColor}
.cat-route{text-align:center}
.person-box{padding:clamp(10px,4cqw,48px)}
.event-hero{text-align:center}
.event-hero h3{font-size:clamp(36px,7cqw,84px)}

.display-stage .match {
  display:grid; gap:1.4cqw; padding:2cqw 4cqw; min-height:clamp(225px,45vh,450px); margin-top:4cqw; position:relative;
  background:radial-gradient(ellipse at top left,var(--glow),#191921 75%); font-size:clamp(15px,2.2cqw,28px);
  border-radius:1.5cqw; border:1px solid color-mix(in srgb,var(--tone) 28%,#191921);
}
.match .event-heading {color:var(--tone); margin:0}
.match .event-heading svg {width:4cqw}
.match .event-heading h2 {font-size:1.2em}
.match .q-tag {font-size:.9em;color:#ddddec}
.match .auction-split {grid-template-columns:1fr 1fr;gap:3cqw;align-items:center}
.match .phase-timer {order:3;margin:0}
.match .phase-timer div,.match .bid-history :is(h4,li),.match p {font-size:clamp(14px,1.9cqw,24px);color:var(--tone)}
.match .bid-history li {padding:.7cqw 1.5cqw;color:#fff}
.match .person-box b {font-size:1.6em}
.match .nominees {margin:0;align-items:center}
.match .nominees b {padding:.7cqw 1.5cqw}
.match .cat-route {grid-template-columns:1fr auto 1fr;width:80%;margin-inline:auto;align-items:stretch}
.match .person-box {align-content:center;overflow-wrap:anywhere}
.match .cat-route>span {align-self:center}
.match .cat-route>span {font-size:2em}
.match .nominated {background:var(--glow);color:var(--tone)}
@container(max-width:540px){.match .auction-split {grid-template-columns:1fr}}
</style>
