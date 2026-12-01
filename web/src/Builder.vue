<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import MediaView from './MediaView.vue'
import UiDialog from './UiDialog.vue'
import UiIcon from './UiIcon.vue'
import { api, ApiError } from './api'
import { newId, type Difficulty, type DraftView, type Mode, type Question, type Topic } from './draft'

const stages = ['Раунды', 'Темы', 'Вопросы', 'Проверка и экспорт']
const difficulties: Difficulty[] = ['easy', 'medium', 'hard']
const difficultyLabel = { easy: 'Лёгкие', medium: 'Средние', hard: 'Сложные' }

const library = ref<{id: string; title: string; rounds?: number; progress?: { ready: number; required: number }}[]>([])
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
function slotsFor(item: Topic) {
  if (!draft.value) return []
  const index = draft.value.draft.rounds.indexOf(item.roundId ?? '')
  const quota = draft.value.draft.topicMode === 'sharedPool' ? draft.value.poolQuota : draft.value.roundQuotas[index]
  return difficulties.flatMap((difficulty, i) => {
    const existing = item.questions.filter(question => question.difficulty === difficulty)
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
}
const slots = computed(() => topic.value ? slotsFor(topic.value) : [])
const current = computed(() => slots.value[slotIndex.value])
const percent = computed(() => draft.value ? Math.floor(100 * draft.value.progress.ready / draft.value.progress.required) : 0)

const pooled = computed(() => draft.value?.draft.topicMode === 'sharedPool')
const currentRound = computed(() => Math.max(0, draft.value?.draft.rounds.indexOf(topic.value?.roundId ?? '') ?? 0))
const selection = ref<'round' | 'topic' | null>(null)
const difficultyFocus = ref<HTMLElement>()
const matrix = ref(false)
const matrixRound = ref(0)
const returnToReview = ref(false)
const recent = ref<string[]>([])
try { recent.value = JSON.parse(localStorage.getItem('selfgame:recent-drafts') ?? '[]') as string[] } catch {}
const visibleLibrary = computed(() => showLibrary.value ? library.value : recent.value.flatMap(id => library.value.filter(item => item.id === id)))
function storeRecent(ids: string[]) {
  recent.value = ids
  try { localStorage.setItem('selfgame:recent-drafts', JSON.stringify(ids)) } catch {}
}
function rememberDraft(id: string) { storeRecent([id, ...recent.value.filter(key => key !== id)].slice(0, 8)) }
function clearRecent() { storeRecent([]) }
const confirmation = ref<{title: string; message: string; settle: (accepted: boolean) => void}>()
function askConfirmation(title: string, message: string) {
  return new Promise<boolean>(settle => { confirmation.value = { title, message, settle } })
}
function resolveConfirmation(accepted: boolean) {
  const current = confirmation.value
  confirmation.value = undefined
  current?.settle(accepted)
}

function complete(question?: Question) { return !!question?.prompt.trim() && !!question.answer.trim() }
function roundTopics(id: string) { return activeTopics.value.filter(item => item.roundId === id) }
function topicComplete(item: Topic) { return slotsFor(item).every(slot => complete(slot.question)) }
const matrixTopics = computed(() => pooled.value ? activeTopics.value : roundTopics(draft.value?.draft.rounds[matrixRound.value] ?? ''))
const issues = computed(() => activeTopics.value.flatMap(item => slotsFor(item).flatMap((slot, index) =>
  complete(slot.question) ? [] : [{ id: item.id, name: item.name, index, slot }])))
const builderTitle = computed(() => {
  if (step.value === 0) return 'Настройте раунды'
  if (step.value === 1) return 'Темы'
  if (step.value === 3) return matrix.value ? 'Полная матрица' : 'Проверка и экспорт'
  if (selection.value === 'round') return 'Выберите раунд'
  return selection.value === 'topic' ? 'Выберите тему' : 'Карточка вопроса'
})
function resetNavigation() { matrix.value = false; matrixRound.value = 0; selection.value = null; returnToReview.value = false }
function navigateStep(index: number) { selection.value = null; returnToReview.value = false; void go(index) }
function back() {
  if (selection.value) { selection.value = null; return }
  if (step.value === 2 && returnToReview.value) { void go(3); return }
  if (step.value === 3 && matrix.value) { matrix.value = false; return }
  if (step.value) void go(step.value - 1)
  else void close()
}
async function reviewQuestion(id: string, index: number) {
  await choose(id, index)
  returnToReview.value = true
  step.value = 2
}
async function openSelection(kind: 'round' | 'topic') {
  if (!await saveQuestion()) return
  round.value = currentRound.value
  selection.value = kind
}
async function selectTopic(id: string) { await choose(id, 0); selection.value = null }
async function nextTopics() {
  if (!pooled.value && draft.value && round.value + 1 < draft.value.draft.rounds.length) await chooseRound(round.value + 1)
  else await go(2)
}

const separators = [
  { label: 'Новая строка', pattern: /[\r\n]+/g }, { label: 'Табуляция', pattern: /\t+/g },
  { label: 'Запятая', pattern: /,+/g }, { label: 'Точка', pattern: /\.+/g },
  { label: 'Точка с запятой', pattern: /;+/g }, { label: 'Вертикальная черта', pattern: /\|+/g },
  { label: 'Маркеры списка', pattern: /[•●▪]+/g }, { label: 'Косая черта', pattern: /\/+/g },
  { label: 'Двоеточие', pattern: /:+/g }, { label: 'Тире', pattern: /[—–]+/g },
]
const selectedSeparators = ref(separators.slice(0, 7).map(item => item.label))
const pasteOpen = ref(false)
const pasteText = ref('')
const pastedTopics = computed(() => {
  const names = new Set(topics.value.map(item => item.name.trim().toLocaleLowerCase('ru')))
  const text = separators.filter(item => selectedSeparators.value.includes(item.label))
    .reduce((source, item) => source.replace(item.pattern, '\0'), pasteText.value)
  return text.split('\0').map(name => name.trim()).filter(name => {
    const key = name.toLocaleLowerCase('ru')
    if (!key || name.length > 120 || names.has(key)) return false
    names.add(key)
    return true
  })
})
async function insertTopics() {
  if (!await topicSave) return
  const free = topicSlots.value.flatMap((item, index) => item?.name.trim() ? [] : [index])
  let next = topicSlots.value.length
  for (const name of pastedTopics.value) {
    const slot = free.shift() ?? next++
    const item = topicSlots.value[slot]
    if (!await patch('upsertTopic', { topicId: item?.id ?? newId(), roundId: item?.roundId ?? null, slot, name })) return
  }
  pasteText.value = ''
  pasteOpen.value = false
}

const mediaSide = ref<'prompt' | 'answer' | null>(null)
const previewOpen = ref(false)
const previewSide = ref<'prompt' | 'answer'>('prompt')
const mediaPosition = ref(0)
const cutoff = ref<number>()
const conflict = ref(false)
const compared = ref<DraftView>()
const autosaveFailed = ref(false)
const exportOpen = ref(false)
const exportName = ref('')
const promptMime = computed(() => current.value?.question?.promptMime)
const canReusePrompt = computed(() => !!current.value?.question?.promptPhoto && !!promptMime.value && !promptMime.value.startsWith('image/'))
const previewMedia = computed(() => {
  const q = current.value?.question
  const id = previewSide.value === 'prompt' ? q?.promptPhoto : q?.answerPhoto
  const mime = previewSide.value === 'prompt' ? q?.promptMime : q?.answerMime
  return id ? { id, mime } : null
})
const otherVersion = computed(() => compared.value?.draft.topics.find(item => item.id === topicId.value)?.questions.find(question => question.id === current.value?.question?.id))
async function compareVersions() {
  try { compared.value = await api<DraftView>(path.value) }
  catch { error.value = 'Не удалось загрузить другую версию.' }
}
function useServerVersion() {
  if (!compared.value) return
  draft.value = compared.value
  loadFields()
  conflict.value = false
  compared.value = undefined
  error.value = ''
}

const mediaInput = ref<HTMLInputElement>()
const mediaAccept = ref(fileTypes)
const mediaKinds = [
  { label: 'Фото', accept: 'image/png,image/jpeg,image/gif,image/webp' },
  { label: 'Видео', accept: 'video/mp4,video/webm,.mp4,.webm' },
  { label: 'Аудио', accept: 'audio/wav,audio/mpeg,audio/ogg,.wav,.mp3,.ogg' },
]
const selectedMedia = computed(() => {
  const q = current.value?.question
  const id = mediaSide.value === 'prompt' ? q?.promptPhoto : q?.answerPhoto
  const mime = mediaSide.value === 'prompt' ? q?.promptMime : q?.answerMime
  return id ? { id, mime } : null
})
const mediaTitle = computed(() => {
  if (!selectedMedia.value && !canReusePrompt.value) return 'Прикрепить медиа'
  const mime = selectedMedia.value?.mime ?? promptMime.value
  const kind = mime?.startsWith('video/') ? 'Видео' : mime?.startsWith('audio/') ? 'Аудио' : 'Фото'
  return kind + (mediaSide.value === 'prompt' ? ' вопроса' : ' ответа')
})
function openPreview() { previewSide.value = 'prompt'; previewOpen.value = true }
async function reusePrompt() {
  const q = current.value?.question
  if (q?.promptPhoto) await patch('setPhoto', { questionId: q.id, answer: true, photoId: q.promptPhoto })
}
async function saveMedia() {
  if (mediaSide.value === 'prompt' && current.value?.question && promptMime.value && !promptMime.value.startsWith('image/')) {
    const ms = cutoff.value && Number.isFinite(cutoff.value) ? Math.round(cutoff.value * 1000) : null
    if (ms !== (current.value.question.cutoffMs ?? null) && !await patch('setCutoff', { questionId: current.value.question.id, cutoffMs: ms })) return
  }
  mediaSide.value = null
}
function openMedia(side: 'prompt' | 'answer') {
  duration.value = undefined
  mediaPosition.value = 0
  cutoff.value = current.value?.question?.cutoffMs ? current.value.question.cutoffMs / 1000 : undefined
  mediaSide.value = side
}
function pickMedia(accept: string) {
  mediaAccept.value = accept
  if (!mediaInput.value) return
  mediaInput.value.accept = accept
  mediaInput.value.click()
}
function attachSelectedMedia(event: Event) { if (mediaSide.value) void attachPhoto(event, mediaSide.value) }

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
    resetNavigation()
    rememberDraft(draft.value.draftId)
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
      if (await askConfirmation(type === 'setRounds' ? 'Сократить число раундов?' : 'Удалить тему?',
        type === 'setRounds' ? 'Темы и вопросы убранных раундов будут удалены из пака.' : 'Тема и её карточки будут удалены из пака.')) {
        return await patch(type, { ...payload, confirm: true })
      }
    } else if (code === 'REVISION_CONFLICT') {
      compared.value = undefined
      conflict.value = true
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
    })) { if (!conflict.value) autosaveFailed.value = true; return false }
    autosaveFailed.value = false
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

function saveArchive() {
  if (!draft.value || (saving.value && step.value !== 1)) return
  exportName.value = (title.value.trim() || 'pack') + '.zip'
  exportOpen.value = true
}
async function writeArchive() {
  if (!draft.value || (saving.value && step.value !== 1)) return
  error.value = ''
  exportOpen.value = false
  const filename = exportName.value.trim() || 'pack.zip'
  try {
    // Request the path while the browser still has the original click.
    const handle = await savePicker?.call(window, {
      suggestedName: filename,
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
      link.download = filename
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
  <section v-if="!draft" class="builder workspace">
    <h1>Конструктор паков</h1>
    <div class="routes">
      <button class="route-create" :disabled="saving" @click="open()"><UiIcon name="plus"/><strong>Создать пак</strong><span>Настроить раунды, темы и вопросы　→</span></button>
      <button :disabled="saving" @click="archiveInput?.click()"><UiIcon name="upload"/><strong>Открыть ZIP</strong><span>Продолжить работу с архивом　→</span></button>
    </div>
    <input ref="archiveInput" type="file" accept=".zip,application/zip" hidden @change="importArchive">
    <div class="section-heading"><h2>{{ showLibrary ? 'Все сохранённые паки' : 'Недавние черновики' }}</h2><button v-if="!showLibrary && visibleLibrary.length" @click="clearRecent">Очистить список</button></div>
    <ul class="draft-library">
      <li v-for="item in visibleLibrary" :key="item.id"><strong>{{ item.title || 'Без названия' }}</strong><small v-if="item.rounds">Раундов · {{ item.rounds }}</small><div v-if="item.progress" class="draft-mini"><small>{{ item.progress.ready }} из {{ item.progress.required }}</small><progress :value="item.progress.ready" :max="item.progress.required"></progress></div><button :disabled="saving" @click="open(item.id)">Открыть ↗</button></li>
    </ul>
    <p v-if="!visibleLibrary.length" class="muted">Черновиков пока нет.</p>
    <button class="library-link" @click="showLibrary = !showLibrary">{{ showLibrary ? '← Недавние черновики' : 'Все сохранённые паки →' }}</button>
    <p v-if="error" role="alert" class="error">{{ error }}</p>
  </section>
  <section v-else class="builder workspace">
    <nav class="steps wizard-steps" aria-label="Шаги конструктора">
      <button v-for="(label, index) in stages" :key="label" :class="{ current: index === step, done: index < step }"
        :aria-current="index === step ? 'step' : undefined"
        :disabled="(saving && step !== 1) || (index >= 2 && !draft.themesReady) || (index >= 1 && !title.trim())" @click="navigateStep(index)">
        <span class="step-number">{{ index < step ? '✓' : index + 1 }}</span>{{ label }}
      </button>
    </nav>
    <div class="builder-head">
      <button class="icon-button" aria-label="Назад" :disabled="saving && step !== 1" @click="back"><UiIcon name="back"/></button>
      <h1>{{ builderTitle }}</h1>
      <div v-if="step === 1" class="segmented topic-mode">
        <button :aria-pressed="draft.draft.topicMode === 'perRound'" @click="setMode('perRound')">По раундам</button>
        <button :aria-pressed="draft.draft.topicMode === 'sharedPool'" @click="setMode('sharedPool')">Общий пул</button>
      </div>
      <button class="icon-button archive-button" type="button" :disabled="saving && step !== 1" title="Сохранить архив…" aria-label="Сохранить архив…" @click="saveArchive"><UiIcon name="download"/></button>
    </div>
    <p v-if="error" role="alert" class="error">{{ error }}</p>
    <form v-if="step === 0" class="edit" @submit.prevent="go(1)">
      <label>Название пака<input v-model="title" required maxlength="120" placeholder="Вечер викторин"></label>
      <div><label>Количество раундов</label><div class="round-options" aria-label="Количество раундов">
        <button v-for="n in [3, 4, 5]" :key="n" type="button" :class="{ current: !customRounds && n === roundCount }"
          :aria-pressed="!customRounds && n === roundCount" @click="roundCount = n; customRounds = false">
          <strong>{{ n }}</strong><small>{{ n * 4 }} тем · {{ n * 20 }} вопросов</small>
        </button>
        <button type="button" :class="{ current: customRounds }" :aria-pressed="customRounds" @click="customRounds = true">
          <strong>Своё</strong><small>От 1 до 20 раундов</small>
        </button>
      </div></div>
      <label v-if="customRounds">Число раундов<input v-model.number="roundCount" type="number" required min="1" max="20"></label>
      <button class="primary next-rounds" :disabled="saving">Перейти к темам →</button>
    </form>
    <div v-else-if="step === 1" class="edit">
      <p class="muted">{{ pooled ? 'Введите ' + minimumTopics + ' уникальных названий. Каждый раунд получит по 4 темы без повторов.' : 'Введите по четыре темы для каждого раунда.' }}</p>
      <div class="topic-layout">
        <nav v-if="!pooled" class="rounds" aria-label="Раунды">
          <button v-for="(id, i) in draft.draft.rounds" :key="id" :class="{ current: i === round }" @click="chooseRound(i)">Раунд {{ i + 1 }} <small>{{ Math.min(4, roundTopics(id).filter(t => t.name.trim()).length) }}/4</small></button>
        </nav>
        <section class="builder-panel topic-panel" :key="round + draft.draft.topicMode">
          <div class="section-heading"><h2>{{ pooled ? 'Общий пул · ' + topics.filter(t => t.name.trim()).length + ' из ' + minimumTopics : 'Раунд ' + (round + 1) }}</h2><button v-if="pooled" @click="pasteOpen = true">Вставить список…</button></div>
          <div class="topic-grid" :class="{ pool: pooled }">
            <div v-for="(item, slot) in topicSlots" :key="slot" class="topic-slot">
              <label>Тема {{ slot + 1 }}<input :value="item?.name ?? ''" maxlength="120" @change="updateTopic($event, slot, item)"></label>
              <button v-if="item" type="button" :aria-label="'Удалить тему ' + (slot + 1)" title="Удалить тему" @click="removeTopic(item)">×</button>
            </div>
            <button class="add-topic" @click="addTopic">{{ pooled ? '+ Добавить ещё тему' : '+ Запасная тема' }}</button>
          </div>
        </section>
      </div>
      <button class="primary next-rounds" :disabled="pooled && !draft.themesReady" @click="nextTopics">{{ !pooled && round + 1 < draft.draft.rounds.length ? 'Раунд ' + (round + 2) : 'Перейти к вопросам' }} →</button>
    </div>
    <div v-else-if="step === 2" class="edit">
      <template v-if="selection">
        <div v-if="selection === 'round'" class="selection-grid">
          <button v-for="(id, index) in draft.draft.rounds" :key="id" @click="round = index; selection = 'topic'">Раунд {{ index + 1 }} <small>{{ roundTopics(id).length }} тем</small></button>
        </div>
        <div v-else class="selection-grid">
          <button v-for="item in topics" :key="item.id" @click="selectTopic(item.id)">{{ item.name }} <small>{{ item.questions.filter(complete).length }} готово</small></button>
        </div>
      </template>
      <template v-else-if="current">
        <div class="question-path">
          <template v-if="!pooled"><button @click="openSelection('round')">Раунд {{ currentRound + 1 }}</button><span>/</span></template>
          <button @click="openSelection('topic')">{{ topic?.name }}</button><span>/</span><button @click="difficultyFocus?.focus()">{{ difficultyLabel[current.difficulty] }}</button>
          <small>Карточка {{ slotIndex + 1 }} из {{ slots.length }}</small>
        </div>
        <div class="question-layout">
          <aside ref="difficultyFocus" tabindex="-1" class="builder-panel">
            <h2>{{ topic?.name }} · {{ slots.filter(slot => complete(slot.question)).length }} / {{ slots.length }}</h2>
            <div v-for="difficulty in difficulties" :key="difficulty" class="difficulty">
              <small>{{ difficultyLabel[difficulty] }}</small>
              <div class="steps">
                <template v-for="(slot, i) in slots" :key="i">
                  <button v-if="slot.difficulty === difficulty" :disabled="saving" :class="{ current: slotIndex === i, done: complete(slot.question) }"
                    @click="choose(topicId, i)">{{ complete(slot.question) ? '✓ ' : '' }}{{ i + 1 }}</button>
                </template>
              </div>
            </div>
          </aside>
          <section class="builder-panel question-editor">
            <label>Вопрос<textarea v-model="prompt" maxlength="4000" @input="scheduleSave"></textarea></label>
            <div class="attachment-line"><button @click="openMedia('prompt')">+ {{ current.question?.promptPhoto ? 'Настроить медиа' : 'Прикрепить медиа' }}</button></div>
            <label>Ответ<textarea v-model="answer" maxlength="4000" @input="scheduleSave"></textarea></label>
            <div class="attachment-line"><button @click="openMedia('answer')">+ {{ current.question?.answerPhoto ? 'Настроить медиа' : 'Прикрепить медиа' }}</button></div>
          </section>
        </div>
        <div class="editor-actions">
          <small aria-live="polite">{{ saving ? 'Сохраняем…' : dirty ? 'Есть правки' : '✓ Сохранено' }}</small>
          <button v-if="returnToReview" class="icon-button" aria-label="Предпросмотр карточки" title="Предпросмотр карточки" @click="openPreview"><UiIcon name="eye"/></button>
          <button v-if="returnToReview" @click="go(3)">Вернуться к {{ matrix ? 'матрице' : 'проверке' }}</button>
          <button v-if="dirty && error" :disabled="saving" @click="saveQuestion()">Повторить сохранение</button>
          <button :disabled="saving || slotIndex === 0" @click="choose(topicId, slotIndex - 1)">← Предыдущая</button>
          <button class="primary" :disabled="saving" @click="slotIndex + 1 < slots.length ? choose(topicId, slotIndex + 1) : go(3)">{{ slotIndex + 1 < slots.length ? 'Следующая →' : 'Проверка →' }}</button>
        </div>
      </template>
    </div>
    <div v-else class="edit">
      <template v-if="matrix">
        <div class="topic-layout">
          <nav v-if="!pooled" class="rounds" aria-label="Раунды матрицы">
            <button v-for="(id, index) in draft.draft.rounds" :key="id" :class="{ current: matrixRound === index }" @click="matrixRound = index">Раунд {{ index + 1 }}</button>
          </nav>
          <div class="builder-panel matrix-scroll">
            <table class="matrix-table"><thead><tr><th>Тема</th><th v-for="difficulty in difficulties" :key="difficulty">{{ difficultyLabel[difficulty] }}</th></tr></thead>
              <tbody><tr v-for="item in matrixTopics" :key="item.id"><th :class="{ good: topicComplete(item) }">{{ item.name }}</th>
                <td v-for="difficulty in difficulties" :key="difficulty"><div class="steps">
                  <template v-for="(slot, index) in slotsFor(item)" :key="index">
                    <button v-if="slot.difficulty === difficulty" :class="{ done: complete(slot.question) }" @click="reviewQuestion(item.id, index)">{{ complete(slot.question) ? '✓ ' : '' }}{{ index + 1 }}</button>
                  </template>
                </div></td></tr></tbody></table>
          </div>
        </div>
      </template>
      <template v-else>
        <p class="muted">{{ draft.draft.title }}　/　{{ draft.progress.ready }} из {{ draft.progress.required }} вопросов готовы</p>
        <div class="review-columns">
          <section class="builder-panel"><h2>{{ draft.ready ? 'Все карточки готовы' : 'Требуют внимания · ' + issues.length }}</h2>
            <ul v-if="issues.length" class="issue-list">
              <li v-for="issue in issues" :key="issue.id + ':' + issue.index"><div><strong>{{ issue.name }} · № {{ issue.index + 1 }}</strong><small>{{ difficultyLabel[issue.slot.difficulty] }} · {{ issue.slot.question?.prompt ? 'Добавьте ответ' : 'Добавьте вопрос' }}</small></div><button @click="reviewQuestion(issue.id, issue.index)">Открыть</button></li>
            </ul>
          </section>
          <section class="builder-panel pack-summary"><h2>Состав пака</h2><p>{{ draft.draft.rounds.length }} раундов · {{ activeTopics.length }} тем · {{ draft.progress.required }} вопросов</p>
            <span class="good">✓ Названия тем заполнены</span><button @click="matrix = true"><UiIcon name="grid"/> Открыть полную матрицу</button>
          </section>
        </div>
        <section class="builder-panel export-strip"><div><strong>{{ draft.ready ? 'Пак готов к игре' : 'Черновик' }}</strong><p v-if="!draft.ready">Для запуска игры заполните оставшиеся карточки.</p></div><button class="primary" @click="saveArchive">{{ draft.ready ? 'Экспортировать пак…' : 'Экспортировать черновик…' }}</button></section>
      </template>
    </div>
    <footer v-if="step > 0" class="fill"><span>Заполнение пака</span><progress :value="percent" max="100"></progress><strong>{{ draft.progress.ready }} из {{ draft.progress.required }} вопросов　·　{{ percent }}%</strong></footer>
  </section>
  <UiDialog v-if="confirmation" :title="confirmation.title" @close="resolveConfirmation(false)">
    <p>{{ confirmation.message }}</p>
    <template #actions><button @click="resolveConfirmation(false)">Отмена</button><button class="danger" @click="resolveConfirmation(true)">Подтвердить</button></template>
  </UiDialog>
  <UiDialog v-if="pasteOpen" title="Вставить список тем" wide @close="pasteOpen = false">
    <label>Названия тем<textarea v-model="pasteText" placeholder="Кино, Музыка, Природа"></textarea></label>
    <details><summary>Разделители</summary><div class="separator-options"><label v-for="option in separators" :key="option.label"><input v-model="selectedSeparators" type="checkbox" :value="option.label"> {{ option.label }}</label></div></details>
    <h3>Предпросмотр · {{ pastedTopics.length }}</h3><ol class="paste-preview"><li v-for="name in pastedTopics" :key="name">{{ name }}</li></ol>
    <template #actions><button @click="pasteOpen = false">Отмена</button><button class="primary" :disabled="!pastedTopics.length || saving" @click="insertTopics">Вставить</button></template>
  </UiDialog>
  <UiDialog v-if="mediaSide" :title="mediaTitle" wide @close="mediaSide = null">
    <div v-if="mediaSide === 'answer' && canReusePrompt" class="segmented media-origin">
      <button :aria-pressed="selectedMedia?.id === current?.question?.promptPhoto" @click="reusePrompt">Запись вопроса целиком</button>
      <button :aria-pressed="!!selectedMedia && selectedMedia.id !== current?.question?.promptPhoto" @click="pickMedia(fileTypes)">Отдельный файл…</button>
    </div>
    <template v-if="selectedMedia">
      <MediaView :key="selectedMedia.id" :src="photoPath(selectedMedia.id)" :mime="selectedMedia.mime" label="Вложение" @duration="duration = $event" @position="mediaPosition = $event" />
      <div class="section-heading media-file"><small>{{ selectedMedia.mime || 'Изображение' }}</small><button @click="pickMedia(fileTypes)">Заменить…</button></div>
      <section v-if="mediaSide === 'prompt' && selectedMedia.mime && !selectedMedia.mime.startsWith('image/')" class="builder-panel cutoff-panel">
        <div class="section-heading"><h3>Фрагмент вопроса</h3><button type="button" @click="cutoff = undefined">Убрать границу</button></div>
        <div class="cutoff-values"><small>Начало　0:00</small><label>Стоп <input v-model.number="cutoff" type="number" min="0.001" :max="duration" step="0.001"> с</label></div>
        <input v-if="duration" :value="cutoff ?? duration" type="range" min="0.001" :max="duration" step="0.001" aria-label="Граница фрагмента" @input="cutoff = Number(($event.target as HTMLInputElement).value)">
        <button type="button" :disabled="mediaPosition <= 0" @click="cutoff = Number(mediaPosition.toFixed(3))">Стоп в позиции плеера</button>
      </section>
    </template>
    <div v-else class="media-types"><button v-for="kind in mediaKinds" :key="kind.label" @click="pickMedia(kind.accept)">{{ kind.label }}</button></div>
    <input ref="mediaInput" type="file" :accept="mediaAccept" hidden @change="attachSelectedMedia">
    <template #actions><button v-if="selectedMedia" class="remove-media" :disabled="saving" @click="removePhoto(mediaSide)">Удалить</button><button @click="mediaSide = null">Отмена</button><button class="primary" :disabled="saving || !!cutoff && !!duration && cutoff > duration" @click="saveMedia">Сохранить</button></template>
  </UiDialog>
  <UiDialog v-if="previewOpen" title="Предпросмотр карточки" wide @close="previewOpen = false">
    <div class="segmented preview-tabs"><button :aria-pressed="previewSide === 'prompt'" @click="previewSide = 'prompt'">Вопрос</button><button :aria-pressed="previewSide === 'answer'" @click="previewSide = 'answer'">Ответ</button></div>
    <h3>{{ previewSide === 'prompt' ? prompt : answer }}</h3>
    <MediaView v-if="previewMedia" :key="previewSide" :src="photoPath(previewMedia.id)" :mime="previewMedia.mime" label="Медиа карточки" />
  </UiDialog>
  <UiDialog v-if="conflict" title="Конфликт правок" @close="conflict = false">
    <p>В другой вкладке изменён пак. Ваш вариант сохранён в форме.</p>
    <div v-if="compared" class="review-columns">
      <section class="builder-panel"><h3>Ваша версия</h3><p>{{ prompt }}</p><p>{{ answer }}</p></section>
      <section class="builder-panel"><h3>На сервере</h3><p>{{ otherVersion?.prompt }}</p><p>{{ otherVersion?.answer }}</p></section>
    </div>
    <template #actions><button @click="conflict = false">Отмена</button><button v-if="!compared" class="primary" @click="compareVersions">Сравнить версии</button><button v-else class="primary" @click="useServerVersion">Открыть версию сервера</button></template>
  </UiDialog>
  <UiDialog v-if="autosaveFailed" title="Ошибка автосохранения" @close="autosaveFailed = false">
    <p>Связь потеряна. Введённое осталось в форме.</p><template #actions><button class="primary" @click="autosaveFailed = false; saveQuestion()">Повторить</button></template>
  </UiDialog>
  <UiDialog v-if="exportOpen" :title="savePicker ? 'Сохранить архив' : 'Скачать архив'" @close="exportOpen = false">
    <label>Имя файла<input v-model.trim="exportName"></label>
    <p class="muted">{{ savePicker ? 'Место сохранения выбирается в системном диалоге.' : 'Папку можно выбрать, если включён запрос места сохранения в браузере.' }}</p>
    <template #actions><button @click="exportOpen = false">Отмена</button><button class="primary" @click="writeArchive">{{ savePicker ? 'Сохранить' : 'Скачать ZIP' }}</button></template>
  </UiDialog>
</template>
