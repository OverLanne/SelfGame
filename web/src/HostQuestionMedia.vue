<script setup lang="ts">
import { computed } from 'vue'
import MediaResize from './MediaResize.vue'
import MediaView from './MediaView.vue'
import type { PlaybackState } from './api'

const props = defineProps<{
  src: string
  idle?: boolean
  mime?: string | null
  side: 'вопрос' | 'ответ'
  context: string
  caption?: string
  timecode?: string
  fullLabel?: string
  startMs?: number | null
  cutoffMs?: number | null
  autoplay?: boolean
  paused?: boolean
  position?: number
  reading?: boolean
  connected: boolean
  broadcast?: (state: PlaybackState) => void
}>()
const emit = defineEmits<{
  ended: []
  position: [seconds: number]
  full: []
  skip: []
  advance: []
}>()
const reduced = defineModel<boolean>('reduced', { required: true })
const kind = computed(() => props.mime?.startsWith('video/') ? 'Видео' : props.mime?.startsWith('audio/') ? 'Аудио' : 'Фото')
const resizable = computed(() => kind.value !== 'Аудио')
</script>

<template>
  <figure class="host-media" :class="{ reduced }">
    <MediaView v-if="!idle" :src="src" :mime="mime" :label="'Медиа · ' + side"
      :error-title="kind + ' · ' + side" :error-detail="context" :paused="paused"
      :autoplay="autoplay" :broadcast="broadcast" :position="position" :start-ms="startMs" :cutoff-ms="cutoffMs"
      @position="emit('position', $event)" @ended="emit('ended')">
      <template v-if="reading" #error-actions="{ dismiss }">
        <button :disabled="!connected" @click="dismiss(); emit('skip')">Пропустить вопрос</button>
        <button :disabled="!connected || paused" @click="dismiss(); emit('advance')">Открыть приём сигналов</button>
      </template>
    </MediaView>
    <figcaption v-if="caption || timecode || fullLabel || resizable">
      <strong v-if="caption">{{ caption }}</strong>
      <div v-if="timecode || fullLabel" class="clip-controls">
        <span v-if="timecode" class="clip-time">До {{ timecode }}</span>
        <button v-if="fullLabel" class="clip-unlock" :disabled="paused" @click="emit('full')">{{ fullLabel }}</button>
      </div>
      <MediaResize v-if="resizable && !idle" v-model:reduced="reduced"/>
    </figcaption>
  </figure>
</template>
