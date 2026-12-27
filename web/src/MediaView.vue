<script setup lang="ts">
import UiToast from './UiToast.vue'
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import UiIcon from './UiIcon.vue'
import type { PlaybackState } from './api'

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
  expanded?: boolean
  remote?: boolean
  playback?: PlaybackState | null
  initialPlaybackAt?: number
  broadcast?: (state: PlaybackState) => void
  errorTitle?: string
  errorDetail?: string
}>(), { position: 0 })
const emit = defineEmits<{ ended: []; position: [seconds: number]; duration: [seconds: number] }>()
const surface = ref<HTMLElement>()
watch([surface, () => props.expanded], ([el, expanded]) => {
  if (!el?.isConnected || !el.showPopover) return
  if (expanded) {
    el.popover = 'manual'
    el.showPopover()
  } else if (el.popover) {
    el.hidePopover()
    el.removeAttribute('popover')
  }
}, {flush:'post'})
const player = ref<HTMLMediaElement>()
const failed = ref(false)
const errorVisible = ref(false)
const retryKey = ref(0)
let correctingSeek = false
const duration = ref(0)
const position = ref(0)
const isPlaying = ref(false)
const videoStarted = ref(false)
const needsGesture = ref(false)
let lastBroadcast: PlaybackState | undefined
let playbackReceivedAt = props.initialPlaybackAt ?? performance.now()
const playbackStatus = computed(() => isPlaying.value ? 'Воспроизведение'
  : completed.value || playableDuration.value > start.value && position.value >= playableDuration.value - 0.02 ? 'Фрагмент завершён'
  : props.playback ? 'Воспроизведение приостановлено' : 'Ожидаем запуска')
function broadcast(playing: boolean, force = false) {
  if (!props.broadcast || !player.value || props.remote) return
  const state = { playing, positionMs: Math.round(player.value.currentTime * 1000) }
  if (!force && lastBroadcast?.playing === state.playing && lastBroadcast.positionMs === state.positionMs) return
  props.broadcast(state)
  lastBroadcast = state
}
function syncPlayback(initial = false) {
  const element = player.value
  if (failed.value || !props.remote || !element || !element.readyState) return
  const elapsed = props.playback?.playing && !props.paused ? performance.now() - playbackReceivedAt : 0
  const target = Math.min(playableDuration.value, Math.max(start.value, ((props.playback?.positionMs ?? 0) + elapsed) / 1000))
  const playing = !!props.playback?.playing && !props.paused && target < playableDuration.value
  if (!playing) element.pause()
  if (Math.abs(target - element.currentTime) > (playing && !initial ? 0.35 : 0.03)) element.currentTime = target
  if (playing && element.paused && !needsGesture.value) void play(element, true)
}
watch(() => props.playback, () => { playbackReceivedAt = performance.now(); syncPlayback() })
watch(() => props.paused, () => syncPlayback())
function allowRemote() {
  needsGesture.value = false
  syncPlayback()
}
const playableDuration = computed(() => props.cutoffMs ? Math.min(duration.value, props.cutoffMs / 1000) : duration.value)
const start = computed(() => (props.startMs ?? 0) / 1000)
let boundaryTimer: number | undefined
function stopBoundary() { window.clearTimeout(boundaryTimer) }
function scheduleBoundary() {
  stopBoundary()
  const el = player.value
  if (!el || el.paused || el.seeking || el.playbackRate <= 0 || !props.cutoffMs || el.readyState < HTMLMediaElement.HAVE_FUTURE_DATA) return
  const delay = (props.cutoffMs - el.currentTime * 1000) / el.playbackRate
  boundaryTimer = window.setTimeout(progress, Math.max(15, delay))
}
// Unlocking a clip during playback does not fire a play or seek event.
watch(() => props.cutoffMs, (cutoff, previous) => {
  if (previous && !cutoff && player.value) {
    stopBoundary()
    broadcast(!player.value.paused, true)
  }
})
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
  if (!analyser || window.matchMedia('(prefers-reduced-motion: reduce)').matches) return
  const samples = new Uint8Array(analyser.frequencyBinCount)
  let lastFrame = -Infinity
  const animate = (now: number) => {
    if (!analyser || !isPlaying.value) return
    frame = window.requestAnimationFrame(animate)
    if (now - lastFrame < 32) return
    lastFrame = now
    analyser.getByteFrequencyData(samples)
    const next = idleBars.map((_, index) => 12 + samples[Math.floor(index/idleBars.length*samples.length*.8)]/3)
    if (next.some((value, index) => value !== bars.value[index])) bars.value = next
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
  stopBoundary()
  stopWaiting()
  player.value?.pause()
  failed.value = true
  errorVisible.value = true
}
function retry() {
  releasePlayer()
  failed.value = false
  errorVisible.value = false
  completed.value = false
  videoStarted.value = false
  isPlaying.value = false
  position.value = duration.value = 0
  needsGesture.value = false
  correctingSeek = false
  retryKey.value++
  startWaiting()
}
function seek(event: Event) {
  if (player.value) player.value.currentTime = Number((event.target as HTMLInputElement).value)
}
function formatTime(seconds: number) {
  return Math.floor(seconds / 60) + ':' + String(Math.floor(seconds % 60)).padStart(2, '0')
}
function releasePlayer() {
  // A detached player can keep streaming and delivering events after a source swap.
  const element = player.value
  if (element) {
    element.pause()
    element.removeAttribute('src')
    element.load()
  }
  stopBoundary()
  releaseWaveform()
  stopWaiting()
}
onBeforeUnmount(() => {
  if (lastBroadcast?.playing) broadcast(false)
  releasePlayer()
})

const completed = ref(false)
watch(() => props.paused, paused => {
  if (paused) player.value?.pause()
})
const isImage = computed(() => !props.mime || props.mime.startsWith('image/'))
const tag = computed(() => props.mime?.startsWith('audio/') ? 'audio' : 'video')
watch([() => props.src, tag, isImage], () => {
  releasePlayer()
  needsGesture.value = false
  correctingSeek = false
  lastBroadcast = undefined
  failed.value = errorVisible.value = completed.value = videoStarted.value = isPlaying.value = false
  position.value = duration.value = 0
  startWaiting()
}, { immediate: true })

function ready() {
  const element = player.value
  if (!element) return
  if (element.paused) stopWaiting()
  if (Number.isFinite(element.duration)) {
    duration.value = element.duration
    emit('duration', element.duration)
    const initial = Math.min(playableDuration.value, Math.max(props.position, start.value))
    if (initial > 0) element.currentTime = initial
    position.value = initial
    emit('position', initial)
  }
  if (props.remote) syncPlayback(true)
  else if (props.autoplay && !props.paused) void play(element, true)
}

function finish() {
  if (completed.value) return
  stopWaiting()
  completed.value = true
  if (lastBroadcast) broadcast(false)
  emit('ended')
}

function playbackStarted() {
  const element = player.value
  if (failed.value || props.paused) { element?.pause(); return }
  if (element && (element.currentTime < start.value || (props.cutoffMs && element.currentTime * 1000 >= props.cutoffMs))) element.currentTime = start.value
  startWaiting()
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
    if (props.remote && error instanceof DOMException && error.name === 'NotAllowedError') {
      needsGesture.value = true
      return
    }
    if (!(error instanceof DOMException &&
        (error.name === 'AbortError' || (autoplay && error.name === 'NotAllowedError')))) fail()
  }
}
function playing() {
  needsGesture.value = false
  broadcast(true)
  scheduleBoundary()
  stopWaiting()
  visualize()
}
function playbackPaused() {
  if (lastBroadcast) broadcast(false)
  stopBoundary()
  isPlaying.value = false
  if (player.value?.readyState) stopWaiting()
}
function waitingForPlayback() {
  window.cancelAnimationFrame(frame)
  stopBoundary()
  if (player.value && !player.value.paused && !props.paused) startWaiting()
}

function limitSeek() {
  const element = player.value
  if (!element || failed.value) return
  const target = element.currentTime + 0.001 < start.value && start.value < element.duration
    ? start.value
    : props.cutoffMs && element.currentTime * 1000 > props.cutoffMs + 1 ? props.cutoffMs / 1000 : null
  if (target === null) return
  // Some streams snap every seek back to zero and fire another seeking event.
  if (correctingSeek) return
  correctingSeek = true
  element.currentTime = target
}

function onSeeked() {
  const element = player.value
  if (!element || element.seeking || failed.value) return
  if (correctingSeek) {
    correctingSeek = false
    if (element.currentTime + 0.001 < start.value ||
        (props.cutoffMs && element.currentTime * 1000 > props.cutoffMs + 1)) {
      fail()
      return
    }
  }
  if (lastBroadcast) broadcast(!!player.value && !player.value.paused)
  progress()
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
  <div ref="surface" class="media-view" :class="{ 'display-expanded':expanded, 'audio-view': !isImage && tag === 'audio', 'is-playing': isPlaying }">
    <img v-if="isImage" :key="src+retryKey" :src="src" :alt="label" class="game-photo" @load="stopWaiting" @error="fail">
    <template v-else-if="tag === 'audio'">
      <audio :key="src+retryKey" ref="player" :src="src" preload="metadata" @loadedmetadata="ready"
        @play="playbackStarted" @playing="playing" @waiting="waitingForPlayback" @seeking="limitSeek" @seeked="onSeeked" @pause="playbackPaused" @timeupdate="progress" @ended="finish" @error="fail" />
      <div class="audio-wave" aria-hidden="true"><i v-for="(bar,index) in bars" :key="index" :style="{ height: bar + '%' }" :class="{ elapsed: (position - start) / (playableDuration - start || 1) >= index / bars.length }"/></div>
      <div v-if="!remote" class="audio-controls"><button type="button" :disabled="paused" :aria-label="isPlaying ? 'Пауза' : 'Воспроизвести'" @click="toggleAudio">{{ isPlaying ? 'Ⅱ' : '▶' }}</button>
        <small>{{ formatTime(Math.min(position, playableDuration)) }} / {{ formatTime(playableDuration) }}</small><input type="range" :min="start" :max="playableDuration" :value="position" step=".1" :disabled="paused" aria-label="Позиция записи" @input="seek"></div>
    </template>
    <div v-else class="video-playback">
      <video :key="src+retryKey" ref="player" :src="src" :aria-label="label" :controls="!remote && !paused && (!playerPlayback || videoStarted)" playsinline preload="metadata"
        :controlslist="playerPlayback ? 'nodownload' : undefined"
        @loadedmetadata="ready" @play="playbackStarted" @playing="playing" @waiting="waitingForPlayback" @pause="playbackPaused" @seeking="limitSeek" @seeked="onSeeked" @timeupdate="progress" @ended="finish" @error="fail" />
      <button v-if="playerPlayback && !paused && !videoStarted && !failed" type="button" class="player-video-start" aria-label="Воспроизвести видео" @click="play()"><UiIcon name="play"/></button>
    </div>
    <div v-if="remote && !isImage && !failed" class="remote-playback">
      <div><span role="status">{{ playbackStatus }}</span><span>{{ formatTime(Math.max(0, position - start)) }} / {{ formatTime(Math.max(0, playableDuration - start)) }}</span></div>
      <progress :aria-label="label + ' · прогресс'" :max="playableDuration > start ? playableDuration - start : 1" :value="Math.max(0, position - start)"/>
      <button v-if="needsGesture && playback?.playing" type="button" @click="allowRemote">Включить воспроизведение</button>
    </div>
    <UiToast v-if="errorVisible" persistent :message="[errorTitle || label, errorDetail, 'Не удалось открыть вложение.'].filter(Boolean).join(' · ')" @close="errorVisible = false">
      <slot name="error-actions" :dismiss="() => errorVisible = false"/>
      <button type="button" @click="retry">Повторить</button>
    </UiToast>
    <button v-if="failed && !errorVisible" type="button" @click="retry">Повторить загрузку</button>
  </div>
</template>

<style scoped>
.remote-playback { display:grid; gap:7px; padding:9px 12px; color:#c5c7d6; background:#171821; font-size:12px; }
.remote-playback div { display:flex; flex-wrap:wrap; justify-content:space-between; gap:3px 10px; }
.remote-playback span:last-child { font-variant-numeric:tabular-nums; }
.remote-playback progress { width:100%; height:5px; accent-color:#aab4fa; }
.remote-playback button { justify-self:start; }
</style>

<style scoped>
.media-view.display-expanded {
  position:fixed!important; inset:0!important; z-index:9999; margin:0!important; padding:0; border:0;
  background:#07080c; color:white; display:grid; place-items:center;
}
.media-view.display-expanded,.media-view.display-expanded :is(img,video,.video-playback) {
  width:100vw!important; height:100dvh!important; max-width:none!important; max-height:none!important;
  object-fit:contain; border-radius:0!important; margin:0!important;
}
.display-expanded .remote-playback{position:absolute;bottom:1rem;background:#111b;padding:.5rem}
.display-expanded .remote-playback:not(:has(button)){display:none}
</style>
