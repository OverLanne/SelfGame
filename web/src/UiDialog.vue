<script setup lang="ts">
import { onMounted, ref, useId } from 'vue'
import { closeOnBackdrop, trackBackdropPress } from './dialogBackdrop'
defineProps<{title: string; wide?: boolean; blockDismiss?: boolean}>()
const emit = defineEmits<{ close: [] }>()
const dialog = ref<HTMLDialogElement>()
const id = useId()
onMounted(() => dialog.value?.showModal())
</script>

<template>
  <dialog ref="dialog" class="ui-dialog" :class="{ wide }" :aria-labelledby="id" @close="emit('close')" @cancel="blockDismiss && $event.preventDefault()"
    @pointerdown="!blockDismiss && trackBackdropPress($event)" @click="!blockDismiss && closeOnBackdrop($event)">
    <header class="dialog-title"><h2 :id="id">{{ title }}</h2><div class="dialog-title-actions"><slot name="tools" /><button type="button" aria-label="Закрыть" :disabled="blockDismiss" @click="dialog?.close()">×</button></div></header>
    <div class="dialog-content"><slot /></div>
    <footer v-if="$slots.actions" class="dialog-actions"><slot name="actions" /></footer>
  </dialog>
</template>
