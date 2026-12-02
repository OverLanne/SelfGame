<script setup lang="ts">
import { onMounted, ref, useId } from 'vue'
import { closeOnBackdrop, trackBackdropPress } from './dialogBackdrop'
const props = defineProps<{title: string; wide?: boolean; blockDismiss?: boolean; controlledDismiss?: boolean}>()
const emit = defineEmits<{ close: []; dismiss: [] }>()
const dialog = ref<HTMLDialogElement>()
const id = useId()
onMounted(() => dialog.value?.showModal())

function dismiss() {
  if (props.blockDismiss) return
  if (props.controlledDismiss) emit('dismiss')
  else dialog.value?.close()
}

function onCancel(event: Event) {
  if (props.blockDismiss || props.controlledDismiss) {
    event.preventDefault()
    dismiss()
  }
}
</script>

<template>
  <dialog ref="dialog" class="ui-dialog" :class="{ wide }" :aria-labelledby="id" @close="emit('close')" @cancel="onCancel"
    @pointerdown="!blockDismiss && trackBackdropPress($event)" @click="!blockDismiss && closeOnBackdrop($event, dismiss)">
    <header class="dialog-title"><h2 :id="id">{{ title }}</h2><div class="dialog-title-actions"><slot name="tools" /><button type="button" aria-label="Закрыть" :disabled="blockDismiss" @click="dismiss">×</button></div></header>
    <div class="dialog-content"><slot /></div>
    <footer v-if="$slots.actions" class="dialog-actions"><slot name="actions" /></footer>
  </dialog>
</template>
