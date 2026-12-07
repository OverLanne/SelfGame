<script setup lang="ts">
import { optionLabel } from './gameLabels'
defineProps<{ options?: string[] | null }>()
</script>

<template>
  <ol v-if="options?.length" class="quiz-choices" aria-label="Варианты ответа">
    <li v-for="(option, i) in options" :key="i"><b aria-hidden="true">{{ optionLabel(i) }}</b>{{ option }}</li>
  </ol>
</template>

<style scoped>
.quiz-choices { display:grid; width:min(100%,640px); align-self:center; grid-template-columns:repeat(2,minmax(0,1fr)); gap:8px; margin:16px auto 0; padding:0; text-align:left; list-style:none }
.quiz-choices li { display:flex; align-items:baseline; gap:10px; background:#20212b; color:#ececf4; border:1px solid #383a48; border-radius:8px; padding:10px 12px; overflow-wrap:anywhere; white-space:pre-wrap; font:500 1rem/1.4 system-ui }
.quiz-choices b { color:#b8bfff; font-variant-numeric:tabular-nums }
@media(max-width:520px){ .quiz-choices { grid-template-columns:1fr } }
</style>
