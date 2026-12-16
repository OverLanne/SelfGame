<script setup lang="ts">
import EventMark from './EventMark.vue'
import { computed } from 'vue'
import type { GameView } from './api'
import { scoreLabel } from './gameLabels'
import QuizOptions from './QuizOptions.vue'
import MediaView from './MediaView.vue'

const props = defineProps<{
  question: NonNullable<GameView['question']>
  published: boolean
  reading: boolean
  position?: number
  resolveMedia: (id: string) => string
}>()
const emit = defineEmits<{ duration: [seconds: number]; position: [seconds: number] }>()
const mediaMime = computed(() => props.question.promptMime)
const audio = computed(() => mediaMime.value?.startsWith('audio/'))
const video = computed(() => mediaMime.value?.startsWith('video/'))
const isClip = computed(() => !!(props.question.cutoffMs || props.question.promptStartMs))
</script>

<template>
  <article class="player-question-card">
    <small class="player-kicker">{{ question.topic }} <span v-if="question.topic" aria-hidden="true">/</span> {{ scoreLabel(question.points) }} <EventMark :kind="question?.specialKind ?? (question.doublePoints ? 'double' : null)"/></small>
    <h1>{{ published && question.answer ? question.answer : question.prompt }}</h1>
    <p v-if="!published && question.promptExplanation" class="answer-explanation">{{ question.promptExplanation }}</p>
    <p v-if="published && question.explanation" class="answer-explanation">{{ question.explanation }}</p>
    <QuizOptions v-if="!published" :options="question.options"/>
    <figure v-if="published ? question.answerPhoto : question.promptPhoto" class="player-question-media"
      :class="{ 'player-question-photo': !published && !audio && !video }">
      <MediaView v-if="published && question.answerPhoto" :key="'answer:' + question.answerPhoto"
        :src="resolveMedia(question.answerPhoto)" :mime="question.answerMime" label="Медиа ответа" :start-ms="question.answerClip?.startMs" :cutoff-ms="question.answerClip?.endMs" player-playback />
      <MediaView v-else-if="question.promptPhoto" :key="'prompt:' + question.promptPhoto"
        :src="resolveMedia(question.promptPhoto)" :mime="mediaMime" label="Медиа вопроса"
        :paused="!reading && !!(video || audio)" :position="position" :start-ms="question.promptStartMs" :cutoff-ms="question.cutoffMs" player-playback
        @duration="emit('duration', $event)" @position="emit('position', $event)" />
      <figcaption v-if="!published && (audio || video)"><strong>{{ audio ? 'Аудио' : 'Видео' }}{{ isClip ? 'фрагмент' : ' вопроса' }}</strong><span>У ведущего</span></figcaption>
    </figure>
    <slot/>
  </article>
</template>
