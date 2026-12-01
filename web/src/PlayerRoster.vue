<script setup lang="ts">
import { onMounted, onUnmounted, ref } from 'vue'
import UiIcon from './UiIcon.vue'

defineProps<{ count: string; label: string }>()
const desktop = matchMedia('(min-width: 651px)')
const openByDefault = ref(desktop.matches)
function syncLayout() { openByDefault.value = desktop.matches }
onMounted(() => desktop.addEventListener('change', syncLayout))
onUnmounted(() => desktop.removeEventListener('change', syncLayout))
</script>

<template>
  <details class="player-roster-disclosure" :open="openByDefault">
    <summary>Игроки <span><small>{{ count }}</small><UiIcon name="chevron"/></span></summary>
    <div class="player-roster-scroll" tabindex="0" role="region" :aria-label="label">
      <slot />
    </div>
  </details>
</template>
