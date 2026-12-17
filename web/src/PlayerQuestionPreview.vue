<script setup lang="ts">
import { ref } from 'vue'
import type { GameView } from './api'
import PlayerQuestionCard from './PlayerQuestionCard.vue'
import UiIcon from './UiIcon.vue'

defineProps<{
  question: NonNullable<GameView['question']>
  resolveMedia: (id: string) => string
}>()
defineEmits<{ close: [] }>()
const phase = ref<'reading' | 'buzz' | 'speaking' | 'published'>('reading')
const labels = {
  reading: 'Чтение вопроса', buzz: 'Приём сигналов', speaking: 'Устный ответ', published: 'Ответ отображён'
}
</script>

<template>
  <div class="preview-layout" :class="{ 'preview-with-media': question.promptPhoto || question.answerPhoto }">
    <div class="preview-stage">
      <PlayerQuestionCard :question="question" :resolve-media="resolveMedia"
        :published="phase === 'published'" :reading="phase === 'reading'"/>
      <div v-if="phase !== 'published'" class="preview-buzzer" :class="{ 'signal-open': phase === 'buzz' }">
        <button type="button" class="player-signal-button" :disabled="phase !== 'buzz'" @click="phase = 'speaking'">
          <UiIcon :name="phase === 'reading' ? 'lock' : phase === 'buzz' ? 'signal' : 'mic'"/>
          {{ phase === 'speaking' ? 'Ваш ответ' : 'Ответить' }}
        </button>
        <div><small>{{ labels[phase] }}</small>
          <p>{{ phase === 'reading' ? 'Ведущий читает вопрос' : phase === 'buzz' ? 'Можно отвечать' : 'Вы отвечаете · скажите ответ вслух' }}</p>
        </div>
      </div>
    </div>
    <aside class="preview-controls">
      <h3>Пульт ведущего</h3>
      <span class="published-answer" role="status">{{ labels[phase] }}</span>
      <button type="button" :class="{ current: phase === 'reading' }" @click="phase = 'reading'"><UiIcon name="eye"/>Показать вопрос</button>
      <button type="button" :class="{ current: phase === 'buzz' }" :disabled="phase === 'published'" @click="phase = 'buzz'"><UiIcon name="signal"/>Открыть приём сигналов</button>
      <button type="button" :class="{ current: phase === 'published' }" @click="phase = 'published'"><UiIcon name="share"/>Показать ответ</button>
      <small>Этапы переключаются вручную. Цена вопроса приведена для примера.</small>
    </aside>
  </div>
  <div class="preview-footer">
    <button type="button" class="inline-icon" @click="$emit('close')"><UiIcon name="back"/> Вернуться к редактированию</button>
  </div>
</template>

<style>
.ui-dialog.wide.player-preview-dialog { width:min(880px,calc(100% - 28px)); }
.builder-preview-dialog .preview-switch { width:194px; }
.builder-preview-dialog .preview-switch button { width:100%; }
.builder-preview-dialog .dialog-title { flex-wrap:wrap; gap:10px; }
.builder-preview-dialog .dialog-title-actions { margin-left:auto; }
.preview-layout { min-height:min(var(--preview-height,440px),calc(100dvh - 205px)); display:grid; grid-template-columns:minmax(0,1fr) 260px; gap:14px; align-items:start; }
.preview-with-media { --preview-height: 530px; }
.preview-stage { display:grid; grid-template-columns:minmax(0,1fr); align-content:start; gap:10px; min-width:0; }
.preview-stage .player-question-card { grid-column:1; }
.preview-stage .player-question-card h1 { font-size:24px; }
/* Keep the full frame visible before playback, while paused and after reveal. */
.preview-stage .player-question-media .media-view :is(img,video) {
  height:min(270px,36dvh); max-height:none; margin:0; object-fit:contain; background:#0e0e13;
}
.preview-stage .player-question-media .audio-controls { flex-wrap:wrap; padding-bottom:10px; }
.preview-stage .audio-controls input { flex:1 1 80px; }
.preview-stage .player-question-media figcaption { flex-wrap:wrap; }
@media(min-width:721px) and (max-height:760px) {
  .preview-stage:has(.preview-buzzer) .player-question-media .media-view :is(img,video) {
    height:clamp(110px,calc(100dvh - 485px),36dvh);
  }
}
.preview-buzzer,.preview-controls { background:#15151b; border:1px solid #373742; border-radius:12px; padding:16px; }
.preview-buzzer { display:flex; align-items:center; justify-content:center; gap:22px; min-height:126px; }
.preview-buzzer .player-signal-button { width:88px; height:88px; flex:none; font-size:13px; padding:0; }
.preview-buzzer.signal-open button { outline:2px solid #8794ff; outline-offset:3px; }
.preview-buzzer p { margin:5px 0 0; }
.preview-controls { display:grid; gap:9px; }
.preview-controls h3 { margin:0; font-size:17px; }
.preview-controls .published-answer { margin-bottom:8px; font-size:13px; }
.preview-controls button { display:flex; align-items:center; text-align:left; gap:9px; padding:11px 9px; font-size:14px; }
.preview-controls .ui-icon { width:17px; height:17px; flex:none; }
.preview-controls small { border-top:1px solid #33333d; margin-top:6px; padding-top:13px; line-height:1.5; }
.preview-footer { display:flex; justify-content:flex-end; padding:14px 0 6px; }
@media(max-width:720px) {
  .preview-layout { min-height:0; grid-template-columns:minmax(0,1fr); }
  .preview-buzzer { gap:12px; padding:10px; }
}
</style>
