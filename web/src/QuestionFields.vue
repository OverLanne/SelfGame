<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import FormattedField from './FormattedField.vue'
import type { TextSpan } from './textStyles'

const props = defineProps<{ side: 'prompt' | 'answer' }>()
const explanation = defineModel<string>({ required: true })
const spans = defineModel<TextSpan[]>('spans', { required: true })
const expanded = ref(!!explanation.value.trim())
const trigger = ref<HTMLButtonElement>()
const field = ref<InstanceType<typeof FormattedField>>()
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
        <FormattedField :id="id" v-model="explanation" v-model:spans="spans" ref="field"
          :label="'Пояснение ' + label" :rows="2" :describedby="id + '-hint'"/>
        <div class="explanation-footer">
          <small :id="id + '-hint'">{{ side === 'prompt' ? 'Игроки увидят пояснение вместе с вопросом.' : 'Игроки увидят пояснение только после показа ответа.' }}</small>
          <button type="button" class="collapse-explanation" :aria-label="'Свернуть пояснение ' + label"
            aria-expanded="true" :aria-controls="id" @click="collapse">Свернуть</button>
        </div>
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
.field-column { min-width:0 }
.explanation-footer { display:flex; justify-content:space-between; align-items:baseline; gap:8px; margin-top:7px }
.question-editor .field-actions :deep(.attachment-line) { min-width:0; margin:0 }
.collapse-explanation { padding:0; border:0; background:none; font-size:13px; color:#bbc3ff }
@container (min-width: 430px) {
  .field-actions.paired { grid-template-columns:repeat(2,minmax(0,1fr)) }
}
@container (min-width: 600px) {
  .field-row.paired { grid-template-columns:repeat(2,minmax(0,1fr)) }
}
</style>
