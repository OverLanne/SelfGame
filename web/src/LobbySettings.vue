<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import LobbyWarmup from './LobbyWarmup.vue'
import type { GameView, Player, WarmupSettings } from './api'
import UiIcon from './UiIcon.vue'

const props = defineProps<{ game: GameView; players: Player[]; packStatus?: string }>()
const emit = defineEmits<{ save: [settings: GameView['settings']]; close: [] }>()
const form = ref({ ...props.game.settings, finalEnabled: props.game.settings.finalEnabled ?? true })
const section = ref<'timers' | 'rules' | 'events' | 'pack' | 'warmup'>()
const eventFields = [
  { key: 'cats', title: 'Кот в мешке', hint: 'Выбирающий передаёт вопрос другому игроку. Только получатель может ответить.' },
  { key: 'riskFree', title: 'Вопрос без риска', hint: 'Отвечает владелец хода. Верный ответ приносит двойной номинал, ошибка или пас — ноль.' },
  { key: 'auctions', title: 'Аукцион', hint: 'Игроки делают ставки. Победитель торгов отвечает за свою ставку.' },
] as const
const eventHint = ref<string>()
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
  { key: 'warmup', icon: 'rounds', title: 'Разминка и финал', detail: 'Разминка ' + (form.value.warmup?.enabled ? 'вкл.' : 'выкл.') + ' · Финал ' + (form.value.finalEnabled ? 'вкл.' : 'выкл.') },
  { key: 'events', icon: 'grid', title: 'Особые события', detail: 'Коты · ' + form.value.cats + '　Аукционы · ' + form.value.auctions + (form.value.riskFree ? '　Без риска · ' + form.value.riskFree : '') },
  { key: 'pack', icon: 'paperclip', title: 'Проверка пака', detail: props.packStatus || 'Фото, видео и аудио' },
] as const)
async function navigate(key?: typeof section.value) {
  if (detailed.value) { detailed.value = undefined; return }
  if (!formElement.value?.reportValidity()) return
  const previous = section.value
  eventHint.value = undefined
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
        <label class="toggle-row">Штраф за неверный ответ<input v-model="form.penalty" type="checkbox" role="switch" @change="!form.penalty && (form.riskFree = 0)"></label>
        <label class="toggle-row">Автостарт аудио и видео<input v-model="form.autoplay" type="checkbox" role="switch"></label>
      </template>
      <template v-else-if="section === 'warmup'">
        <LobbyWarmup :model="warmup" :topics="candidates" :detailed="!!detailed"
          @update="updateWarmup" @details="detailed = { ...warmup, counts: [...warmup.counts] }" />
        <label v-if="!detailed" class="toggle-row final-setting">Провести финал
          <input v-model="form.finalEnabled" type="checkbox" role="switch">
        </label>
      </template>
      <template v-else-if="section === 'events'">
        <div v-for="field in eventFields" :key="field.key" class="event-setting">
          <label :for="'count-' + field.key">{{ field.title }}</label>
          <span class="event-info" @pointerenter="eventHint = field.key" @pointerleave="eventHint = undefined">
            <button type="button" :aria-label="'О событии «' + field.title + '»'" :aria-describedby="'hint-' + field.key"
              @focus="eventHint = field.key" @click="eventHint = field.key" @blur="eventHint = undefined"
              @keydown.esc.stop.prevent="eventHint = undefined">i</button>
            <span v-show="eventHint === field.key" :id="'hint-' + field.key" role="tooltip">{{ field.hint }}</span>
          </span>
          <input :id="'count-' + field.key" v-model.number="form[field.key]" type="number" min="0"
            :disabled="field.key === 'riskFree' && !form.penalty"
            :max="(game.eventCapacity ?? game.rounds * (game.roundQuestions ?? 20)) - eventFields.reduce((sum, other) => sum + (other.key === field.key ? 0 : form[other.key]), 0)" required>
        </div>
        <small>Количество событий на всю игру.<template v-if="game.eventCapacity != null && game.eventCapacity < game.rounds * (game.roundQuestions ?? 20)"> Доступно ячеек без ×2 — {{ game.eventCapacity }}.</template><template v-if="!form.penalty"> Для вопроса без риска включите штраф в разделе «Ход и правила».</template></small>
      </template>
      <slot v-else/>
    </div>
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
.menu-content > .final-setting { border-top:1px solid var(--line); padding:10px 0 0; font-weight:700 }
.menu-content > .final-setting input {width:38px!important;height:22px;margin:0}
.menu-content > .final-setting input::after {width:15px;height:15px;top:2px;left:3px}
.menu-content > .final-setting input:checked::after {left:18px}
.menu-content > .final-setting input:checked {background:#5155a9;border-color:#767bc9}
.menu-content input[type=number]{width:67px;margin:0}.menu-content select{width:auto;max-width:100%;margin:0}
.menu-form .host-actions{border-top:1px solid var(--line);padding-top:12px}
.event-setting {position:relative;display:flex;align-items:center;gap:5px;min-height:38px}
.event-setting label {margin:0;font-size:14px}
.event-setting input {margin-left:auto!important}
.event-info button {display:grid;place-items:center;width:24px;height:24px;padding:0;border:0;background:none;color:#b7b9cc;font:bold 13px Georgia,serif}
.event-info button::before {content:"";position:absolute;width:16px;height:16px;border:1px solid currentColor;border-radius:50%}
.event-info [role=tooltip] {position:absolute;z-index:2;left:0;top:calc(50% + 10px);width:min(260px,100%);padding:9px 12px;color:#edecfa;background:#292a39;border:1px solid #51536d;border-radius:8px;font-size:13px;box-shadow:0 5px 15px #0005}
</style>
