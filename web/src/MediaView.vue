<script setup lang="ts">
import UiToast from './UiToast.vue'
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import UiIcon from './UiIcon.vue'

const props = withDefaults(defineProps<{
  src: string
  mime?: string | null
  label: string
  autoplay?: boolean
  paused?: boolean
  position?: number
  startMs?: number | null
  cutoffMs?: number | null
  playerPlayback?: boolean
  errorTitle?: string
  errorDetail?: string
}>(), { position: 0 })
const emit = defineEmits<{ ended: []; position: [seconds: number]; duration: [seconds: number] }>()
const player = ref<HTMLMediaElement>()
const failed = ref(false)
const errorVisible = ref(false)
const retryKey = ref(0)
const duration = ref(0)
const position = ref(0)
const isPlaying = ref(false)
const videoStarted = ref(false)
const playableDuration = computed(() => props.cutoffMs ? Math.min(duration.value, props.cutoffMs / 1000) : duration.value)
const start = computed(() => (props.startMs ?? 0) / 1000)
let boundaryTimer: number | undefined
function stopBoundary() { window.clearTimeout(boundaryTimer) }
function scheduleBoundary() {
  stopBoundary()
  const el = player.value
  if (!el || el.paused || el.seeking || !props.cutoffMs) return
  const delay = (props.cutoffMs - el.currentTime * 1000) / el.playbackRate
  boundaryTimer = window.setTimeout(progress, Math.max(15, delay))
}
const idleBars = Array.from({length:40}, (_, index) => 16 + Math.round(52*Math.abs(Math.sin(index*.77)*Math.cos(index*.32))))
const bars = ref(idleBars)
let context: AudioContext | undefined
let analyser: AnalyserNode | undefined
let frame = 0
let waitTimer: number | undefined

function stopWaiting() {
  window.clearTimeout(waitTimer)
  waitTimer = undefined
}
function startWaiting() {
  if (waitTimer === undefined && !failed.value) waitTimer = window.setTimeout(fail, 15000)
}

function releaseWaveform() {
  window.cancelAnimationFrame(frame)
  if (context) void context.close().catch(() => {})
  context = undefined
  analyser = undefined
  bars.value = idleBars
}
function visualize() {
  if (!analyser) return
  const samples = new Uint8Array(analyser.frequencyBinCount)
  const animate = () => {
    if (!analyser || !isPlaying.value) return
    analyser.getByteFrequencyData(samples)
    bars.value = idleBars.map((_, index) => 12 + samples[Math.floor(index/idleBars.length*samples.length*.8)]/3)
    frame = window.requestAnimationFrame(animate)
  }
  window.cancelAnimationFrame(frame)
  frame = window.requestAnimationFrame(animate)
}
function toggleAudio() {
  const element = player.value
  if (!element || props.paused) return
  if (!element.paused) { element.pause(); return }
  try {
    if (!context && element.currentTime <= start.value + 0.01 && typeof AudioContext !== 'undefined') {
      context = new AudioContext()
      analyser = context.createAnalyser()
      analyser.fftSize = 256
      context.createMediaElementSource(element).connect(analyser).connect(context.destination)
    }
    if (context?.state === 'suspended') void context.resume().catch(() => {})
  } catch {
    releaseWaveform()
  }
  void play(element)
}
function fail() {
  stopWaiting()
  player.value?.pause()
  failed.value = true
  errorVisible.value = true
}
function retry() {
  releaseWaveform()
  failed.value = false
  errorVisible.value = false
  completed.value = false
  videoStarted.value = false
  isPlaying.value = false
  position.value = duration.value = 0
  retryKey.value++
  startWaiting()
}
function seek(event: Event) {
  if (player.value) player.value.currentTime = Number((event.target as HTMLInputElement).value)
}
function formatTime(seconds: number) {
  return Math.floor(seconds / 60) + ':' + String(Math.floor(seconds % 60)).padStart(2, '0')
}
onBeforeUnmount(() => {
  stopBoundary()
  releaseWaveform()
  stopWaiting()
})

const completed = ref(false)
watch(() => props.paused, paused => {
  if (paused) player.value?.pause()
})
const isImage = computed(() => !props.mime || props.mime.startsWith('image/'))
const tag = computed(() => props.mime?.startsWith('audio/') ? 'audio' : 'video')
watch([() => props.src, tag, isImage], () => {
  stopBoundary()
  releaseWaveform()
  stopWaiting()
  failed.value = errorVisible.value = completed.value = videoStarted.value = isPlaying.value = false
  position.value = duration.value = 0
  startWaiting()
}, { immediate: true })

function ready() {
  const element = player.value
  if (!element) return
  stopWaiting()
  if (Number.isFinite(element.duration)) {
    duration.value = element.duration
    emit('duration', element.duration)
    const initial = Math.min(playableDuration.value, Math.max(props.position, start.value))
    if (initial > 0) element.currentTime = initial
    position.value = initial
    emit('position', initial)
  }
  if (props.autoplay && !props.paused) void play(element, true)
}

function finish() {
  if (completed.value) return
  stopWaiting()
  completed.value = true
  emit('ended')
}

function playbackStarted() {
  const element = player.value
  if (props.paused) { element?.pause(); return }
  if (element && (element.currentTime < start.value || (props.cutoffMs && element.currentTime * 1000 >= props.cutoffMs))) element.currentTime = start.value
  completed.value = false
  isPlaying.value = true
  videoStarted.value = tag.value === 'video'
}
async function play(element = player.value, autoplay = false) {
  if (!element || props.paused) return
  startWaiting()
  try {
    await element.play()
  } catch (error) {
    if (player.value !== element || props.paused) return
    stopWaiting()
    if (!(error instanceof DOMException &&
        (error.name === 'AbortError' || (autoplay && error.name === 'NotAllowedError')))) fail()
  }
}
function playing() {
  scheduleBoundary()
  stopWaiting()
  visualize()
}
function playbackPaused() {
  stopBoundary()
  isPlaying.value = false
  if (player.value?.readyState) stopWaiting()
}
function waitingForPlayback() {
  stopBoundary()
  if (player.value && !player.value.paused && !props.paused) startWaiting()
}

function limitSeek() {
  const element = player.value
  if (element && element.currentTime + 0.001 < start.value && start.value < element.duration) element.currentTime = start.value
  if (element && props.cutoffMs && element.currentTime * 1000 > props.cutoffMs + 1) {
    element.currentTime = props.cutoffMs / 1000
  }
}

function progress() {
  const element = player.value
  if (!element) return
  position.value = Math.min(element.currentTime, playableDuration.value || element.currentTime)
  emit('position', position.value)
  if (!element.paused && props.cutoffMs && element.currentTime * 1000 >= props.cutoffMs) {
    element.pause()
    if (element.currentTime > props.cutoffMs / 1000) element.currentTime = props.cutoffMs / 1000
    finish()
  } else scheduleBoundary()
}
</script>

<template>
  <div class="media-view" :class="{ 'audio-view': !isImage && tag === 'audio', 'is-playing': isPlaying }">
    <img v-if="isImage" :key="src+retryKey" :src="src" :alt="label" class="game-photo" @load="stopWaiting" @error="fail">
    <template v-else-if="tag === 'audio'">
      <audio :key="src+retryKey" ref="player" :src="src" preload="metadata" @loadedmetadata="ready"
        @play="playbackStarted" @playing="playing" @waiting="waitingForPlayback" @seeking="limitSeek" @pause="playbackPaused" @timeupdate="progress" @ended="finish" @error="fail" />
      <div class="audio-wave" aria-hidden="true"><i v-for="(bar,index) in bars" :key="index" :style="{ height: bar + '%' }" :class="{ elapsed: (position - start) / (playableDuration - start || 1) >= index / bars.length }"/></div>
      <div class="audio-controls"><button type="button" :disabled="paused" :aria-label="isPlaying ? 'Пауза' : 'Воспроизвести'" @click="toggleAudio">{{ isPlaying ? 'Ⅱ' : '▶' }}</button>
        <small>{{ formatTime(Math.min(position, playableDuration)) }} / {{ formatTime(playableDuration) }}</small><input type="range" :min="start" :max="playableDuration" :value="position" step=".1" :disabled="paused" aria-label="Позиция записи" @input="seek"></div>
    </template>
    <div v-else class="video-playback">
      <video :key="src+retryKey" ref="player" :src="src" :aria-label="label" :controls="!paused && (!playerPlayback || videoStarted)" playsinline preload="metadata"
        :controlslist="playerPlayback ? 'nodownload' : undefined"
        @loadedmetadata="ready" @play="playbackStarted" @playing="playing" @waiting="waitingForPlayback" @pause="playbackPaused" @seeking="limitSeek" @timeupdate="progress" @ended="finish" @error="fail" />
      <button v-if="playerPlayback && !paused && !videoStarted && !failed" type="button" class="player-video-start" aria-label="Воспроизвести видео" @click="play()"><UiIcon name="play"/></button>
    </div>
    <UiToast v-if="errorVisible" persistent :message="[errorTitle || label, errorDetail, 'Не удалось открыть вложение.'].filter(Boolean).join(' · ')" @close="errorVisible = false">
      <slot name="error-actions" :dismiss="() => errorVisible = false"/>
      <button type="button" @click="retry">Повторить</button>
    </UiToast>
    <button v-if="failed && !errorVisible" type="button" @click="retry">Повторить загрузку</button>
  </div>
</template>
