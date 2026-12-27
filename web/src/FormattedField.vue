<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import UiIcon from './UiIcon.vue'
import { editTextStyles, selectionHasStyle, styledWordAtCaret, toggleTextStyle, type TextSpan, type TextStyle } from './textStyles'

const props = defineProps<{ id: string; label: string; rows?: number; readonly?: boolean; describedby?: string }>()
const text = defineModel<string>({ required: true })
const spans = defineModel<TextSpan[]>('spans', { required: true })
const field = ref<HTMLTextAreaElement>()
const highlights = ref<HTMLDivElement>()
const composing = ref(false)
const selection = ref({ start: 0, end: 0 })
const hasSelection = computed(() => selection.value.start < selection.value.end)
const caretWord = computed(() => hasSelection.value ? undefined : styledWordAtCaret(text.value, spans.value, selection.value.start))
const commands: { glyph: string; label: string; style?: TextStyle }[] = [
  { glyph: 'Ж', label: 'Жирный', style: 'bold' },
  { glyph: 'К', label: 'Курсив', style: 'italic' },
  { glyph: '</>', label: 'Код', style: 'code' },
  { glyph: 'А', label: 'Обычный текст' },
  { glyph: 'П', label: 'Подчёркнутый', style: 'underline' },
  { glyph: 'З', label: 'Зачёркнутый', style: 'strike' },
]

function readSelection() {
  const input = field.value
  if (!input) return
  const { selectionStart: start, selectionEnd: end } = input
  if (start !== selection.value.start || end !== selection.value.end) selection.value = { start, end }
}

function isStyleActive(style: TextStyle) {
  const { start, end } = selection.value
  return hasSelection.value ? selectionHasStyle(spans.value, start, end, style) : !!caretWord.value?.styles.includes(style)
}

function syncHighlightScroll() {
  if (field.value && highlights.value) {
    highlights.value.scrollTop = field.value.scrollTop
    highlights.value.scrollLeft = field.value.scrollLeft
  }
}

// Match the editable area, including the space taken up by a native scrollbar.
watch([field, highlights], ([input, layer], _, onCleanup) => {
  if (!input || !layer) return
  const resize = () => {
    layer.style.width = input.clientWidth + 'px'
    layer.style.height = input.clientHeight + 'px'
    syncHighlightScroll()
  }
  resize()
  const observer = new ResizeObserver(resize)
  observer.observe(input)
  onCleanup(() => observer.disconnect())
}, { flush: 'post' })

watch([text, spans], () => {
  readSelection()
  syncHighlightScroll()
}, { flush: 'post' })

const value = computed({
  get: () => text.value,
  set: (next: string) => {
    spans.value = editTextStyles(spans.value, text.value, next, field.value?.selectionStart)
    text.value = next
    readSelection()
  },
})

function focus() {
  field.value?.focus()
}
defineExpose({ focus })

async function applyStyle(style?: TextStyle) {
  const input = field.value
  if (!input) return
  const { start, end } = selection.value
  const word = caretWord.value
  if ((!hasSelection.value && !word) || end > text.value.length) return
  if (word && style && !word.styles.includes(style)) return
  // Programmatic selections can bisect a surrogate pair. Format the whole character.
  const lowSurrogate = (index: number) => {
    const unit = text.value.charCodeAt(index)
    return unit >= 0xdc00 && unit <= 0xdfff
  }
  const from = word?.start ?? start - Number(lowSurrogate(start))
  const to = word?.end ?? end + Number(lowSurrogate(end))
  spans.value = toggleTextStyle(spans.value, from, to, style, !!word)
  await nextTick()
  input.focus({ preventScroll: true })
  input.setSelectionRange(start, end)
  readSelection()
}

function clearStyles() {
  field.value?.focus({ preventScroll: true })
  spans.value = []
}
</script>

<template>
  <div class="formatted-field">
    <div class="format-heading">
      <label :for="id">{{ label }}</label>
      <slot name="action"/>
      <div class="format-tools" role="group" :aria-label="'Форматирование поля «' + label + '»'">
        <button v-for="command in commands" :key="command.label" type="button" :class="command.style"
          :title="command.label" :aria-label="command.label"
          :disabled="!hasSelection && (command.style ? !isStyleActive(command.style) : !caretWord)"
          :aria-pressed="command.style ? isStyleActive(command.style) : undefined"
          @mousedown.prevent @click="applyStyle(command.style)">{{ command.glyph }}</button>
        <button type="button" class="clear-styles" title="Убрать все стили" aria-label="Убрать все стили"
          :disabled="!spans.length" @mousedown.prevent @click="clearStyles"><UiIcon name="eraser"/></button>
      </div>
    </div>
    <div class="format-input">
      <div v-if="spans.length && !composing" ref="highlights" class="format-highlights" aria-hidden="true">
        <template v-for="(span, index) in spans" :key="span.start">{{ text.slice(spans[index - 1]?.end ?? 0, span.start) }}<mark>{{ text.slice(span.start, span.end) }}</mark></template>{{ text.slice(spans[spans.length - 1]?.end ?? 0) }}{{ text.endsWith('\n') ? '\u200b' : '' }}
      </div>
      <textarea :id="id" ref="field" v-model="value" maxlength="4000" :rows="rows" :readonly="readonly"
        :aria-describedby="describedby" @select="readSelection" @selectionchange="readSelection" @focus="readSelection" @click="readSelection"
        @keyup="readSelection" @scroll="syncHighlightScroll"
        @compositionstart="composing = true" @compositionend="composing = false"/>
    </div>
  </div>
</template>

<style scoped>
.formatted-field { display:grid; gap:7px; min-width:0 }
.format-heading,.format-tools { display:flex; align-items:center }
.format-heading { gap:6px }
.format-heading label { margin:0; min-width:0; line-height:1.2 }
.format-tools { gap:2px; margin-left:auto; flex:none }
.format-tools button { padding:0; width:25px; height:28px; min-height:0; border-radius:5px; font-size:13px; line-height:1 }
.format-tools button:disabled { opacity:.55 }
.formatted-field:focus-within .format-tools button[aria-pressed="true"] { outline:1px solid var(--accent,#7280ff); outline-offset:-1px }
.format-tools .bold { font-weight:900 }
.format-tools .italic { font-style:italic }
.format-tools .code { font-family:monospace; font-size:11px }
.format-tools .underline { text-decoration:underline }
.format-tools .strike { text-decoration:line-through }
.format-tools .clear-styles { margin-left:4px }
.clear-styles .ui-icon { width:15px; height:15px }
.format-input { position:relative; min-width:0; border-radius:8px; background:var(--field); font-size:14px; font-weight:400 }
.format-input textarea,.format-highlights {
  padding:9px 11px; font:inherit; letter-spacing:inherit; tab-size:8; white-space:pre-wrap; overflow-wrap:break-word
}
.format-input textarea { position:relative; display:block; margin:0; background:transparent }
.format-highlights { position:absolute; top:1px; left:1px; overflow:hidden; pointer-events:none; color:transparent; border-radius:7px }
.format-highlights mark { background:#3c477b; color:inherit; border-radius:2px }
</style>
