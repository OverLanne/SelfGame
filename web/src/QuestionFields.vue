<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'

const props = defineProps<{ side: 'prompt' | 'answer' }>()
const explanation = defineModel<string>({ required: true })
const expanded = ref(!!explanation.value.trim())
const trigger = ref<HTMLButtonElement>()
const field = ref<HTMLTextAreaElement>()
const action = computed(() => explanation.value.trim() ? 'Показать пояснение' : 'Добавить пояснение')
const label = computed(() => props.side === 'prompt' ? 'к вопросу' : 'к ответу')
const id = computed(() => props.side === 'prompt' ? 'editor-prompt-explanation' : 'editor-explanation')

async function expand() {
  expanded.value = true
  await nextTick()
  field.value?.focus()
}
async function collapse() {
  expanded.value = false
  await nextTick()
  trigger.value?.focus({ preventScroll: true })
}
</script>

<template>
  <div class="question-fields">
    <div v-if="$slots.text || expanded" class="field-row" :class="{ paired: $slots.text && expanded }">
      <div v-if="$slots.text" class="field-column"><slot name="text"/></div>
      <div v-if="expanded" class="field-column">
        <div class="section-heading">
          <label :for="id">Пояснение {{ label }}</label>
          <button type="button" class="collapse-explanation" :aria-label="'Свернуть пояснение ' + label"
            aria-expanded="true" :aria-controls="id" @click="collapse">Свернуть</button>
        </div>
        <textarea :id="id" ref="field" v-model="explanation" maxlength="4000" rows="2"
          :aria-describedby="id + '-hint'" @blur="explanation = explanation.trim()"/>
        <small :id="id + '-hint'">{{ side === 'prompt' ? 'Игроки увидят пояснение вместе с вопросом.' : 'Игроки увидят пояснение только после показа ответа.' }}</small>
      </div>
    </div>
    <div class="field-actions" :class="{ paired: !expanded }">
      <slot v-if="expanded" name="media-heading"/>
      <slot/>
      <div v-if="!expanded" class="attachment-line">
        <button ref="trigger" type="button" class="attach-media" :aria-label="action + ' ' + label"
          aria-expanded="false" @click="expand">{{ explanation.trim() ? action : '+ ' + action }}</button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.question-fields { container-type:inline-size; min-width:0 }
.field-row,.field-actions { display:grid; gap:10px; grid-template-columns:minmax(0,1fr) }
.field-row { margin-bottom:10px }
.field-column { display:grid; grid-template-rows:auto auto auto; min-width:0; gap:8px }
.field-column :deep(.question-label),.field-column :deep(label),.field-column :deep(textarea) { margin:0 }
.field-column .section-heading { flex-wrap:wrap; gap:6px }
.question-editor .field-actions :deep(.attachment-line) { min-width:0; margin:0 }
.collapse-explanation { padding:0; border:0; background:none; font-size:13px; color:#bbc3ff }
@container (min-width: 430px) {
  .paired { grid-template-columns:repeat(2,minmax(0,1fr)) }
  .paired .field-column { grid-row:span 3; grid-template-rows:subgrid }
}
</style>
