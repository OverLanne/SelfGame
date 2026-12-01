<script setup lang="ts">
import { onMounted, ref, useId } from 'vue'
defineProps<{title: string; wide?: boolean}>()
const emit = defineEmits<{ close: [] }>()
const dialog = ref<HTMLDialogElement>()
const id = useId()
onMounted(() => dialog.value?.showModal())
</script>

<template>
  <dialog ref="dialog" class="ui-dialog" :class="{ wide }" :aria-labelledby="id" @close="emit('close')">
    <header class="dialog-title"><h2 :id="id">{{ title }}</h2><button type="button" aria-label="Закрыть" @click="dialog?.close()">×</button></header>
    <div class="dialog-content"><slot /></div>
    <footer v-if="$slots.actions" class="dialog-actions"><slot name="actions" /></footer>
  </dialog>
</template>
