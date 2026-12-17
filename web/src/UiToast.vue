<script setup lang="ts">
import { ref, watch, onBeforeUnmount } from 'vue'
import { toastRegion, topToastRegion } from './toastRegion'
import UiIcon from './UiIcon.vue'

const props = defineProps<{ message: string; persistent?: boolean; requireAction?: boolean; placement?: 'top' }>()
const emit = defineEmits<{ close: [] }>()
const visible = ref(true)
let timer: number | undefined
function stop() { window.clearTimeout(timer) }
function close() {
  stop()
  visible.value = false
  emit('close')
}
function resume() {
  stop()
  if (!props.persistent && !props.requireAction) timer = window.setTimeout(close, 8000)
}
watch(() => props.message, () => { visible.value = true; resume() }, { immediate: true })
onBeforeUnmount(stop)
</script>

<template>
  <Teleport :to="placement === 'top' ? topToastRegion : toastRegion">
    <aside v-if="visible" class="ui-toast" @mouseenter="stop" @mouseleave="resume" @focusin="stop" @focusout="resume">
      <UiIcon name="alert"/>
      <div><p role="alert">{{ message }}</p><div v-if="$slots.default" class="toast-actions"><slot /></div></div>
      <button v-if="!requireAction" type="button" class="toast-close" aria-label="Закрыть сообщение" @click="close"><UiIcon name="close"/></button>
    </aside>
  </Teleport>
</template>

<style>
/* Never stretch popover tracks to the viewport when WebKit resolves auto height. */
.toast-region {
  --left-gap:max(12px,env(safe-area-inset-left,0px));
  --right-gap:max(12px,env(safe-area-inset-right,0px));
  --top-gap:max(8px,env(safe-area-inset-top,0px));
  --bottom-gap:max(12px,env(safe-area-inset-bottom,0px));
  display:none; z-index:1000; position:fixed;
  inset:auto var(--right-gap) var(--bottom-gap) auto; margin:0;
  width:min(390px,calc(100vw - var(--left-gap) - var(--right-gap)));
  height:max-content; max-height:80vh;
  max-height:min(80dvh,calc(100dvh - var(--top-gap) - var(--bottom-gap)));
  grid-template-columns:minmax(0,1fr); grid-auto-rows:max-content;
  align-items:start; align-content:start;
  overflow:auto; padding:0; background:transparent; border:0; pointer-events:none;
}
.toast-region-top { inset:var(--top-gap) var(--right-gap) auto auto }
.toast-region:popover-open {display:grid;gap:8px}
.toast-region-visible {display:grid;gap:8px}
.ui-toast {display:flex;gap:10px;align-items:flex-start;background:#252329;color:#f5f1f4;border:1px solid #574c50;border-left:3px solid #d5a167;border-radius:10px;padding:12px;pointer-events:auto}
.ui-toast > div {min-width:0;overflow-wrap:anywhere}
.ui-toast > svg {color:#edc48f;flex:none;width:20px;height:20px}
.ui-toast p {margin:0;font-size:14px;line-height:1.45;overflow-wrap:anywhere}
.ui-toast .toast-close {margin-left:auto;flex:none;display:grid;place-items:center;width:30px;height:30px;min-height:30px;padding:0;background:transparent;border:0;color:inherit}
.toast-actions {display:flex;flex-wrap:wrap;gap:6px;margin-top:10px}
.toast-actions button { max-width:100%; overflow-wrap:anywhere }
.ui-toast .toast-reconnect { display:inline-flex; align-items:center; gap:6px; min-height:38px; padding:7px 11px; background:#342b29; color:#f5d6af; border-color:#6c574b; }
.ui-toast .toast-reconnect:hover { background:#45332e; border-color:#a48164; }
.toast-reconnect svg { width:15px; height:15px; flex:none; }
</style>
