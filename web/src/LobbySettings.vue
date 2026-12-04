<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import LobbyWarmup from './LobbyWarmup.vue'
import type { GameView, Player, WarmupSettings } from './api'
import UiIcon from './UiIcon.vue'

const props = defineProps<{ game: GameView; players: Player[]; packStatus?: string; saveError?: string }>()
const emit = defineEmits<{ save: [settings: GameView['settings']]; close: [] }>()
const form = ref({ ...props.game.settings })
const section = ref<'timers' | 'rules' | 'events' | 'pack' | 'warmup'>()
const emptyWarmup: WarmupSettings = { enabled:false, topic:null, counts:[0,0,0] }
const detailed = ref<WarmupSettings>()
const warmup = computed(() => detailed.value ?? form.value.warmup ?? emptyWarmup)
const candidates = computed(() => props.game.warmupTopics ?? [])
const warmupValid = computed(() => !warmup.value.enabled ||
  warmup.value.counts.some(n => n > 0) && candidates.value.some(t =>
    (!warmup.value.topic || t.id === warmup.value.topic) && t.counts.every((n,i) => n >= warmup.value.counts[i])))
function updateWarmup(value: WarmupSettings) {
  if (detailed.value) detailed.value = value
  else form.value.warmup = value
}
function save() {
  if (detailed.value) { form.value.warmup = detailed.value; detailed.value = undefined }
  else emit('save', form.value)
}
function close() {
  if (detailed.value) detailed.value = undefined
  else emit('close')
}
const formElement = ref<HTMLFormElement>()
const heading = ref<HTMLElement>()
const groups = computed(() => [
  { key: 'timers', icon: 'clock', title: 'Время на вопрос', detail: [form.value.read + ' с', form.value.buzz + ' с', form.value.unlimitedAnswer ? 'Ответ без лимита' : form.value.answer + ' с'].join(' · ') },
  { key: 'rules', icon: 'list', title: 'Ход и правила', detail: (props.players.find(p => p.id === form.value.first)?.name ?? 'Жеребьёвка') + ' · Штраф ' + (form.value.penalty ? 'вкл.' : 'выкл.') },
  { key: 'warmup', icon: 'rounds', title: 'Разминка', detail: form.value.warmup?.enabled ? 'Включена' : 'Выключена' },
  { key: 'events', icon: 'grid', title: 'Особые события', detail: 'Коты · ' + form.value.cats + '　Аукционы · ' + form.value.auctions },
  { key: 'pack', icon: 'paperclip', title: 'Проверка пака', detail: props.packStatus || 'Фото, видео и аудио' },
] as const)
async function navigate(key?: typeof section.value) {
  if (detailed.value) { detailed.value = undefined; return }
  if (!formElement.value?.reportValidity()) return
  const previous = section.value
  section.value = key
  await nextTick()
  if (key) heading.value?.focus()
  else formElement.value?.querySelector<HTMLButtonElement>('[data-section="' + previous + '"]')?.focus()
}
function setLimit(unlimited: boolean) {
  if (!Number.isInteger(form.value.answer) || form.value.answer < 1 || form.value.answer > 120) form.value.answer = props.game.settings.answer
  form.value.unlimitedAnswer = unlimited
}
</script>
<template>
  <form ref="formElement" class="lobby-settings menu-form" @submit.prevent="save">
    <div class="menu-heading">
      <button v-if="section" type="button" aria-label="К разделам настроек" @click="navigate()"><UiIcon name="back"/></button>
      <h2 id="settings-title" ref="heading" tabindex="-1">{{ detailed ? 'Подробная настройка' : groups.find(g => g.key === section)?.title ?? 'Настройки лобби' }}</h2>
      <button type="button" aria-label="Закрыть настройки" @click="close"><UiIcon name="close"/></button>
    </div>
    <div class="menu-content">
      <template v-if="!section">
        <button v-for="g in groups" :key="g.key" type="button" class="menu-item" :data-section="g.key" @click="navigate(g.key)">
          <UiIcon :name="g.icon"/><span><strong>{{ g.title }}</strong><small>{{ g.detail }}</small></span><UiIcon name="chevron"/>
        </button>
      </template>
      <template v-else-if="section === 'timers'">
        <label>Подготовка, с<input v-model.number="form.prepare" type="number" min="1" max="15" required></label>
        <label>Чтение вопроса, с<input v-model.number="form.read" type="number" min="1" max="120" required></label>
        <label>Приём сигнала, с<input v-model.number="form.buzz" type="number" min="1" max="120" required></label>
        <div class="mode-row">Устный ответ<div class="segmented" role="group" aria-label="Режим устного ответа">
          <button type="button" :aria-pressed="!form.unlimitedAnswer" @click="setLimit(false)">По таймеру</button>
          <button type="button" :aria-pressed="!!form.unlimitedAnswer" @click="setLimit(true)">Без лимита</button>
        </div></div>
        <label v-if="!form.unlimitedAnswer">Время ответа, с<input v-model.number="form.answer" type="number" min="1" max="120" required></label>
      </template>
      <template v-else-if="section === 'rules'">
        <label>Первый ход<select v-model="form.first"><option :value="null">Жеребьёвка при старте</option><option v-for="p in players" :key="p.id" :value="p.id">{{ p.name }}</option></select></label>
        <label class="toggle-row">Штраф за неверный ответ<input v-model="form.penalty" type="checkbox" role="switch"></label>
        <label class="toggle-row">Автостарт аудио и видео<input v-model="form.autoplay" type="checkbox" role="switch"></label>
      </template>
      <LobbyWarmup v-else-if="section === 'warmup'" :model="warmup" :topics="candidates" :detailed="!!detailed"
        @update="updateWarmup" @details="detailed = { ...warmup, counts: [...warmup.counts] }" />
      <template v-else-if="section === 'events'">
        <label>Кот в мешке<input v-model.number="form.cats" type="number" min="0" :max="game.rounds * 20 - form.auctions" required></label>
        <label>Аукцион<input v-model.number="form.auctions" type="number" min="0" :max="game.rounds * 20 - form.cats" required></label>
        <small>Количество событий на всю игру.</small>
      </template>
      <slot v-else/>
    </div>
    <p v-if="saveError" role="alert" class="error">{{ saveError }}</p>
    <div class="host-actions"><button type="button" @click="close">Отмена</button><button class="primary" :disabled="!warmupValid">{{ detailed ? 'Применить' : 'Сохранить' }}</button></div>
  </form>
</template>
<style scoped>
.menu-heading,.menu-item,.menu-content>label,.mode-row{display:flex;align-items:center;gap:10px}
.menu-heading h2{font-size:18px;margin:0;flex:1}
.menu-heading h2:focus{outline:none}
.menu-heading button{padding:6px;display:grid;place-items:center}
.menu-content{display:grid;gap:8px;margin:14px 0}
.menu-item{text-align:left;width:100%;padding:10px 12px}
.menu-item span{flex:1}.menu-item small,.menu-item strong{display:block}
.menu-item>.ui-icon:first-child{color:#bac1ff}.menu-item>.ui-icon:last-child{transform:rotate(-90deg);width:14px}
.menu-content>label,.mode-row{justify-content:space-between;flex-wrap:wrap;font-size:14px;min-height:38px;margin:0}
.menu-content input[type=number]{width:67px;margin:0}.menu-content select{width:auto;max-width:100%;margin:0}
.menu-form .host-actions{border-top:1px solid var(--line);padding-top:12px}
</style>
