<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import UiIcon from './UiIcon.vue'

const props = defineProps<{ label: string; src?: string; mime?: string | null }>()
defineEmits<{ open: [] }>()
const failed = ref(false)
watch(() => props.src, () => { failed.value = false })
const kind = computed(() => props.mime?.startsWith('video/') ? 'Видео'
  : props.mime?.startsWith('audio/') ? 'Аудио' : 'Изображение')
const format = computed(() => props.mime?.split('/')[1]?.toUpperCase())
</script>

<template>
  <div class="attachment-line">
    <button v-if="src" type="button" class="attachment-tile" :aria-label="'Настроить: ' + label.toLowerCase()" @click="$emit('open')">
      <span class="attachment-thumb" aria-hidden="true">
        <img v-if="kind === 'Изображение' && !failed" :src="src" alt="" @error="failed = true">
        <video v-else-if="kind === 'Видео' && !failed" :src="src" muted playsinline preload="metadata" @error="failed = true" />
        <UiIcon v-else :name="kind === 'Аудио' ? 'mic' : kind === 'Видео' ? 'play' : 'grid'" />
      </span>
      <span class="attachment-meta"><strong>{{ label }} · 1</strong><small>{{ kind }}<template v-if="format"> · {{ format }}</template></small></span>
      <UiIcon name="settings" />
    </button>
    <button v-else type="button" :aria-label="'Прикрепить: ' + label.toLowerCase()" @click="$emit('open')">+ Прикрепить медиа</button>
  </div>
</template>

<style scoped>
.attachment-line .attachment-tile { display:flex; align-items:center; gap:12px; min-width:0; max-width:100%; text-align:left; padding:6px 12px 6px 6px; }
.attachment-thumb { width:70px; height:48px; flex:none; display:grid; place-items:center; background:#23263a; border-radius:5px; overflow:hidden; color:#b8c0ff; }
.attachment-thumb img,.attachment-thumb video { width:100%; height:100%; object-fit:contain; }
.attachment-meta { display:grid; gap:2px; }
.attachment-meta strong { font-size:14px; }
.attachment-tile > .ui-icon { margin-left:8px; color:var(--secondary); width:16px; }
</style>
