<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import UiIcon from './UiIcon.vue'
import WarmupQuestionGrid from './WarmupQuestionGrid.vue'
import WarmupCountSelector from './WarmupCountSelector.vue'
import { quantity } from './gameLabels'
import type { WarmupReplacement, WarmupSettings, WarmupTopic } from './api'

const props = defineProps<{ model: WarmupSettings; topics: WarmupTopic[]; replacements: WarmupReplacement[]; detailed: boolean }>()
const emit = defineEmits<{ update: [value: WarmupSettings]; details: [] }>()
const tabs = ['Тема', 'Состав']
const levels = ['Лёгкие', 'Средние', 'Сложные']
const shortLevels = ['лёгк.', 'сред.', 'слож.']
const tab = ref(1)
const freeTopics = computed(() => props.topics.filter(t => !t.round))
const occupiedTopics = computed(() => props.topics.filter(t => t.round))
const total = computed(() => props.model.counts.reduce((sum, n) => sum + n, 0))
const topic = computed(() => props.topics.find(t => t.id === props.model.topic))
const choices = computed(() => topic.value ? [topic.value] : freeTopics.value)
const eligible = computed(() => choices.value.filter(t => t.counts.every((n, i) => n >= props.model.counts[i])))
const quickReplacement = ref<string>()
const detailReplacement = ref<string>()
const pendingReplacement = computed({
  get: () => props.detailed ? detailReplacement.value : quickReplacement.value,
  set: value => {
    if (props.detailed) detailReplacement.value = value
    else quickReplacement.value = value
  },
})
watch(() => props.detailed, detailed => {
  if (detailed) {
    tab.value = 1
    detailReplacement.value = quickReplacement.value
  } else if (props.model.replacement) {
    quickReplacement.value = undefined
  }
})
const confirmedReplacement = computed(() => props.replacements.find(t => t.id === props.model.replacement))
const replacement = computed(() => confirmedReplacement.value
  ?? props.replacements.find(t => t.id === pendingReplacement.value) ?? props.replacements[0])
const limit = (i: number) => Math.max(0, ...choices.value.map(t => t.counts[i]))
function select(value: string | null) {
  pendingReplacement.value = undefined
  const source = total.value ? props.model.counts : [3, 3, 3]
  const fit = (t: WarmupTopic) => source.reduce((sum, n, i) => sum + Math.min(n, t.counts[i]), 0)
  const chosen = props.topics.find(t => t.id === value) ?? freeTopics.value.reduce<WarmupTopic | undefined>(
    (best, t) => !best || fit(t) > fit(best) ? t : best, undefined)
  const counts = source.map((n, i) => Math.min(n, chosen?.counts[i] ?? 0))
  if (!counts.some(Boolean) && props.topics.length) {
    counts.splice(0, 3, ...(value && chosen ? chosen.counts.map(n => Math.min(3, n)) : defaultCounts()))
  }
  emit('update', { ...props.model, topic: value, counts, replacement: null })
}
function defaultCounts() {
  return freeTopics.value.map(t => t.counts.map(n => Math.min(n, 3)))
    .reduce((best, counts) => counts.reduce((a, b) => a + b, 0) > best.reduce((a, b) => a + b, 0) ? counts : best, [0, 0, 0])
}
function pickReplacement(event: Event) {
  pendingReplacement.value = (event.target as HTMLSelectElement).value
  emit('update', { ...props.model, replacement: null })
}
function confirmReplacement() {
  if (replacement.value) emit('update', { ...props.model, replacement: replacement.value.id })
}
function toggle() {
  if (!total.value) emit('update', { enabled: !props.model.enabled, topic: null, counts: defaultCounts() })
  else emit('update', { ...props.model, enabled: !props.model.enabled })
}
function change(i: number, value: number) {
  if (!Number.isInteger(value) || value < 0 || value > limit(i) || value === props.model.counts[i]) return
  const counts = [...props.model.counts]
  counts[i] = value
  emit('update', { ...props.model, counts })
}
const questions = computed(() => quantity(total.value, 'вопрос', 'вопроса', 'вопросов'))
</script>

<template>
  <div class="warmup-settings">
    <label v-if="!detailed" class="warmup-setting-row toggle-row"><b>Провести разминку</b>
      <input type="checkbox" role="switch" :checked="model.enabled" :disabled="!model.enabled && !topics.length"
        :aria-describedby="topics.length ? undefined : 'warmup-no-topics'" @change="toggle">
    </label>
    <p v-if="!topics.length" id="warmup-no-topics" class="lobby-setting-hint">Добавьте в конструкторе тему в раздел «Разминка» и заполните хотя бы один вопрос.</p>
    <p v-else-if="!model.enabled" class="muted">Игра начнётся с раунда 1.</p>
    <template v-else>
      <div v-if="detailed" class="warmup-setting-tabs segmented" role="group" aria-label="Подробная настройка разминки">
        <button v-for="(label,i) in tabs" :key="label" type="button" :aria-pressed="tab === i" @click="tab = i">{{ label }}</button>
      </div>
      <template v-if="!detailed || tab === 0">
        <label class="warmup-setting-topic">{{ detailed ? 'Тема разминки' : 'Тема' }}
          <select aria-label="Тема разминки" aria-describedby="warmup-topic-help" :value="model.topic ?? ''" @change="select(($event.target as HTMLSelectElement).value || null)">
            <option value="">Случайная при старте</option>
            <optgroup v-if="freeTopics.length" label="Свободные темы">
              <option v-for="t in freeTopics" :key="t.id" :value="t.id">{{ t.name }}</option>
            </optgroup>
            <optgroup v-if="occupiedTopics.length" label="Темы на поле · с заменой">
              <option v-for="t in occupiedTopics" :key="t.id" :value="t.id">{{ t.name }} · раунд {{ t.round }}</option>
            </optgroup>
          </select>
        </label>
        <p v-if="topic" class="muted">Готовых вопросов · {{ topic.counts[0] }} лёгких, {{ topic.counts[1] }} средних, {{ topic.counts[2] }} сложных</p>
        <p v-else class="muted">Подходящих свободных тем · {{ eligible.length }} из {{ freeTopics.length }}</p>
        <p id="warmup-topic-help" class="lobby-setting-hint">
          Жеребьёвка берёт свободную тему. Тему с поля можно выбрать вручную, если для неё есть замена.
        </p>
        <section v-if="topic?.round && replacement" class="warmup-replacement" aria-label="Замена темы на поле">
          <b>Раунд {{ topic.round }}</b>
          <p>«{{ topic.name }}» пойдёт в разминку. На её место встанет «{{ replacement.name }}».</p>
          <label v-if="replacements.length > 1" class="warmup-setting-topic">Тема на замену
            <select aria-label="Тема на замену" :value="replacement.id" @change="pickReplacement">
              <option v-for="t in replacements" :key="t.id" :value="t.id">{{ t.name }}</option>
            </select>
          </label>
          <button v-if="!confirmedReplacement" type="button" @click="confirmReplacement">Подтвердить замену темы</button>
          <small v-else role="status">Замена подтверждена. Поле обновится при старте.</small>
        </section>
        <template v-if="!detailed">
          <div class="warmup-total"><b>{{ questions }}</b><small>По 100 очков</small></div>
          <div class="warmup-count-summary" aria-label="Вопросы по сложности">
            <span v-for="(label,i) in shortLevels" :key="label"><b>{{ model.counts[i] }}</b> {{ label }}</span>
          </div>
          <button type="button" class="warmup-detail-link" @click="emit('details')">Подробная настройка <UiIcon name="chevron"/></button>
        </template>
      </template>
      <section v-else class="warmup-count-editor">
        <div class="warmup-count-options">
          <div v-for="(label,i) in levels" :key="label" class="warmup-count-row">
            <b>{{ label }}</b>
            <WarmupCountSelector :label="label" :count="model.counts[i]" :limit="limit(i)" @select="change(i, $event)"/>
          </div>
        </div>
        <div class="warmup-count-preview">
          <div class="warmup-total" aria-live="polite"><b>{{ questions }}</b><small>По 100 очков</small></div>
          <WarmupQuestionGrid :counts="model.counts"/>
        </div>
      </section>
      <p v-if="!total || !eligible.length" class="warmup-error" role="status">{{ total ? 'Нет темы с таким набором вопросов.' : 'Добавьте хотя бы один вопрос.' }}</p>
      <p v-if="detailed && tab === 1 && topic?.round && !confirmedReplacement" class="muted">
        Подтвердите замену на вкладке «Тема».
      </p>
    </template>
  </div>
</template>
<style scoped>
.warmup-settings {font-size:14px}
.warmup-setting-row {min-height:38px;margin:0;padding:7px 0}
.warmup-settings .toggle-row {color:inherit}
.warmup-settings .toggle-row input {width:38px!important;height:22px;margin:0}
.warmup-settings .toggle-row input::after {width:15px;height:15px;top:2px;left:3px}
.warmup-settings .toggle-row input:checked::after {left:18px}
.warmup-settings .toggle-row input:checked {background:var(--lobby-accent-bg);border-color:var(--lobby-accent-border)}
.warmup-settings .toggle-row input:checked::after {background:var(--lobby-accent-text)}
.warmup-setting-topic,.warmup-setting-topic select {color:inherit}
.warmup-settings select,.warmup-detail-link {background-color:#25252d;border-color:#41414b}
.warmup-setting-tabs {margin-bottom:8px}
.warmup-setting-tabs button {flex:1}
.warmup-setting-topic {display:grid;gap:5px;margin:5px 0 7px}
.warmup-settings .warmup-setting-topic select {width:100%;margin:0}
.warmup-settings p {margin:6px 0;font-size:13px}
.warmup-replacement {margin:10px 0;padding:10px 12px;border:1px solid var(--lobby-accent-border);border-radius:8px;background:var(--lobby-accent-bg)}
.warmup-replacement .warmup-setting-topic {margin-bottom:8px}
.warmup-detail-link {display:flex;align-items:center;justify-content:space-between;width:100%}
.warmup-detail-link svg {transform:rotate(-90deg)}
.warmup-total {display:flex;justify-content:space-between;align-items:center;gap:6px;margin:6px 0;font-variant-numeric:tabular-nums}
.warmup-total b {font-size:15px}
.warmup-count-summary {display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:5px;margin-bottom:7px}
.warmup-count-summary span {padding:3px 4px;border:1px solid var(--line);border-radius:6px;background:var(--field);text-align:center;color:var(--secondary);font-size:11px}
.warmup-count-summary b {color:var(--lobby-accent-text)}
.warmup-count-editor {border:1px solid #35353d;border-radius:10px;background:#19191f;overflow:hidden}
.warmup-count-options {display:grid;gap:6px;padding:8px}
.warmup-count-row {display:grid;grid-template-columns:minmax(63px,.78fr) minmax(0,2fr);gap:5px;align-items:center}
.warmup-count-row>b {font-size:12px}
.warmup-count-preview {display:grid;gap:4px;padding:7px 8px;border-top:1px dashed var(--lobby-accent-border);background:var(--lobby-accent-bg)}
.warmup-count-preview .warmup-total {margin:0}
.warmup-count-preview small {color:var(--secondary)}
.warmup-error {display:flex;align-items:center;gap:10px;background:#321f25;border:1px solid #804653;border-radius:8px;color:#ffb6bc;padding:10px 12px}
@media(max-width:440px) {
  .warmup-settings select {font-size:16px}
}
</style>
