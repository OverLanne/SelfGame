<script setup lang="ts">
import { computed } from 'vue'
const props = defineProps<{ seconds: number; remaining: number | null }>()
const left = computed(() => Math.max(0, props.remaining ?? props.seconds * 1000))
const progress = computed(() => Math.min(1, Math.max(0, left.value / (props.seconds * 1000))))
</script>

<template>
  <div class="question-preparation interlude">
    <p role="status">Приготовьтесь к чтению</p>
    <strong aria-label="Секунд до открытия">{{ Math.ceil(left / 1000) }}</strong>
    <div class="prepare-progress" aria-hidden="true"><i :style="{ transform: 'scaleX(' + progress + ')' }"/></div>
  </div>
</template>

<style scoped>
.question-preparation p { margin:0; font-size:clamp(18px,3cqw,32px); font-weight:700; color:white }
.question-preparation strong { font-size:clamp(52px,9cqw,96px); font-variant-numeric:tabular-nums; line-height:1.1 }
.prepare-progress { width:36%; height:max(3px,.45cqw); overflow:hidden; border-radius:10px }
.prepare-progress i { display:block; height:100%; transform-origin:left; background:currentColor }
</style>
