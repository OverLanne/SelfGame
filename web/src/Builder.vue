<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { api, ApiError } from './api'
import { newId, type Difficulty, type DraftView, type Mode, type Topic } from './draft'

const stages = ['Раунды', 'Темы', 'Вопросы', 'Проверка']
const difficulties: Difficulty[] = ['easy', 'medium', 'hard']
const difficultyLabel = { easy: 'Лёгкие', medium: 'Средние', hard: 'Сложные' }

const library = ref<{id: string; title: string}[]>([])
const showLibrary = ref(false)
const archiveInput = ref<HTMLInputElement>()
const draft = ref<DraftView>()
const step = ref(0)
const error = ref('')
const saving = ref(false)
const round = ref(0)
const title = ref('')
const roundCount = ref(3)
const topicId = ref('')
const slotIndex = ref(0)
const prompt = ref('')
const answer = ref('')
const dirty = ref(false)
let timer: number | undefined
let queue: Promise<boolean> = Promise.resolve(true)

const path = computed(() => '/drafts/' + draft.value?.draftId)
const activeTopics = computed(() => draft.value?.draft.topics.filter(item =>
  draft.value?.draft.topicMode === 'sharedPool' || item.roundId !== null) ?? [])
const topics = computed(() => activeTopics.value.filter(item =>
  draft.value?.draft.topicMode === 'sharedPool' || item.roundId === draft.value?.draft.rounds[round.value]))
const minimumTopics = computed(() => draft.value?.draft.topicMode === 'sharedPool' ? draft.value.draft.rounds.length * 4 : 4)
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
    title.value = draft.value.draft.title
    roundCount.value = draft.value.draft.rounds.length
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
  if (!draft.value || saving.value) return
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
  if (await patch('setTopicMode', { mode })) round.value = 0
}

function updateTopic(event: Event, item?: Topic) {
  const input = event.target as HTMLInputElement
  if (!draft.value || (!item && !input.value.trim())) return
  void patch('upsertTopic', {
    topicId: item?.id ?? newId(),
    roundId: draft.value.draft.topicMode === 'perRound' ? draft.value.draft.rounds[round.value] : item?.roundId ?? null,
    name: input.value,
  })
}

function photoPath(id: string) {
  return '/api/v1' + path.value + '/assets/' + id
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
    if (file.size > 8 * 1024 * 1024) throw new Error('Size')
    const bitmap = await createImageBitmap(file)
    bitmap.close()
    const response = await fetch('/api/v1' + path.value + '/assets', { method: 'POST', body: file })
    if (!response.ok) throw new Error('Upload')
    const photo = await response.json()
    await patch('setPhoto', { questionId, answer: side === 'answer', photoId: photo.id })
  } catch { error.value = 'Выберите читаемое фото PNG, JPEG, GIF или WebP до 8 МиБ.' }
  finally { saving.value = false }
}

function removePhoto(side: 'prompt' | 'answer') {
  const questionId = current.value?.question?.id
  if (questionId) void patch('setPhoto', { questionId, answer: side === 'answer', photoId: null })
}

interface SaveHandle { createWritable(): Promise<{ write(blob: Blob): Promise<void>; close(): Promise<void>; abort(): Promise<void> }> }
const savePicker = (window as Window & { showSaveFilePicker?: (options: object) => Promise<SaveHandle> }).showSaveFilePicker

async function saveArchive() {
  if (!draft.value || saving.value) return
  error.value = ''
  try {
    // Request the path while the browser still has the original click.
    const handle = await savePicker?.call(window, {
      suggestedName: (title.value.trim() || 'pack') + '.zip',
      types: [{ description: 'Архив пака', accept: { 'application/zip': ['.zip'] } }],
    })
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
    const file = await response.blob()
    if (handle) {
      const writer = await handle.createWritable()
      try { await writer.write(file); await writer.close() }
      catch (failure) { await writer.abort().catch(() => {}); throw failure }
    } else {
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
    <nav class="steps" aria-label="Шаги конструктора">
      <button v-for="(label, index) in stages" :key="label" :class="{ current: index === step, done: index < step }"
        :aria-current="index === step ? 'step' : undefined"
        :disabled="saving || (index >= 2 && !draft.themesReady) || (index >= 1 && !title.trim())" @click="go(index)">
        {{ index < step ? '✓' : index + 1 }} {{ label }}
      </button>
    </nav>
    <div class="builder-head"><button aria-label="Назад" :disabled="saving" @click="step ? go(step - 1) : close()">←</button><h1>{{ stages[step] }}</h1><small aria-live="polite">{{ saving ? 'Сохраняем…' : dirty ? 'Есть правки' : 'Сохранено' }}</small><button :disabled="saving" @click="saveArchive">Сохранить архив…</button></div>
    <p v-if="error" role="alert" class="error">{{ error }}</p>
    <form v-if="step === 0" class="edit" @submit.prevent="go(1)">
      <label>Название пака<input v-model="title" required maxlength="120"></label>
      <div class="steps" aria-label="Число раундов">
        <button v-for="n in [3, 4, 5]" :key="n" type="button" :class="{ current: n === roundCount }" @click="roundCount = n">{{ n }} раунда</button>
      </div>
      <label>Число раундов<input v-model.number="roundCount" type="number" required min="1" max="20"></label>
      <button class="primary" :disabled="saving">Перейти к темам →</button>
    </form>
    <div v-else-if="step === 1" class="edit">
      <div class="steps">
        <button :disabled="saving" :class="{ current: draft.draft.topicMode === 'perRound' }" @click="setMode('perRound')">По раундам</button>
        <button :disabled="saving" :class="{ current: draft.draft.topicMode === 'sharedPool' }" @click="setMode('sharedPool')">Общий пул</button>
      </div>
      <div class="topic-layout">
        <nav v-if="draft.draft.topicMode === 'perRound'" class="rounds" aria-label="Раунды">
          <button v-for="(id, i) in draft.draft.rounds" :key="id" :disabled="saving" :class="{ current: i === round }" @click="round = i">Раунд {{ i + 1 }}</button>
        </nav>
        <div :key="round + draft.draft.topicMode" class="topic-grid" :class="{ pool: draft.draft.topicMode === 'sharedPool' }">
          <label v-for="i in Math.max(minimumTopics, topics.length)" :key="topics[i-1]?.id ?? i">
            Тема {{ i }}<input :value="topics[i-1]?.name ?? ''" :readonly="saving" maxlength="120" @change="updateTopic($event, topics[i-1])">
          </label>
          <button :disabled="saving" @click="patch('upsertTopic', { topicId: newId(), roundId: draft.draft.topicMode === 'perRound' ? draft.draft.rounds[round] : null, name: '' })">Добавить тему</button>
        </div>
      </div>
      <button class="primary" :disabled="saving" @click="go(2)">Перейти к вопросам →</button>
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
            <img v-if="current.question?.promptPhoto" :src="photoPath(current.question.promptPhoto)" alt="Фото вопроса">
            <label>Фото вопроса<input type="file" accept="image/png,image/jpeg,image/gif,image/webp" :disabled="saving" @change="attachPhoto($event,'prompt')"></label>
            <button v-if="current.question?.promptPhoto" :disabled="saving" @click="removePhoto('prompt')">Убрать фото вопроса</button>
          </div>
          <label>Ответ<textarea v-model="answer" maxlength="4000" @input="scheduleSave"></textarea></label>
          <div class="photo-edit">
            <img v-if="current.question?.answerPhoto" :src="photoPath(current.question.answerPhoto)" alt="Фото ответа">
            <label>Фото ответа<input type="file" accept="image/png,image/jpeg,image/gif,image/webp" :disabled="saving" @change="attachPhoto($event,'answer')"></label>
            <button v-if="current.question?.answerPhoto" :disabled="saving" @click="removePhoto('answer')">Убрать фото ответа</button>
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
