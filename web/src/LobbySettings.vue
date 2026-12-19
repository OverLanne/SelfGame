<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import LobbyWarmup from './LobbyWarmup.vue'
import { warmupReplacements, type GameView, type Player, type WarmupSettings } from './api'
import UiIcon from './UiIcon.vue'
import { quantity } from './gameLabels'

const props = defineProps<{ game: GameView; players: Player[]; packStatus?: string }>()
const emit = defineEmits<{ save: [settings: GameView['settings']]; close: [] }>()
const form = ref({ ...props.game.settings, finalEnabled: props.game.settings.finalEnabled ?? true })
const section = ref<'timers' | 'rules' | 'events' | 'pack' | 'warmup'>()
const stages = ['Разминка', 'Раунды', 'Финал']
const stage = ref(0)
const stageBack = ['', '← К разминке', '← К раундам']
const stageNext = ['К раундам →', 'К финалу →', '']
const eventFields = [
  { key: 'cats', title: 'Кот в мешке', hint: 'Выбирающий передаёт вопрос другому игроку. Только получатель может ответить.' },
  { key: 'riskFree', title: 'Вопрос без риска', hint: 'Отвечает владелец хода. Верный ответ приносит двойной номинал, ошибка или пас — ноль.' },
  { key: 'auctions', title: 'Аукцион', hint: 'Игроки делают ставки. Победитель торгов отвечает за свою ставку.' },
] as const
const emptyWarmup: WarmupSettings = { enabled:false, topic:null, counts:[0,0,0] }
const detailed = ref<WarmupSettings>()
const warmup = computed(() => detailed.value ?? form.value.warmup ?? emptyWarmup)
const candidates = computed(() => props.game.warmupTopics ?? [])
const selectedTopic = computed(() => candidates.value.find(t => t.id === warmup.value.topic))
const replacements = computed(() => warmupReplacements(candidates.value, selectedTopic.value, props.game.eventCapacity))
const replacement = computed(() => replacements.value.find(t => t.id === warmup.value.replacement))
const warmupValid = computed(() => !warmup.value.enabled ||
  warmup.value.counts.some(n => n > 0) && candidates.value.some(t =>
    (warmup.value.topic ? t.id === warmup.value.topic : !t.round) &&
    (!t.round || !!replacement.value) && t.counts.every((n,i) => n >= warmup.value.counts[i])))
const eventCapacity = computed(() => (warmup.value.enabled ? replacement.value?.eventCapacity : undefined)
  ?? props.game.eventCapacity ?? props.game.rounds * (props.game.roundQuestions ?? 20))
const eventsValid = computed(() => eventFields.reduce((sum, field) => sum + form.value[field.key], 0) <= eventCapacity.value)
function updateWarmup(value: WarmupSettings) {
  if (detailed.value) detailed.value = value
  else form.value.warmup = value
}
function save() {
  if (!warmupValid.value || !detailed.value && !eventsValid.value) return
  if (detailed.value) {
    form.value.warmup = detailed.value
    leaveDetails()
  }
  else emit('save', form.value)
}
function close() {
  if (detailed.value) leaveDetails()
  else emit('close')
}
const formElement = ref<HTMLFormElement>()
const heading = ref<HTMLElement>()
const content = ref<HTMLElement>()
async function resetContent(target?: HTMLElement | null) {
  await nextTick()
  if (content.value) content.value.scrollTop = 0
  target?.focus({ preventScroll: true })
}
function openDetails() {
  detailed.value = { ...warmup.value, counts: [...warmup.value.counts] }
  void resetContent(heading.value)
}
function leaveDetails() {
  detailed.value = undefined
  void resetContent(heading.value)
}
function showStage(index: number) {
  stage.value = index
  void resetContent(content.value?.querySelector<HTMLButtonElement>('[data-stage="' + index + '"]'))
}
function escapeDetails(event: KeyboardEvent) {
  if (!detailed.value || event.defaultPrevented) return
  event.preventDefault()
  leaveDetails()
}
const groups = computed(() => [
  { key: 'timers', icon: 'clock', title: 'Время на вопрос', detail: [form.value.read + ' с', form.value.buzz + ' с', form.value.unlimitedAnswer ? 'Ответ без лимита' : form.value.answer + ' с'].join(' · ') },
  { key: 'rules', icon: 'list', title: 'Ход и правила', detail: (props.players.find(p => p.id === form.value.first)?.name ?? 'Жеребьёвка') + ' · Штраф ' + (form.value.penalty ? 'вкл.' : 'выкл.') },
  { key: 'warmup', icon: 'rounds', title: 'Разминка и финал', detail: 'Разминка ' + (form.value.warmup?.enabled ? 'вкл.' : 'выкл.') + ' · Финал ' + (form.value.finalEnabled ? 'вкл.' : 'выкл.') },
  { key: 'events', icon: 'grid', title: 'Особые события', detail: 'Коты · ' + form.value.cats + '　Аукционы · ' + form.value.auctions + (form.value.riskFree ? '　Без риска · ' + form.value.riskFree : '') },
  { key: 'pack', icon: 'paperclip', title: 'Проверка пака', detail: props.packStatus || 'Фото, видео и аудио' },
] as const)
async function navigate(key?: typeof section.value) {
  if (detailed.value) { leaveDetails(); return }
  if (!formElement.value?.reportValidity()) return
  const previous = section.value
  if (key === 'warmup') stage.value = 0
  section.value = key
  await nextTick()
  if (content.value) content.value.scrollTop = 0
  if (key) heading.value?.focus({ preventScroll: true })
  else formElement.value?.querySelector<HTMLButtonElement>('[data-section="' + previous + '"]')?.focus({ preventScroll: true })
}
function setLimit(unlimited: boolean) {
  if (!Number.isInteger(form.value.answer) || form.value.answer < 1 || form.value.answer > 120) form.value.answer = props.game.settings.answer
  form.value.unlimitedAnswer = unlimited
}
</script>
<template>
  <form ref="formElement" class="lobby-settings menu-form" @submit.prevent="save" @keydown.esc="escapeDetails">
    <div class="menu-heading">
      <button v-if="section" type="button" :aria-label="detailed ? 'К разминке' : 'К разделам настроек'" @click="navigate()"><UiIcon name="back"/></button>
      <h2 id="settings-title" ref="heading" tabindex="-1">{{ detailed ? 'Подробная настройка' : groups.find(g => g.key === section)?.title ?? 'Настройки лобби' }}</h2>
      <button type="button" aria-label="Закрыть настройки" @click="close"><UiIcon name="close"/></button>
    </div>
    <div ref="content" class="menu-content">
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
        <div v-if="!detailed" class="lobby-stage-track" role="group" aria-label="Этапы игры">
          <button v-for="(label, index) in stages" :key="label" type="button" :data-stage="index"
            :class="{ reached: index <= stage }" :aria-current="index === stage ? 'step' : undefined"
            @click="showStage(index)">{{ label }}</button>
        </div>
        <div v-show="stage === 0" :class="{ 'lobby-stage-panel': !detailed }">
          <LobbyWarmup :model="warmup" :topics="candidates" :replacements="replacements" :detailed="!!detailed"
            @update="updateWarmup" @details="openDetails" />
        </div>
        <section v-if="!detailed && stage === 1" class="lobby-stage-panel" aria-labelledby="lobby-rounds-heading">
          <h3 id="lobby-rounds-heading">Основные раунды</h3>
          <p class="muted">{{ quantity(game.rounds, 'раунд', 'раунда', 'раундов') }}<template v-if="game.roundTopics">
            · {{ quantity(game.roundTopics, 'тема', 'темы', 'тем') }} в каждом
          </template></p>
        </section>
        <section v-if="!detailed && stage === 2" class="lobby-stage-panel">
          <label class="toggle-row final-setting">Провести финал
            <input v-model="form.finalEnabled" type="checkbox" role="switch">
          </label>
          <p class="muted">{{ form.finalEnabled ? 'После последнего раунда игроки выберут тему и сделают ставки на финальный вопрос.' : 'После последнего раунда откроются итоги игры.' }}</p>
        </section>
        <div v-if="!detailed" class="lobby-stage-actions">
          <button v-if="stage > 0" type="button" @click="showStage(stage - 1)">{{ stageBack[stage] }}</button>
          <button v-if="stage < stages.length - 1" type="button" class="stage-next" @click="showStage(stage + 1)">{{ stageNext[stage] }}</button>
        </div>
      </template>
      <template v-else-if="section === 'events'">
        <div v-for="field in eventFields" :key="field.key" class="event-setting">
          <label :for="'count-' + field.key">{{ field.title }}</label>
          <input :id="'count-' + field.key" v-model.number="form[field.key]" type="number" min="0"
            :aria-describedby="'hint-' + field.key"
            :disabled="field.key === 'riskFree' && !form.penalty"
            :max="eventCapacity - eventFields.reduce((sum, other) => sum + (other.key === field.key ? 0 : form[other.key]), 0)" required>
          <p :id="'hint-' + field.key" class="lobby-setting-hint">{{ field.hint }}</p>
        </div>
        <small>Количество событий на всю игру.<template v-if="game.eventCapacity != null && game.eventCapacity < game.rounds * (game.roundQuestions ?? 20)"> Доступно ячеек без ×2 — {{ game.eventCapacity }}.</template><template v-if="!form.penalty"> Для вопроса без риска включите штраф в разделе «Ход и правила».</template></small>
      </template>
      <slot v-else/>
      <p v-if="!eventsValid && !detailed" class="muted">После замены доступно {{ eventCapacity }} ячеек для событий. Уменьшите их количество в разделе «Особые события».</p>
    </div>
    <div class="host-actions"><button type="button" @click="close">Отмена</button><button class="primary" :disabled="!warmupValid || !detailed && !eventsValid">{{ detailed ? 'Применить' : 'Сохранить' }}</button></div>
  </form>
</template>
<style scoped>
.menu-heading,.menu-item,.menu-content>label,.mode-row{display:flex;align-items:center;gap:10px}
.menu-heading h2{font-size:18px;margin:0;flex:1}
.menu-heading h2:focus{outline:none}
.menu-heading button{padding:6px;display:grid;place-items:center}
.menu-content{display:grid;gap:8px;margin:14px 0;min-width:0;overscroll-behavior:contain;scrollbar-gutter:stable}
.menu-item{text-align:left;width:100%;padding:10px 12px}
.menu-item span{flex:1}.menu-item small,.menu-item strong{display:block}
.menu-item>.ui-icon:first-child{color:var(--lobby-accent-text)}.menu-item>.ui-icon:last-child{transform:rotate(-90deg);width:14px}
.menu-content>label,.mode-row{justify-content:space-between;flex-wrap:wrap;font-size:14px;min-height:38px;margin:0}
.lobby-stage-track{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:4px}
.lobby-stage-track button{display:grid;justify-items:center;gap:4px;min-width:0;padding:6px 2px;border:0;border-radius:0;background:transparent;color:var(--secondary);font-size:13px}
.lobby-stage-track button::before{content:"";width:min(100%,60px);height:4px;border-radius:4px;background:var(--line)}
.lobby-stage-track button.reached::before{background:var(--lobby-accent-border)}
.lobby-stage-track button[aria-current=step]{color:var(--lobby-accent-text);font-weight:700}
.lobby-stage-track button[aria-current=step]::before{background:var(--accent)}
.lobby-stage-panel{min-width:0;padding:8px 10px;border:1px solid var(--line);border-radius:8px;background:var(--field);font-size:14px}
.lobby-stage-panel h3{margin:0 0 4px;font-size:14px}
.lobby-stage-actions{display:flex;gap:6px}
.lobby-stage-actions button{flex:1;padding:6px;font-size:13px}
.lobby-stage-actions .stage-next{background:var(--lobby-accent-bg);border-color:var(--lobby-accent-border);color:var(--lobby-accent-text)}
.final-setting{font-weight:700;color:inherit}
.final-setting input{width:38px!important;height:22px;margin:0}
.final-setting input::after{width:15px;height:15px;top:2px;left:3px}
.final-setting input:checked::after{left:18px}
.final-setting input:checked{background:var(--lobby-accent-bg);border-color:var(--lobby-accent-border)}
.final-setting input:checked::after{background:var(--lobby-accent-text)}
.menu-content input[type=number]{width:67px;margin:0}.menu-content select{width:auto;max-width:100%;margin:0}
.menu-form .host-actions{border-top:1px solid var(--line);padding-top:12px}
.event-setting {display:grid;grid-template-columns:minmax(0,1fr) auto;align-items:center;gap:5px 10px}
.event-setting label {margin:0;font-size:14px}
.event-setting .lobby-setting-hint {grid-column:1/-1}
</style>
