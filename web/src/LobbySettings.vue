<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { finalModes } from './draft'
import LobbyWarmup from './LobbyWarmup.vue'
import { warmupReplacements, type GameView, type Player, type WarmupSettings } from './api'
import UiIcon from './UiIcon.vue'
import { quantity } from './gameLabels'

const props = defineProps<{ game: GameView; players: Player[]; packStatus?: string }>()
const emit = defineEmits<{ save: [settings: GameView['settings']]; close: [] }>()
const form = ref({ ...props.game.settings, doubles:props.game.settings.doubles ?? 0, finalEnabled: props.game.settings.finalEnabled ?? true })
// Losing the connection keeps a seat. Removing the seat invalidates the choice.
watch(() => props.players, players => {
  if (form.value.first && !players.some(player => player.id === form.value.first)) form.value.first = null
}, { immediate: true })
const section = ref<'timers' | 'rules' | 'events' | 'pack' | 'warmup'>()
const stages = ['Разминка', 'Раунды', 'Финал']
const stage = ref(0)
const stageBack = ['', '← К разминке', '← К раундам']
const stageNext = ['К раундам →', 'К финалу →', '']
const timerFields = [
  { key:'prepare', title:'Подготовка, с', max:15 },
  { key:'read', title:'Чтение вопроса, с', max:120 },
  { key:'buzz', title:'Приём сигнала, с', max:120 },
  { key:'answer', title:'Устный ответ, с', max:120 },
] as const
const activeEvent = ref(0)
const eventColors = ['#bdabff','#75dbc1','#ffc379','#8ebaff']
const eventFields = [
  { key: 'cats', title: 'Кот в мешке', hint: 'Выбирающий передаёт вопрос другому игроку. Только получатель может ответить.' },
  { key: 'riskFree', title: 'Вопрос без риска', hint: 'Отвечает владелец хода. За верный ответ — номинал, за ошибку — ноль.' },
  { key: 'doubles', title: 'Двойная цена ×2', hint: 'Удваивает цену и возможный штраф. Добавляется к ×2 из пака.' },
  { key: 'auctions', title: 'Аукцион', hint: 'Торги от 100 очков. Победитель торгов отвечает за свою ставку.' },
] as const
function available(key:typeof eventFields[number]['key']) {
  return Math.max(0,eventCapacity.value-eventTotal.value+Number(form.value[key]))
}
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
const eventTotal = computed(() => eventFields.reduce((sum, field) => sum + Number(form.value[field.key]), 0))
const countsValid = computed(() => eventFields.every(({ key }) => Number.isSafeInteger(form.value[key]) && form.value[key] >= 0))
const eventsValid = computed(() => countsValid.value && eventTotal.value <= eventCapacity.value)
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
  { key: 'timers', icon: 'clock', title: 'Время на вопрос', detail: timerFields.map(({key}) => key === 'answer' && form.value.unlimitedAnswer ? 'Без лимита' : form.value[key] + ' с').join(' · ') },
  { key: 'rules', icon: 'list', title: 'Ход и правила', detail: (props.players.find(p => p.id === form.value.first)?.name ?? 'Жеребьёвка') + ' · Штраф ' + (form.value.penalty ? 'вкл.' : 'выкл.') },
  { key: 'warmup', icon: 'rounds', title: 'Разминка и финал', detail: 'Разминка ' + (form.value.warmup?.enabled ? 'вкл.' : 'выкл.') + ' · Финал ' + (form.value.finalEnabled ? 'вкл.' : 'выкл.') },
  { key: 'events', icon: 'grid', title: 'Особые события', detail: eventTotal.value + ' из ' + eventCapacity.value + ' ячеек' },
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
    <div ref="content" class="menu-content" :key="section">
      <template v-if="!section">
        <button v-for="g in groups" :key="g.key" type="button" class="menu-item settings-entry" :data-section="g.key" @click="navigate(g.key)">
          <UiIcon :name="g.icon"/><span><strong>{{ g.title }}</strong><small>{{ g.detail }}</small></span><UiIcon name="chevron"/>
        </button>
      </template>
      <template v-else-if="section === 'timers'">
        <div class="timer-tiles">
          <div v-for="field in timerFields" :key="field.key" class="scale-setting timer-setting">
            <label :for="'timer-'+field.key">{{ field.title }}</label>
            <input type="range" min="1" :max="field.max" v-model.number="form[field.key]"
              :aria-label="'Шкала · '+field.title" :disabled="field.key==='answer' && form.unlimitedAnswer">
            <input :id="'timer-'+field.key" type="number" inputmode="numeric" min="1" :max="field.max" required
              v-model.number="form[field.key]" :disabled="field.key==='answer' && form.unlimitedAnswer">
            <div v-if="field.key==='answer'" class="segmented" role="group" aria-label="Режим устного ответа">
              <button type="button" :aria-pressed="!form.unlimitedAnswer" @click="setLimit(false)">По таймеру</button>
              <button type="button" :aria-pressed="!!form.unlimitedAnswer" @click="setLimit(true)">Без лимита</button>
            </div>
          </div>
        </div>
      </template>
      <template v-else-if="section === 'rules'">
        <div class="rule-tiles">
          <label class="rule-card first-turn">Первый ход
            <select v-model="form.first"><option :value="null">Жеребьёвка при старте</option><option v-for="p in players" :key="p.id" :value="p.id">{{ p.name }}</option></select>
          </label>
          <label class="rule-card toggle-row final-setting">
            <span>Штраф за неверный ответ<small id="penalty-note">{{ form.penalty ? 'При ошибке снимается цена вопроса.' : 'Без штрафа событие «Вопрос без риска» отключено.' }}</small></span>
            <input v-model="form.penalty" type="checkbox" role="switch" aria-label="Штраф за неверный ответ" aria-describedby="penalty-note" @change="!form.penalty && (form.riskFree = 0)">
          </label>
          <label class="rule-card toggle-row final-setting">
            <span>Автостарт аудио и видео<small id="autoplay-note">{{ form.autoplay ? 'Запись запускается при открытии вопроса.' : 'Ведущий запускает запись вручную.' }}</small></span>
            <input v-model="form.autoplay" type="checkbox" role="switch" aria-label="Автостарт аудио и видео" aria-describedby="autoplay-note">
          </label>
        </div>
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
          <p v-if="form.finalEnabled">{{ finalModes[game.finalMode ?? 'classic'] }}<template v-if="game.finalSource==='topics'"> · По темам</template><template v-else-if="game.fixedFinal"> · {{ game.fixedFinal }}</template></p>
          <p class="muted">{{ form.finalEnabled ? game.finalIssue || 'Режим и вопрос задаются в конструкторе пака.' : 'После последнего раунда откроются итоги игры.' }}</p>
        </section>
        <div v-if="!detailed" class="lobby-stage-actions">
          <button v-if="stage > 0" type="button" @click="showStage(stage - 1)">{{ stageBack[stage] }}</button>
          <button v-if="stage < stages.length - 1" type="button" class="stage-next" @click="showStage(stage + 1)">{{ stageNext[stage] }}</button>
        </div>
      </template>
      <template v-else-if="section === 'events'">
        <div class="event-summary">На всю игру <b>{{ countsValid ? eventTotal : '—' }} из {{ eventCapacity }} ячеек</b></div>
        <div class="event-meter" aria-hidden="true"><i v-for="(field,i) in eventFields" :key="field.key"
          :style="{background:eventColors[i],width:(100*form[field.key]/(eventCapacity||1))+'%'}"/></div>
        <div class="event-tiles">
          <div v-for="(field,i) in eventFields" :key="field.key" class="event-setting scale-setting" :style="{'--tint':eventColors[i]}"
            @focusin="activeEvent=i" @pointerenter="activeEvent=i" @pointerdown="activeEvent=i">
            <label :for="'count-'+field.key">{{ field.title }}</label>
            <input type="range" min="0" :max="available(field.key)" v-model.number="form[field.key]"
              :disabled="field.key==='riskFree' && !form.penalty" :aria-label="'Шкала · '+field.title">
            <input :id="'count-'+field.key" v-model.number="form[field.key]" type="number" inputmode="numeric" min="0"
              :aria-describedby="'hint-'+field.key" :disabled="field.key==='riskFree' && !form.penalty" :max="available(field.key)" required>
          </div>
        </div>
        <div v-if="!eventsValid" class="event-note" role="alert">
          <p>{{ countsValid ? 'Событий больше, чем свободных ячеек. Уменьшите количество.' : 'В каждом поле должно быть целое число от нуля.' }}</p>
        </div>
        <div v-else class="event-note" aria-live="polite">
          <p v-for="(field,i) in eventFields" v-show="activeEvent===i" :key="field.key" :id="'hint-'+field.key">{{ field.key==='riskFree' && !form.penalty ? 'Для вопроса без риска включите штраф в «Ход и правила».' : field.hint }}</p>
        </div>
      </template>
      <slot v-else/>
      <p v-if="!eventsValid && !detailed && section !== 'events'" class="muted">После замены доступно {{ eventCapacity }} ячеек для событий. Уменьшите их количество в разделе «Особые события».</p>
    </div>
    <div class="host-actions"><button type="button" @click="close">Отмена</button><button class="primary" :disabled="!warmupValid || !detailed && !eventsValid">{{ detailed ? 'Применить' : 'Сохранить' }}</button></div>
  </form>
</template>
<style scoped>
.menu-heading{display:flex;align-items:center;gap:10px}
.menu-heading h2{font-size:18px;margin:0;flex:1}
.menu-heading h2:focus{outline:none}
.menu-heading button{padding:6px;display:grid;place-items:center}
.menu-content{display:grid;gap:8px;margin:14px 0;min-width:0;overscroll-behavior:contain;scrollbar-gutter:stable}
.timer-tiles,.rule-tiles{display:grid;grid-template-columns:minmax(0,1fr);gap:6px}
.timer-setting{--tint:var(--lobby-accent-text)}
.timer-setting:has(input:disabled) label{color:var(--secondary)}
.timer-setting .segmented{grid-column:1/-1;margin-top:5px;padding:2px;background:var(--surface)}
.timer-setting button{flex:1;font-size:13px;padding:5px}
.rule-card{margin:0;min-width:0;background:var(--field);border:1px solid var(--line);border-radius:10px;padding:10px;font-size:14px;line-height:1.3;cursor:pointer}
.rule-card:hover,.rule-card:focus-within{border-color:var(--lobby-accent-border)}
.rule-card small{display:block;margin-top:4px;font-size:12px;font-weight:400}
.rule-card input{flex:none}
.first-turn{display:grid;gap:6px;color:var(--lobby-accent-text);font-weight:650}
.menu-content .first-turn select{width:100%;min-width:0;background-color:#25252d;border-color:#41414b;color:#f1f1f4;text-overflow:ellipsis;font-size:14px}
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
.menu-content input[type=number],.menu-content select{max-width:100%;margin:0}
.menu-form .host-actions{border-top:1px solid var(--line);padding-top:12px}
.event-summary{display:flex;justify-content:space-between;font-size:13px;color:var(--secondary)}
.event-summary b{color:var(--lobby-accent-text)}
.event-meter{display:flex;background:var(--line);overflow:hidden;border-radius:4px;height:5px}
.event-tiles{display:grid;grid-template-columns:minmax(0,1fr);gap:6px}
.scale-setting{
  display:grid;grid-template-columns:minmax(0,1fr) 54px;column-gap:10px;align-items:center;
  background:var(--field);border:1px solid var(--line);border-radius:10px;padding:6px 10px;min-width:0
}
.scale-setting:focus-within,.scale-setting:hover{border-color:var(--tint)}
.scale-setting label{color:var(--tint);font-weight:650;margin:0;font-size:13px;line-height:18px}
.scale-setting input[type=range]{width:100%;min-width:0;margin:0;display:block;height:20px;accent-color:var(--tint);padding:0;cursor:pointer}
.menu-content .scale-setting input[type=number]{grid-area:1/2/3/3;width:100%;height:36px;text-align:center;padding:3px;appearance:textfield}
.scale-setting input::-webkit-inner-spin-button{appearance:none}
.event-note[role=alert] p{color:#ffafaa}
.event-note p{font-size:12px;line-height:1.35;margin:0;color:var(--secondary)}
@media(max-width:440px){
 .menu-content:has(.menu-item,.timer-tiles,.rule-tiles,.event-tiles,.pack-preflight){gap:5px;margin:7px 0}
 .event-tiles,.timer-tiles,.rule-tiles{gap:4px}
 .timer-setting .segmented{margin-top:3px}
 .timer-setting button{padding:4px}
 .rule-card{padding:8px;font-size:13px}
 .scale-setting{padding:3px 7px;column-gap:10px}
 .scale-setting label{font-size:12px;line-height:16px}
 .menu-content .scale-setting input[type=number]{height:32px}
}
@media(prefers-reduced-motion:no-preference){
  .menu-content,.lobby-stage-panel{animation:settings-arrive .16s ease-out}
  @keyframes settings-arrive{from{opacity:.55}}
}
</style>
