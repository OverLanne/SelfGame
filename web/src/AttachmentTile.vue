<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import UiIcon from './UiIcon.vue'

const props = defineProps<{ label: string; src?: string; mime?: string | null; caption?: string; detail?: string; busy?: boolean }>()
defineEmits<{ open: []; remove: [] }>()
const failed = ref(false)
watch(() => props.src, () => { failed.value = false })
const kind = computed(() => props.mime?.startsWith('video/') ? 'Видео'
  : props.mime?.startsWith('audio/') ? 'Аудио' : 'Изображение')
const format = computed(() => props.mime === 'video/x-matroska' ? 'MKV' : props.mime?.split('/')[1]?.toUpperCase())
</script>

<template>
  <div class="attachment-line">
    <div v-if="src" class="attachment-tile">
      <button type="button" class="attachment-settings" :disabled="busy" :title="'Настроить: ' + label.toLowerCase()" :aria-label="'Настроить: ' + label.toLowerCase()" @click="$emit('open')">
        <span class="attachment-thumb" aria-hidden="true">
          <img v-if="kind === 'Изображение' && !failed" :src="src" alt="" @error="failed = true">
          <video v-else-if="kind === 'Видео' && !failed" :src="src" muted playsinline preload="metadata" @error="failed = true" />
          <UiIcon v-else :name="kind === 'Аудио' ? 'mic' : kind === 'Видео' ? 'play' : 'grid'" />
        </span>
        <span class="attachment-meta"><strong>{{ caption ?? label }}<template v-if="!caption"> · 1</template></strong><small><template v-if="detail">{{ detail }}</template><template v-else>{{ kind }}<template v-if="format"> · {{ format }}</template></template></small></span>
        <UiIcon name="settings" />
      </button>
      <button type="button" class="attachment-remove" :disabled="busy" :title="'Удалить: ' + label.toLowerCase()"
        :aria-label="'Удалить: ' + label.toLowerCase()" @click="$emit('remove')"><UiIcon name="trash"/></button>
    </div>
    <button v-else type="button" class="attach-media" :aria-label="'Прикрепить: ' + label.toLowerCase()" @click="$emit('open')">+ Прикрепить медиа</button>
  </div>
</template>

<style scoped>
.attachment-line .attach-media { width:100%; padding:10px 12px; text-align:left; background:#202029; border-style:dashed; }
.attachment-tile { display:flex; align-items:center; width:100%; min-width:0; gap:4px; padding:4px; border:1px solid #35353d; border-radius:8px; background:#202029; }
.attachment-tile button { display:flex; align-items:center; justify-content:center; border:1px solid transparent; background:transparent; }
.attachment-tile .attachment-settings { flex:1; min-width:0; gap:10px; padding:2px 8px 2px 2px; text-align:left; }
.attachment-tile .attachment-remove { flex:none; width:40px; height:40px; padding:0; color:var(--secondary); }
.attachment-tile button:not(:disabled):hover { background:#292a35; border-color:#484957; }
.attachment-tile .attachment-remove:not(:disabled):hover { color:#ffb8b8; border-color:#72434b; background:#39262b; }
.attachment-thumb { width:70px; height:48px; flex:none; display:grid; place-items:center; background:#23263a; border-radius:5px; overflow:hidden; color:#b8c0ff; }
.attachment-thumb img,.attachment-thumb video { width:100%; height:100%; object-fit:contain; }
.attachment-meta { flex:1; min-width:0; overflow-wrap:anywhere; display:grid; gap:2px; }
.attachment-meta strong { font-size:14px; }
.attachment-settings > .ui-icon { color:var(--secondary); width:16px; }
</style>
