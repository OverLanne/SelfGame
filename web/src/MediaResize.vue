<script setup lang="ts">
import { computed } from 'vue'
import UiIcon from './UiIcon.vue'

const reduced = defineModel<boolean>('reduced', { required: true })
const label = computed(() => reduced.value ? 'Увеличить медиа' : 'Уменьшить медиа')
</script>

<template>
  <button type="button" class="media-resize icon-button" :aria-pressed="reduced" :aria-label="label" :title="label" @click="reduced = !reduced">
    <UiIcon :name="reduced ? 'expand' : 'shrink'"/>
  </button>
</template>
