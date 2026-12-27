<script setup lang="ts">
import { computed } from 'vue'
import UiIcon from './UiIcon.vue'

const props = defineProps<{ local?: boolean }>()
const reduced = defineModel<boolean>('reduced', { required: true })
const label = computed(() => (reduced.value ? 'Увеличить' : 'Уменьшить') + (props.local ? ' у меня' : ' медиа'))
</script>

<template>
  <button type="button" class="media-resize" :class="local ? 'local-resize' : 'icon-button'" :aria-pressed="reduced" :aria-label="label" :title="label" @click="reduced = !reduced">
    <UiIcon :name="reduced ? 'expand' : 'shrink'"/>
    <template v-if="local">{{ label }}</template>
  </button>
</template>
