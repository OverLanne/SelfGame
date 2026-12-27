<script setup lang="ts">
import StyledText from './StyledText'
import { computed } from 'vue'
import type { GameView } from './api'
import { scoreLabel } from './gameLabels'
import UiIcon from './UiIcon.vue'
import DeckGlyph from './DeckGlyph.vue'
import QuizOptions from './QuizOptions.vue'

const props = defineProps<{
  question: NonNullable<GameView['question']>
  position?: GameView['boardPosition']
  published: boolean
  autoReveal?: GameView['autoReveal']
}>()
const kind = computed(() => props.question.specialKind ?? (props.question.doublePoints ? 'double' : 'normal'))
const labels = { normal: 'Обычный вопрос', auction: 'Аукцион', cat: 'Кот в мешке', double: 'Двойная цена', risk: 'Без риска' }
</script>

<template>
  <section class="deck-card" :class="{ solution: published }" :data-special="kind">
    <slot/>
    <div class="deck-paper">
      <div v-if="autoReveal && !published" class="answer-cue" role="status" :data-reason="autoReveal">
        <UiIcon :name="autoReveal === 'skip' ? 'skip' : 'clock'"/>
        <b>{{ autoReveal === 'skip' ? 'Вопрос пропущен' : 'Время вышло' }}</b>
        <span>Открываем ответ</span>
      </div>
      <div class="deck-copy">
      <div class="question-meta"><span class="event-mark">{{ published ? 'Правильный ответ' : labels[kind] }}</span></div>
      <div class="deck-text">
      <h3><StyledText :text="published ? question.answer : question.prompt" :spans="published ? question.textStyles?.answer : question.textStyles?.prompt"/></h3>
      <p v-if="published ? question.explanation : question.promptExplanation" class="answer-explanation"><StyledText :text="published ? question.explanation : question.promptExplanation" :spans="published ? question.textStyles?.explanation : question.textStyles?.promptExplanation"/></p>
      <QuizOptions v-if="!published" :options="question.options"/>
      </div>
      <footer><b>{{ question.topic }}</b>
        <span v-if="position" class="deck-index" role="img" :aria-label="'Вопрос ' + (position.column+1) + ' из ' + position.count">
          <i v-for="n in position.count" :key="n" :class="{ current: n === position.column+1 }"/>
        </span>
      </footer>
      </div>
      <div class="deck-art" aria-hidden="true">
        <div class="glyph"><DeckGlyph :kind="kind" :published="published"/></div>
        <b>{{ scoreLabel(question.points) }}</b>
      </div>
    </div>
  </section>
</template>

<style scoped>
.answer-cue {
  position:absolute; inset:0; z-index:3; pointer-events:none; display:flex; flex-direction:column;
  align-items:center; justify-content:center; gap:6px; color:var(--tone); background:linear-gradient(125deg,#191a22,var(--tint));
  font-size:clamp(14px,3.6cqw,26px); text-align:center; padding:12px;
}
.answer-cue b { color:#fafaff; font-size:1.4em }
.answer-cue svg { height:2.15em; width:2.15em }
.answer-cue[data-reason="timeout"] svg { color:#ffda9a }
@media (prefers-reduced-motion:no-preference) {
  .answer-cue { animation:cue-arrive .24s ease-out both }
  .answer-cue svg { animation:cue-symbol .46s cubic-bezier(.2,.75,.2,1) both }
  .answer-cue span { animation:cue-arrive .28s .32s ease-out both }
  @keyframes cue-arrive { from { opacity:0; transform:translateY(6px) } }
  @keyframes cue-symbol { from { opacity:0; transform:scale(.65) rotate(-25deg) } }
}
.deck-card {
  --line:color-mix(in srgb,var(--tone) 29%,#1b1c25);
  --tint:color-mix(in srgb,var(--glow) 48%,#16161e);
  container-type:inline-size; min-width:0; position:relative; isolation:isolate;
  padding-top:12px; display:grid; min-height:236px; font-size:14px; line-height:1.32;
}
.deck-card::before,.deck-card::after {
  content:""; position:absolute; inset:0 30px 38px; border:1px solid var(--line);
  border-radius:12px; background:var(--glow); z-index:-2;
}
.deck-card::after { inset:6px 15px 18px; z-index:-1; background:var(--tint) }
.deck-paper {
  position:relative; display:grid; grid-template-columns:minmax(0,1fr) 26%;
  border-radius:12px; border:1px solid var(--line);
  background:linear-gradient(115deg,#191a22 35%,var(--tint));
  overflow:hidden; text-align:left; overflow-wrap:anywhere; color:#f7f7fb;
}
.deck-copy { display:flex; flex-direction:column; justify-content:space-between; gap:12px; padding:22px 26px; z-index:1; min-width:0 }
.deck-paper .question-meta { justify-content:flex-start; padding:0; font-size:inherit }
.deck-paper .event-mark { color:var(--tone); border:0; padding:0; margin:0; font-size:inherit; font-weight:650; gap:7px; white-space:normal }
.event-mark:before { content:''; width:7px; height:7px; flex:none; border-radius:100%; background:currentColor }
.deck-text h3 { font-size:clamp(24px,2vw,29px); letter-spacing:-.036em; line-height:1.17; font-weight:755; margin:0; text-wrap:pretty }
.deck-art { display:grid; justify-items:center; align-content:center; gap:10px; color:var(--tone) }
.glyph { position:relative; isolation:isolate; display:grid; place-items:center; width:94px; aspect-ratio:1 }
.glyph svg { width:86%; height:86% }
.glyph:before {
  content:''; position:absolute; inset:-160px; z-index:-1; opacity:.62;
  background:repeating-radial-gradient(circle,transparent 0 23px,var(--line) 24px,transparent 25px 34px);
  mask-image:radial-gradient(circle,black 20%,transparent 70%);
}
.deck-art b { position:relative; padding:4px 12px; border-radius:20px; background:var(--tint); border:1px solid var(--line); font-weight:650 }
footer { display:flex; align-items:center; justify-content:space-between; gap:12px; color:#dedee9 }
.deck-index { display:flex; gap:6px; max-width:49% }
.deck-index i { height:5px; width:17px; border-radius:4px; background:#ffffff38 }
.deck-index .current { background:var(--tone) }
.solution :is(h3,svg) { color:#a7ebc5 }
.player-question-card .deck-card { min-height:256px }
.player-question-card .deck-text h3 { font-size:27px }
@container (max-width:520px) {
  .deck-paper { grid-template-columns:minmax(0,1fr) 29%; font-size:12px; min-height:224px }
  .deck-copy { padding:17px 8px 54px 17px }
  .deck-text { margin-block:auto }
  .deck-card .deck-text h3 { font-size:19px }
  footer { position:absolute; bottom:16px; left:17px; right:17px; gap:9px }
  .deck-index { gap:4px }
  .deck-index i { width:13px; height:4px }
  .deck-art { padding-bottom:30px }
  .glyph { width:62px }
  .glyph:before { inset:-75px; background:repeating-radial-gradient(circle,transparent 0 17px,var(--line) 18px,transparent 19px 23px) }
  .deck-art b { font-size:11px; padding:4px 5px }
}
@media (max-width:600px) {
  .player-question-card .deck-card { min-height:236px }
  .player-question-card .deck-copy { padding:17px 17px 54px; gap:18px }
}
@container (max-width:275px) {
  .deck-paper { grid-template-columns:1fr }
  .deck-art { display:none }
  .deck-index { display:none }
}
/* Keep the display face in normal flow. Some WebKit versions stretch nested
   fractional grid rows past the deck's own height while the timer opens. */
.display-deck .deck-card {
  --stack-step:clamp(4px,.7cqw,12px);
  display:flex; flex:1; flex-direction:column;
  padding-top:calc(4 * var(--stack-step)); min-height:clamp(220px,49vh,480px);
  font-size:clamp(16px,2.04cqw,34px);
}
.display-deck.with-media .deck-card { min-height:clamp(176px,34vh,320px) }
.display-deck .deck-card:before,.display-deck .deck-card:after { content:none }
.display-deck .deck-paper {
  display:flex; flex:1; min-width:0; min-height:auto;
  gap:clamp(8px,1cqw,18px);
  background:radial-gradient(circle at 88% 50%,var(--glow),transparent 60%),#1b1b23;
  font-size:clamp(22px,calc(1em + 1.2cqw),54px);
  padding:clamp(14px,2cqw,30px); line-height:1.4;
}
.display-deck.with-media .deck-paper { font-size:clamp(20px,3.4cqw,42px) }
.display-deck .deck-copy { flex:1; justify-content:space-between; padding:0; gap:clamp(8px,1cqw,18px) }
.display-deck .deck-text { margin:0 }
.display-deck .deck-text h3 { font:700 1em/1.13 system-ui; letter-spacing:-.04em; color:white; text-wrap:wrap }
.display-deck .solution h3 { color:#b1f6d5 }
.display-deck .deck-art { flex:0 0 28%; min-width:0; padding:0; gap:.54em }
.display-deck .glyph { width:min(2.6em,100%,16vh) }
.display-deck .glyph svg { width:100%; height:100% }
.display-deck .glyph:before,.display-deck .glyph:after {
  content:''; position:absolute; inset:auto; width:23cqw; aspect-ratio:1; border:1px solid #ffffff0d;
  border-radius:50%; background:none; mask:none; opacity:1;
}
.display-deck .glyph:after { width:32cqw }
.display-deck .deck-art b { font-size:.53em; padding:.6cqw 1.6cqw; background:#ffffff0d; border:0 }
.display-deck footer,.display-deck .question-meta { font-size:.53em; position:static }
.display-deck footer { color:#eeefff }

.display-deck .deck-index { gap:.7cqw }
.display-deck .deck-index i { width:3cqw; height:.48cqw; background:var(--tone); opacity:.22 }
.display-deck .deck-index i.current { opacity:1 }
@container(max-width:510px) {
  .display-deck .deck-paper { font-size:clamp(18px,1.3em,28px) }
  .display-deck .deck-art,.display-deck .deck-index { display:none }
  .display-deck footer,.display-deck .question-meta { font-size:.67em }
}
</style>
