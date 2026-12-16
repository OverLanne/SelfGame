<script setup lang="ts">
import type { SpecialKind } from './api'
import UiIcon from './UiIcon.vue'

defineProps<{ kind?: SpecialKind | null }>()
const names = { auction: 'Аукцион', cat: 'Кот в мешке', risk: 'Без риска', double: 'Двойная цена' }
</script>

<template>
  <b v-if="kind" class="event-mark" :class="{ 'double-tag': kind === 'double' }" :title="names[kind]">
    <template v-if="kind === 'double'">×2</template>
    <template v-else><UiIcon :name="kind === 'risk' ? 'shield' : kind"/>{{ names[kind] }}</template>
  </b>
</template>
