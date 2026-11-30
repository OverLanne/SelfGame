<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import MediaView from './MediaView.vue'
import { api, ApiError } from './api'
import { newId, type Difficulty, type DraftView, type Mode, type Topic } from './draft'

const stages = ['Раунды', 'Темы', 'Вопросы', 'Проверка']
const difficulties: Difficulty[] = ['easy', 'medium', 'hard']
const difficultyLabel = { easy: 'Лёгкие', medium: 'Средние', hard: 'Сложные' }

const library = ref<{id: string; title: string}[]>([])
const showLibrary = ref(false)
const archiveInput = ref<HTMLInputElement>()
const duration = ref<number>()
const fileTypes = 'image/png,image/jpeg,image/gif,image/webp,audio/wav,audio/mpeg,audio/ogg,video/mp4,video/webm,.wav,.mp3,.ogg,.mp4,.webm'
const draft = ref<DraftView>()
const step = ref(0)
const error = ref('')
const saving = ref(false)
const round = ref(0)
const title = ref('')
const roundCount = ref(3)
const customRounds = ref(false)
const topicId = ref('')
const slotIndex = ref(0)
const prompt = ref('')
const answer = ref('')
const dirty = ref(false)
let timer: number | undefined
let queue: Promise<boolean> = Promise.resolve(true)
let topicSave: Promise<boolean> = Promise.resolve(true)

const path = computed(() => '/drafts/' + draft.value?.draftId)
const activeTopics = computed(() => draft.value?.draft.topics.filter(item =>
  draft.value?.draft.topicMode === 'sharedPool' || item.roundId !== null) ?? [])
const topics = computed(() => activeTopics.value.filter(item =>
  draft.value?.draft.topicMode === 'sharedPool' || item.roundId === draft.value?.draft.rounds[round.value]))
const minimumTopics = computed(() => draft.value?.draft.topicMode === 'sharedPool' ? draft.value.draft.rounds.length * 4 : 4)
const topicSlots = computed(() => {
  const pooled = draft.value?.draft.topicMode === 'sharedPool'
  const ordered = new Map<number, Topic>()
  const unplaced: Topic[] = []
  for (const item of topics.value) {
    const slot = pooled ? item.poolSlot : item.roundSlot
    if (slot == null || ordered.has(slot)) unplaced.push(item)
    else ordered.set(slot, item)
  }
  let next = 0
  for (const item of unplaced) {
    while (ordered.has(next)) next++
    ordered.set(next, item)
  }
  const count = Math.max(minimumTopics.value, ...Array.from(ordered.keys(), slot => slot + 1))
  return Array.from({ length: count }, (_, slot) => ordered.get(slot))
})
const topic = computed(() => activeTopics.value.find(item => item.id === topicId.value))
const slots = computed(() => {
  if (!topic.value || !draft.value) return []
  const index = draft.value.draft.rounds.indexOf(topic.value.roundId ?? '')
  const quota = draft.value.draft.topicMode === 'sharedPool' ? draft.value.poolQuota : draft.value.roundQuotas[index]
  return difficulties.flatMap((difficulty, i) => {
    const existing = topic.value!.questions.filter(item => item.difficulty === difficulty)
    const positions = new Map(existing.filter(item => item.slot !== null).map(item => [item.slot!, item]))
    let next = 0
    for (const item of existing.filter(item => item.slot === null)) {
      while (positions.has(next)) next++
      positions.set(next, item)
    }
    const size = Math.max(quota[i], ...Array.from(positions.keys(), position => position + 1))
    return Array.from({ length: size }, (_, slot) => ({
      difficulty, slot, question: positions.get(slot),
    }))
  })
})
const current = computed(() => slots.value[slotIndex.value])
const percent = computed(() => draft.value ? Math.floor(100 * draft.value.progress.ready / draft.value.progress.required) : 0)

async function loadLibrary() {
  try { library.value = await api('/drafts') }
  catch { error.value = 'Не удалось открыть список паков.' }
}
onMounted(loadLibrary)
onBeforeUnmount(() => window.clearTimeout(timer))

async function open(id?: string, imported?: DraftView) {
  saving.value = true
  error.value = ''
  try {
    draft.value = imported ?? (id ? await api<DraftView>('/drafts/' + id) : await api<DraftView>('/drafts', {}))
    topicSave = Promise.resolve(true)
    title.value = draft.value.draft.title
    roundCount.value = draft.value.draft.rounds.length
    customRounds.value = ![3, 4, 5].includes(roundCount.value)
    round.value = 0
    step.value = 0
    if (draft.value.themesReady && draft.value.draft.cursor) {
      const owner = activeTopics.value.find(item => item.questions.some(q => q.id === draft.value?.draft.cursor))
      if (owner) {
        topicId.value = owner.id
        slotIndex.value = Math.max(0, slots.value.findIndex(slot => slot.question?.id === draft.value?.draft.cursor))
        loadFields()
        step.value = 2
      }
    }
  } catch { error.value = 'Не удалось открыть пак.' }
  finally { saving.value = false }
}

async function patch(type: string, payload: object) {
  if (!draft.value) return false
  saving.value = true
  error.value = ''
  try {
    draft.value = await api<DraftView>(path.value, {
      operationId: newId(), baseRevision: draft.value.revision, type, payload,
    }, 'PATCH')
    return true
  } catch (failure) {
    const code = failure instanceof ApiError ? failure.code : ''
    if (code === 'CONFIRMATION_REQUIRED') {
      if (window.confirm('Заполненные данные будут удалены. Продолжить?')) {
        return await patch(type, { ...payload, confirm: true })
      }
    } else if (code === 'REVISION_CONFLICT') {
      error.value = 'Пак изменён в другой вкладке. Скопируйте свой ввод и откройте актуальную версию пака.'
    } else {
      error.value = 'Сохранение не удалось. Повторите попытку.'
    }
    return false
  } finally { saving.value = false }
}

function loadFields() {
  prompt.value = current.value?.question?.prompt ?? ''
  answer.value = current.value?.question?.answer ?? ''
  dirty.value = false
  duration.value = undefined
}

function saveQuestion() {
  window.clearTimeout(timer)
  queue = queue.then(async () => {
    if (!dirty.value || !current.value || !topic.value) return true
    const savedPrompt = prompt.value
    const savedAnswer = answer.value
    const questionId = current.value.question?.id ?? newId()
    if (!await patch('upsertQuestion', {
      topicId: topic.value.id, questionId, difficulty: current.value.difficulty, slot: current.value.slot,
      prompt: savedPrompt, answer: savedAnswer,
    })) return false
    dirty.value = prompt.value !== savedPrompt || answer.value !== savedAnswer
    return true
  })
  return queue
}

function scheduleSave() {
  dirty.value = true
  window.clearTimeout(timer)
  timer = window.setTimeout(saveQuestion, 400)
}

async function go(target: number) {
  if (!draft.value || (saving.value && step.value !== 1)) return
  if (step.value === 1 && !await topicSave) return
  if (step.value === 0 && target > 0) {
    if (!title.value.trim() || !Number.isInteger(roundCount.value) || roundCount.value < 1 || roundCount.value > 20) {
      error.value = 'Введите название и количество раундов от 1 до 20.'
      return
    }
    if (roundCount.value !== draft.value.draft.rounds.length &&
        !await patch('setRounds', { count: roundCount.value })) return
    if (title.value.trim() !== draft.value.draft.title && !await patch('setInfo', { title: title.value })) return
    round.value = Math.min(round.value, roundCount.value - 1)
  }
  if (step.value === 2 && !await saveQuestion()) return
  if (target >= 2 && !draft.value.themesReady) {
    error.value = 'Заполните обязательные темы и проверьте, что названия не повторяются.'
    step.value = 1
    return
  }
  if (target === 2) {
    if (!topic.value) { topicId.value = activeTopics.value[0]?.id ?? ''; slotIndex.value = 0 }
    loadFields()
  }
  error.value = ''
  step.value = target
}

async function choose(topicKey: string, index: number) {
  if (!await saveQuestion()) return
  topicId.value = topicKey
  slotIndex.value = index
  loadFields()
  if (current.value?.question) await patch('setCursor', { questionId: current.value.question.id })
}

async function setMode(mode: Mode) {
  if (await topicSave && await patch('setTopicMode', { mode })) round.value = 0
}

async function chooseRound(index: number) {
  if (await topicSave) round.value = index
}

function updateTopic(event: Event, slot: number, item?: Topic) {
  const name = (event.target as HTMLInputElement).value
  if (!draft.value || (!item && !name.trim())) return
  const roundId = draft.value.draft.topicMode === 'perRound' ? draft.value.draft.rounds[round.value] : item?.roundId ?? null
  topicSave = topicSave.then(() => patch('upsertTopic', { topicId: item?.id ?? newId(), roundId, slot, name }))
}

async function addTopic() {
  if (!await topicSave || !draft.value || saving.value) return
  const roundId = draft.value.draft.topicMode === 'perRound' ? draft.value.draft.rounds[round.value] : null
  topicSave = patch('upsertTopic', { topicId: newId(), roundId, slot: topicSlots.value.length, name: '' })
}

async function removeTopic(item: Topic) {
  if (!await topicSave || saving.value) return
  topicSave = patch('removeTopic', { topicId: item.id })
}

function photoPath(id: string) {
  return '/api/v1' + path.value + '/assets/' + id
}

async function readMedia(file: File) {
  if (file.type.startsWith('image/') || /\.(png|jpe?g|gif|webp)$/i.test(file.name)) {
    if (file.size > 8 * 1024 * 1024) throw new Error('Image size')
    const bitmap = await createImageBitmap(file)
    bitmap.close()
    return
  }
  if (file.size > 250 * 1024 * 1024) throw new Error('Media size')
  const element = document.createElement('video')
  const source = URL.createObjectURL(file)
  try {
    await new Promise<void>((resolve, reject) => {
      const timer = window.setTimeout(reject, 8000)
      element.onloadedmetadata = () => {
        window.clearTimeout(timer)
        if (Number.isFinite(element.duration) && element.duration > 0) resolve()
        else reject()
      }
      element.onerror = () => { window.clearTimeout(timer); reject() }
      element.preload = 'metadata'
      element.src = source
    })
  } finally { element.removeAttribute('src'); element.load(); URL.revokeObjectURL(source) }
}

function changeCutoff(event: Event) {
  const raw = (event.target as HTMLInputElement).value
  const cutoffMs = raw === '' ? null : Math.round(Number(raw) * 1000)
  const questionId = current.value?.question?.id
  if (!questionId) return
  if (cutoffMs !== null && (cutoffMs <= 0 || (duration.value && cutoffMs > duration.value * 1000))) {
    error.value = 'Укажите время остановки в пределах записи.'
    return
  }
  void patch('setCutoff', { questionId, cutoffMs })
}

async function attachPhoto(event: Event, side: 'prompt' | 'answer') {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file || !current.value || !topic.value || saving.value) return
  if (!await saveQuestion()) return
  if (!current.value.question) {
    if (!await patch('upsertQuestion', { topicId: topic.value.id, questionId: newId(),
      difficulty: current.value.difficulty, slot: current.value.slot })) return
  }
  const questionId = current.value.question?.id
  if (!questionId) return
  saving.value = true
  error.value = ''
  try {
    await readMedia(file)
    const response = await fetch('/api/v1' + path.value + '/assets', { method: 'POST', body: file })
    if (!response.ok) throw new Error('Upload')
    const photo = await response.json()
    await patch('setPhoto', { questionId, answer: side === 'answer', photoId: photo.id })
  } catch { error.value = 'Выберите читаемое изображение, аудио или видео. Пределы: фото — 8 МиБ, запись — 250 МиБ.' }
  finally { saving.value = false }
}

function removePhoto(side: 'prompt' | 'answer') {
  const questionId = current.value?.question?.id
  if (questionId) void patch('setPhoto', { questionId, answer: side === 'answer', photoId: null })
}

interface SaveHandle { createWritable(): Promise<WritableStream<Uint8Array<ArrayBuffer>>> }
const savePicker = (window as Window & { showSaveFilePicker?: (options: object) => Promise<SaveHandle> }).showSaveFilePicker

async function saveArchive() {
  if (!draft.value || (saving.value && step.value !== 1)) return
  error.value = ''
  try {
    // Request the path while the browser still has the original click.
    const handle = await savePicker?.call(window, {
      suggestedName: (title.value.trim() || 'pack') + '.zip',
      types: [{ description: 'Архив пака', accept: { 'application/zip': ['.zip'] } }],
    })
    if (step.value === 1 && !await topicSave) return
    if (!await saveQuestion()) return
    if (step.value === 0 && title.value.trim() !== draft.value.draft.title &&
        !await patch('setInfo', { title: title.value })) return
    if (step.value === 0 && roundCount.value !== draft.value.draft.rounds.length &&
        !await patch('setRounds', { count: roundCount.value })) return
    saving.value = true
    const response = await fetch('/api/v1' + path.value + '/exports', {
      method: 'POST', headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ revision: draft.value.revision }),
    })
    if (!response.ok) throw new Error('Export')
    if (handle && response.body) {
      const writer = await handle.createWritable()
      await response.body.pipeTo(writer)
    } else {
      const file = await response.blob()
      const link = document.createElement('a')
      link.href = URL.createObjectURL(file)
      link.download = (title.value.trim() || 'pack') + '.zip'
      link.click()
      window.setTimeout(() => URL.revokeObjectURL(link.href), 1000)
    }
  } catch (failure) {
    if (!(failure instanceof DOMException && failure.name === 'AbortError')) error.value = 'Не удалось сохранить архив.'
  } finally { saving.value = false }
}

async function importArchive(event: Event) {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file) return
  saving.value = true
  error.value = ''
  try {
    const response = await fetch('/api/v1/drafts/import', { method: 'POST', body: file })
    if (response.status !== 201) throw new Error('Import')
    await open(undefined, await response.json() as DraftView)
  } catch { error.value = 'Не удалось открыть архив. Выберите ZIP пака из конструктора.' }
  finally { saving.value = false }
}

async function close() {
  if (step.value === 2 && !await saveQuestion()) return
  draft.value = undefined
  await loadLibrary()
}
</script>

<template>
  <section v-if="!draft" class="panel builder">
    <h1>Конструктор</h1>
    <div class="routes">
      <button :disabled="saving" @click="open()"><strong>Создать новый пак</strong><span>Раунды, темы и вопросы</span></button>
      <button @click="showLibrary = !showLibrary"><strong>Редактировать существующий</strong><span>Сохранённые паки</span></button>
    </div>
    <input ref="archiveInput" type="file" accept=".zip,application/zip" hidden @change="importArchive">
    <button v-if="showLibrary" class="primary" :disabled="saving" @click="archiveInput?.click()">Открыть ZIP…</button>
    <ul v-if="showLibrary" class="library">
      <li v-for="item in library" :key="item.id"><button :disabled="saving" @click="open(item.id)">{{ item.title || 'Без названия' }}</button></li>
      <li v-if="!library.length">Сохранённых паков пока нет.</li>
    </ul>
    <p v-if="error" role="alert" class="error">{{ error }}</p>
  </section>
  <section v-else class="panel builder">
    <nav class="steps wizard-steps" aria-label="Шаги конструктора">
      <button v-for="(label, index) in stages" :key="label" :class="{ current: index === step, done: index < step }"
        :aria-current="index === step ? 'step' : undefined"
        :disabled="(saving && step !== 1) || (index >= 2 && step !== 1 && !draft.themesReady) || (index >= 1 && !title.trim())" @click="go(index)">
        {{ index < step ? '✓' : index + 1 }} {{ label }}
      </button>
    </nav>
    <div class="builder-head"><button aria-label="Назад" :disabled="saving && step !== 1" @click="step ? go(step - 1) : close()">←</button><h1>{{ stages[step] }}</h1><small aria-live="polite">{{ saving ? 'Сохраняем…' : dirty ? 'Есть правки' : 'Сохранено' }}</small><button type="button" :disabled="saving && step !== 1" title="Сохранить архив…" aria-label="Сохранить архив…" @click="saveArchive">
      <svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><path d="M12 3v12m-5-5 5 5 5-5M5 16v4h14v-4"/></svg>
    </button></div>
    <p v-if="error" role="alert" class="error">{{ error }}</p>
    <form v-if="step === 0" class="edit" @submit.prevent="go(1)">
      <label>Название пака<input v-model="title" required maxlength="120"></label>
      <div class="round-options" aria-label="Число раундов">
        <button v-for="n in [3, 4, 5]" :key="n" type="button" :class="{ current: !customRounds && n === roundCount }"
          :aria-pressed="!customRounds && n === roundCount" @click="roundCount = n; customRounds = false">
          <strong>{{ n }} раунд{{ n === 5 ? 'ов' : 'а' }}</strong><small>{{ n * 4 }} тем · {{ n * 20 }} вопросов</small>
        </button>
        <button type="button" :class="{ current: customRounds }" :aria-pressed="customRounds" @click="customRounds = true">
          <strong>Своё число</strong><small>От 1 до 20 раундов</small>
        </button>
      </div>
      <label v-show="customRounds">Число раундов<input v-model.number="roundCount" type="number" required min="1" max="20"></label>
      <button class="primary next-rounds" :disabled="saving">Перейти к темам →</button>
    </form>
    <div v-else-if="step === 1" class="edit">
      <div class="steps">
        <button :class="{ current: draft.draft.topicMode === 'perRound' }" @click="setMode('perRound')">По раундам</button>
        <button :class="{ current: draft.draft.topicMode === 'sharedPool' }" @click="setMode('sharedPool')">Общий пул</button>
      </div>
      <div class="topic-layout">
        <nav v-if="draft.draft.topicMode === 'perRound'" class="rounds" aria-label="Раунды">
          <button v-for="(id, i) in draft.draft.rounds" :key="id"  :class="{ current: i === round }" @click="chooseRound(i)">Раунд {{ i + 1 }}</button>
        </nav>
        <div :key="round + draft.draft.topicMode" class="topic-grid" :class="{ pool: draft.draft.topicMode === 'sharedPool' }">
          <div v-for="(item, slot) in topicSlots" :key="slot" class="topic-slot">
            <label>Тема {{ slot + 1 }}<input :value="item?.name ?? ''" maxlength="120" @change="updateTopic($event, slot, item)"></label>
            <button v-if="item" type="button" :aria-label="'Удалить тему ' + (slot + 1)" title="Удалить тему" @click="removeTopic(item)">×</button>
          </div>
          <button @click="addTopic">Добавить тему</button>
        </div>
      </div>
      <button class="primary" @click="go(2)">Перейти к вопросам →</button>
    </div>
    <div v-else-if="step === 2" class="edit">
      <label>Тема<select :value="topicId" :disabled="saving" @change="choose(($event.target as HTMLSelectElement).value, 0)">
        <option v-for="item in activeTopics" :key="item.id" :value="item.id">{{ item.name }}</option>
      </select></label>
      <div v-if="current" class="question-layout">
        <div>
          <div v-for="difficulty in difficulties" :key="difficulty" class="difficulty">
            <small>{{ difficultyLabel[difficulty] }}</small>
            <div class="steps">
              <template v-for="(slot, i) in slots" :key="i">
                <button v-if="slot.difficulty === difficulty" :disabled="saving" :class="{ current: slotIndex === i, done: slot.question?.prompt && slot.question?.answer }" @click="choose(topicId, i)">{{ i + 1 }}</button>
              </template>
            </div>
          </div>
        </div>
        <div>
          <label>Вопрос<textarea v-model="prompt" maxlength="4000" @input="scheduleSave"></textarea></label>
          <div class="photo-edit">
            <MediaView v-if="current.question?.promptPhoto" :src="photoPath(current.question.promptPhoto)" :mime="current.question.promptMime" label="Медиа вопроса" @duration="duration = $event" />
            <label v-if="current.question?.promptMime && !current.question.promptMime.startsWith('image/')">
              Остановить на (секунды)<input type="number" :value="current.question.cutoffMs ? current.question.cutoffMs / 1000 : ''" min="0.001" :max="duration" step="0.001" @change="changeCutoff">
            </label>
            <label>Медиа вопроса<input type="file" :accept="fileTypes" :disabled="saving" @change="attachPhoto($event,'prompt')"></label>
            <button v-if="current.question?.promptPhoto" :disabled="saving" @click="removePhoto('prompt')">Убрать вложение вопроса</button>
          </div>
          <label>Ответ<textarea v-model="answer" maxlength="4000" @input="scheduleSave"></textarea></label>
          <div class="photo-edit">
            <MediaView v-if="current.question?.answerPhoto" :src="photoPath(current.question.answerPhoto)" :mime="current.question.answerMime" label="Медиа ответа" />
            <label>Медиа ответа<input type="file" :accept="fileTypes" :disabled="saving" @change="attachPhoto($event,'answer')"></label>
            <button v-if="current.question?.answerPhoto" :disabled="saving" @click="removePhoto('answer')">Убрать вложение ответа</button>
          </div>
          <button class="primary" :disabled="saving || slotIndex + 1 >= slots.length" @click="choose(topicId, slotIndex + 1)">Следующий вопрос →</button>
          <button v-if="dirty && error" :disabled="saving" @click="saveQuestion()">Повторить сохранение</button>
        </div>
      </div>
    </div>
    <div v-else class="edit">
      <h2>{{ draft.ready ? 'Пак заполнен' : 'Требуют внимания' }}</h2>
      <p>{{ draft.progress.ready }} из {{ draft.progress.required }} обязательных карточек заполнено</p>
      <ul class="library">
        <li v-for="item in activeTopics" :key="item.id">
          <button :disabled="saving" @click="topicId = item.id; slotIndex = 0; go(2)">
            {{ item.name }} · {{ item.questions.filter(q => q.prompt && q.answer).length }} карточек
          </button>
        </li>
      </ul>
    </div>
    <footer v-if="step > 0" class="fill"><span>Заполнение пака</span><progress :value="percent" max="100"></progress><strong>{{ percent }}%</strong></footer>
  </section>
</template>
