<script setup lang="ts">
import UiToast from './UiToast.vue'
import { computed, ref } from 'vue'
import UiIcon from './UiIcon.vue'
import type { WarmupSettings, WarmupTopic } from './api'

const props = defineProps<{ model: WarmupSettings; topics: WarmupTopic[]; detailed: boolean }>()
const emit = defineEmits<{ update: [value: WarmupSettings]; details: [] }>()
const tabs = ['Тема', 'Состав']
const levels = ['Лёгкие', 'Средние', 'Сложные']
const tab = ref(0)
const blocked = ref(0)
const eligible = computed(() => props.topics.filter(t =>
  (!props.model.topic || t.id === props.model.topic) && t.counts.every((n, i) => n >= props.model.counts[i])))
const total = computed(() => props.model.counts.reduce((sum, n) => sum + n, 0))
const topic = computed(() => props.topics.find(t => t.id === props.model.topic))
const limit = (i: number) => topic.value?.counts[i] ?? Math.max(0, ...props.topics.map(t => t.counts[i]))
function select(value: string | null) {
  const chosen = props.topics.find(t => t.id === value) ?? props.topics[0]
  const source = total.value ? props.model.counts : [3, 3, 3]
  const counts = source.map((n, i) => Math.min(n, chosen?.counts[i] ?? 0))
  if (!counts.some(Boolean) && chosen && !props.detailed) {
    counts.splice(0, 3, ...chosen.counts.map(n => Math.min(3,n)))
  }
  emit('update', { ...props.model, topic: value, counts })
}
function toggle(event: Event) {
  if (!props.model.enabled && !props.topics.length) {
    (event.target as HTMLInputElement).checked = false
    blocked.value++
    return
  }
  if (!total.value) {
    const source = props.topics.reduce<WarmupTopic | undefined>((best, t) =>
      !best || t.counts.reduce((a,b) => a + Math.min(b,3), 0) > best.counts.reduce((a,b) => a + Math.min(b,3), 0) ? t : best, undefined)
    emit('update', { enabled: !props.model.enabled, topic: null, counts: source?.counts.map(n => Math.min(n,3)) ?? [0,0,0] })
  } else emit('update', { ...props.model, enabled: !props.model.enabled })
}
function change(i: number, delta: number) {
  const counts = [...props.model.counts]
  counts[i] += delta
  emit('update', { ...props.model, counts })
}
</script>

<template>
  <div class="warmup-settings">
    <label v-if="!detailed" class="warmup-setting-row toggle-row"><b>Провести разминку</b>
      <input type="checkbox" role="switch" :checked="model.enabled" @change="toggle">
    </label>
    <UiToast v-if="blocked" :key="blocked" message="Недостаточно тем для разминки. Добавьте в пак ещё одну открытую тему сверх числа мест в раундах." @close="blocked = 0"/>
    <p v-if="!model.enabled" class="muted">{{ topics.length ? 'Игра начнётся с раунда 1.' : 'Для разминки нужна отдельная тема вне основных раундов.' }}</p>
    <template v-else>
      <div v-if="detailed" class="warmup-setting-tabs" role="tablist" aria-label="Настройка разминки">
        <button v-for="(label,i) in tabs" :key="label" type="button" role="tab" :aria-selected="tab === i" @click="tab = i">{{ label }}</button>
      </div>
      <template v-if="!detailed || tab === 0">
        <label class="warmup-setting-topic">{{ detailed ? 'Тема разминки' : 'Тема' }}
          <select aria-label="Тема разминки" :value="model.topic ?? ''" @change="select(($event.target as HTMLSelectElement).value || null)">
            <option value="">Случайная при старте</option>
            <option v-for="t in topics" :key="t.id" :value="t.id">{{ t.name }}</option>
          </select>
        </label>
        <template v-if="!detailed">
          <div class="warmup-setting-row total"><b>Вопросов · {{ total }}</b><small>По 100 очков</small></div>
          <button type="button" class="warmup-detail-link" @click="emit('details')">Подробная настройка <UiIcon name="chevron"/></button>
        </template>
        <p v-else class="muted">{{ topic ? 'Свободные карточки по сложности · ' + topic.counts.join(' / ') : 'Подходящих тем для этого состава · ' + eligible.length }}</p>
      </template>
      <template v-else>
        <div v-for="(label,i) in levels" :key="label" class="warmup-setting-row">
          <span>{{ label }} <small>до {{ limit(i) }}</small></span>
          <span class="warmup-setting-step">
            <button type="button" :aria-label="'Уменьшить · ' + label" :disabled="!model.counts[i]" @click="change(i,-1)">−</button>
            <b>{{ model.counts[i] }}</b>
            <button type="button" :aria-label="'Увеличить · ' + label" :disabled="model.counts[i] >= limit(i)" @click="change(i,1)">+</button>
          </span>
        </div>
        <div class="warmup-setting-row total"><b>Всего вопросов</b><strong>{{ total }}</strong></div>
      </template>
      <UiToast v-if="!total || !eligible.length" :message="total ? 'Нет темы с таким набором вопросов.' : 'Добавьте хотя бы один вопрос.'"/>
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
.warmup-settings .toggle-row input:checked {background:#5155a9;border-color:#767bc9}
.warmup-setting-topic,.warmup-setting-topic select {color:inherit}
.warmup-settings select,.warmup-detail-link,.warmup-setting-step button {background-color:#25252d;border-color:#41414b}
.warmup-setting-row.total {border-top:1px solid var(--line)}
.warmup-setting-tabs {display:flex;border-bottom:1px solid var(--line);margin-bottom:12px}
.warmup-setting-tabs button {flex:1;background:none;border:0;border-bottom:2px solid transparent;border-radius:0;padding:8px;color:var(--secondary)}
.warmup-setting-tabs button[aria-selected=true] {color:inherit;border-color:#9298ff}
.warmup-setting-topic {display:grid;gap:6px;margin:9px 0 16px}
.warmup-settings .warmup-setting-topic select {width:100%;margin:0}
.warmup-settings p {margin:6px 0;font-size:13px}
.warmup-detail-link {display:flex;align-items:center;justify-content:space-between;width:100%}
.warmup-detail-link svg {transform:rotate(-90deg)}
.warmup-setting-step button {width:30px;height:28px;padding:0}
.warmup-error {display:flex;align-items:center;gap:10px;background:#321f25;border:1px solid #804653;border-radius:8px;color:#ffb6bc;padding:10px 12px}
</style>
