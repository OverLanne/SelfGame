<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import UiDialog from './UiDialog.vue'

const props = withDefaults(defineProps<{
  src: string
  mime?: string | null
  label: string
  autoplay?: boolean
  position?: number
  cutoffMs?: number | null
  showErrorDialog?: boolean
}>(), { position: 0 })
const emit = defineEmits<{ ended: []; position: [seconds: number]; duration: [seconds: number] }>()
const player = ref<HTMLMediaElement>()
const failed = ref(false)
const errorDialog = ref(false)
const retryKey = ref(0)
const duration = ref(0)
const position = ref(0)
const isPlaying = ref(false)
const idleBars = Array.from({length:40}, (_, index) => 16 + Math.round(52*Math.abs(Math.sin(index*.77)*Math.cos(index*.32))))
const bars = ref(idleBars)
let context: AudioContext | undefined
let analyser: AnalyserNode | undefined
let frame = 0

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
async function toggleAudio() {
  const element = player.value
  if (!element) return
  if (!element.paused) { element.pause(); return }
  try {
    if (!context && element.currentTime === 0 && typeof AudioContext !== 'undefined') {
      context = new AudioContext()
      analyser = context.createAnalyser()
      analyser.fftSize = 256
      context.createMediaElementSource(element).connect(analyser).connect(context.destination)
    }
    if (context?.state === 'suspended') await context.resume()
    await element.play()
    visualize()
  } catch { fail() }
}
function fail() {
  failed.value = true
  errorDialog.value = !!props.showErrorDialog
}
function retry() {
  releaseWaveform()
  failed.value = false
  errorDialog.value = false
  retryKey.value++
}
function seek(event: Event) {
  if (player.value) player.value.currentTime = Number((event.target as HTMLInputElement).value)
}
function formatTime(seconds: number) {
  return Math.floor(seconds / 60) + ':' + String(Math.floor(seconds % 60)).padStart(2, '0')
}
onBeforeUnmount(releaseWaveform)

const completed = ref(false)
const isImage = computed(() => !props.mime || props.mime.startsWith('image/'))
const tag = computed(() => props.mime?.startsWith('audio/') ? 'audio' : 'video')
watch(() => props.src, () => { releaseWaveform(); failed.value = false; errorDialog.value = false; completed.value = false; position.value = 0; duration.value = 0 })

function ready() {
  const element = player.value
  if (!element) return
  if (Number.isFinite(element.duration)) {
    duration.value = element.duration
    emit('duration', element.duration)
    if (props.position > 0) element.currentTime = Math.min(props.position, element.duration)
  }
  if (props.autoplay) void element.play().catch(() => {})
}

function finish() {
  if (completed.value) return
  completed.value = true
  emit('ended')
}

function progress() {
  const element = player.value
  if (!element) return
  position.value = element.currentTime
  emit('position', element.currentTime)
  if (!completed.value && props.cutoffMs && element.currentTime * 1000 >= props.cutoffMs) {
    element.pause()
    finish()
  }
}
</script>

<template>
  <div class="media-view" :class="{ 'audio-view': !isImage && tag === 'audio' }">
    <img v-if="isImage" :key="src+retryKey" :src="src" :alt="label" class="game-photo" @error="fail">
    <template v-else-if="tag === 'audio'">
      <audio :key="src+retryKey" ref="player" :src="src" preload="metadata" @loadedmetadata="ready"
        @play="isPlaying = true" @pause="isPlaying = false" @timeupdate="progress" @ended="finish" @error="fail" />
      <div class="audio-wave" aria-hidden="true"><i v-for="(bar,index) in bars" :key="index" :style="{ height: bar + '%' }" :class="{ elapsed: position / (duration || 1) >= index / bars.length }"/></div>
      <div class="audio-controls"><button type="button" :aria-label="isPlaying ? 'Пауза' : 'Воспроизвести'" @click="toggleAudio">{{ isPlaying ? 'Ⅱ' : '▶' }}</button>
        <small>{{ formatTime(position) }} / {{ formatTime(duration) }}</small><input type="range" min="0" :max="duration" :value="position" step=".1" aria-label="Позиция записи" @input="seek"></div>
    </template>
    <video v-else :key="src+retryKey" ref="player" :src="src" :aria-label="label" controls playsinline preload="metadata"
      @loadedmetadata="ready" @timeupdate="progress" @ended="finish" @error="fail" />
    <p v-if="failed" role="alert" class="error">Не удалось открыть вложение. <button type="button" @click="retry">Повторить</button></p>
    <UiDialog v-if="errorDialog" title="Медиа · Ошибка воспроизведения" @close="errorDialog = false">
      <p>Браузер не смог открыть вложение. Можно повторить попытку или продолжить с текстом вопроса.</p>
      <template #actions><button @click="errorDialog = false">Закрыть</button><button class="primary" @click="retry">Повторить</button></template>
    </UiDialog>
  </div>
</template>
