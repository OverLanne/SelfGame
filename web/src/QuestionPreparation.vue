<script setup lang="ts">
import { computed } from 'vue'
const props = defineProps<{ seconds: number; remaining: number | null }>()
const left = computed(() => Math.max(0, props.remaining ?? props.seconds * 1000))
const progress = computed(() => Math.min(1, Math.max(0, 1 - left.value / (props.seconds * 1000))))
</script>

<template>
  <div class="question-preparation">
    <p role="status">Приготовьтесь к чтению</p>
    <strong aria-label="Секунд до открытия">{{ Math.ceil(left / 1000) }}</strong>
    <div class="prepare-progress" aria-hidden="true"><i :style="{ transform: 'scaleX(' + progress + ')' }"/></div>
  </div>
</template>

<style scoped>
.question-preparation { width:100%; display:grid; justify-items:center; gap:10px; padding:12px; animation:prepare-appear .24s ease-out both }
.question-preparation p { margin:0; font-size:clamp(17px, 3vw, 25px); font-weight:650 }
.question-preparation strong { font-size:clamp(30px, 6vw, 52px); font-variant-numeric:tabular-nums; line-height:1; color:#c2c8ff }
.prepare-progress { width:min(100%,330px); height:5px; overflow:hidden; background:#383b50; border-radius:10px }
.prepare-progress i { display:block; height:100%; transform-origin:left; background:#8b95ff }
@keyframes prepare-appear { from { opacity:0;transform:translateY(5px) } to { opacity:1;transform:none } }
@media(prefers-reduced-motion:reduce){.question-preparation{animation:none}}
</style>
