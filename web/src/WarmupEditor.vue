<script setup lang="ts">
import UiDialog from "./UiDialog.vue"
import { computed, ref } from 'vue'
import { newId, type Difficulty, type Topic, type Warmup } from './draft'
const props = defineProps<{ model: Warmup; save: (value: Warmup) => Promise<boolean>; busy: boolean }>()
const edit = ref<Warmup>()
const failed = ref(false)
const current = ref('')
const topic = computed(() => edit.value?.topics.find(t => t.id === current.value))
const levels = [['easy','Лёгкие'],['medium','Средние'],['hard','Сложные']] as const
function card(difficulty: Difficulty) {
  return { id: newId(), difficulty, prompt: '', answer: '', slot: null, promptPhoto: null, answerPhoto: null }
}
function addTopic() {
  if (!edit.value) return
  const t: Topic = {id: newId(), name: '', roundId: null, roundSlot: null, poolSlot: null,
    questions: levels.flatMap(([d]) => Array.from({length: 3}, () => card(d)))}
  edit.value.topics.push(t)
  current.value = t.id
}
function removeTopic() {
  if (!edit.value || !topic.value) return
  const id = topic.value.id
  edit.value.topics = edit.value.topics.filter(t => t.id !== id)
  if (edit.value.selected === id) edit.value.selected = null
  current.value = edit.value.topics[0]?.id ?? ''
}
function open() {
  failed.value = false
  edit.value = JSON.parse(JSON.stringify(props.model ?? {enabled: false, selected: null, topics: []})) as Warmup
  current.value = edit.value.topics[0]?.id ?? ''
  if (!current.value) addTopic()
}
async function commit() {
  if (!edit.value) return
  failed.value = !await props.save(edit.value)
  if (!failed.value) edit.value = undefined
}
</script>
<template>
  <section class="builder-panel warmup-editor">
    <div class="section-heading"><h2>Раунд 0 · Разминка</h2><button v-if="!edit" type="button" @click="open">Настроить</button></div>
    <p v-if="!edit" class="muted">{{ model?.enabled ? 'Включена · 3 колоды по 3 вопроса · 100 очков за вопрос' : 'По желанию · одна тема перед первым раундом' }}</p>
    <Teleport v-else to="body"><UiDialog title="Настройки разминки" wide :block-dismiss="busy" @close="edit = undefined"><div class="warmup-editor">
      <label><input v-model="edit.enabled" type="checkbox"> Включить разминку</label>
      <template v-if="edit.enabled">
        <label>Тема для игры<select v-model="edit.selected"><option :value="null">Случайная из тем разминки</option><option v-for="(t,i) in edit.topics" :key="t.id" :value="t.id">{{ t.name || 'Тема ' + (i+1) }}</option></select></label>
        <label>Редактировать тему<select v-model="current"><option v-for="(t,i) in edit.topics" :key="t.id" :value="t.id">{{ t.name || 'Тема ' + (i+1) }}</option></select></label>
        <div class="host-actions"><button type="button" :disabled="edit.topics.length >= 100" @click="addTopic">+ Добавить тему</button><button v-if="topic" type="button" @click="removeTopic">Убрать тему</button></div>
        <template v-if="topic"><label>Название темы<input v-model="topic.name" maxlength="120"></label>
          <p class="muted">Заполните минимум три вопроса каждой сложности. В игру попадут девять карточек по 100 очков.</p>
          <details v-for="([d,label]) in levels" :key="current+d"><summary>{{ label }} · {{ topic.questions.filter(q => q.difficulty === d && q.prompt.trim() && q.answer.trim()).length }} / 3</summary>
            <div v-for="(q,i) in topic.questions.filter(q => q.difficulty === d)" :key="q.id" class="warmup-pair">
              <label>Вопрос {{ i+1 }}<textarea v-model="q.prompt" maxlength="4000"/></label><label>Ответ<textarea v-model="q.answer" maxlength="4000"/></label>
            </div><button type="button" :disabled="topic.questions.length >= 100" @click="topic.questions.push(card(d))">+ Вопрос</button>
          </details>
        </template>
      </template>
      <p v-if="failed" role="alert">Не удалось сохранить разминку. Проверьте соединение и повторите попытку.</p></div><template #actions><button type="button" :disabled="busy" @click="edit = undefined">Отмена</button><button class="primary" type="button" :disabled="busy" @click="commit">Сохранить разминку</button></template>
    </UiDialog></Teleport>
  </section>
</template>
<style scoped>
.warmup-editor{display:grid;gap:12px}.warmup-editor h2,.warmup-editor p{margin:0}.warmup-editor summary{cursor:pointer;padding:8px}.warmup-editor input[type=checkbox]{width:auto}.warmup-pair{display:grid;grid-template-columns:1fr 1fr;gap:10px;margin:10px 0}.warmup-pair textarea{width:100%;min-width:0}.warmup-editor select{width:100%}
</style>
