<script setup lang="ts">
import { computed, ref, watch } from 'vue'

const props = withDefaults(defineProps<{
  src: string
  mime?: string | null
  label: string
  autoplay?: boolean
  position?: number
  cutoffMs?: number | null
}>(), { position: 0 })
const emit = defineEmits<{ ended: []; position: [seconds: number]; duration: [seconds: number] }>()
const player = ref<HTMLMediaElement>()
const failed = ref(false)
const completed = ref(false)
const isImage = computed(() => !props.mime || props.mime.startsWith('image/'))
const tag = computed(() => props.mime?.startsWith('audio/') ? 'audio' : 'video')
watch(() => props.src, () => { failed.value = false; completed.value = false })

function ready() {
  const element = player.value
  if (!element) return
  if (Number.isFinite(element.duration)) {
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
  emit('position', element.currentTime)
  if (!completed.value && props.cutoffMs && element.currentTime * 1000 >= props.cutoffMs) {
    element.pause()
    finish()
  }
}
</script>

<template>
  <div class="media-view">
    <img v-if="isImage" :src="src" :alt="label" class="game-photo" @error="failed = true">
    <component v-else :is="tag" :key="src" ref="player" :src="src" :aria-label="label" controls playsinline preload="metadata"
      @loadedmetadata="ready" @timeupdate="progress" @ended="finish" @error="failed = true" />
    <p v-if="failed" role="alert" class="error">Не удалось открыть вложение.</p>
  </div>
</template>
