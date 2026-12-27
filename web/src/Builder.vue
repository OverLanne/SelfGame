<script setup lang="ts">
import { finalModes, type FinalConfig, type FinalSource, type FinalMode } from './draft'
import RoundGrid from './RoundGrid.vue'
import UiToast from './UiToast.vue'
import ArchiveCover from './ArchiveCover.vue'
import ArchiveProgress from './ArchiveProgress.vue'
import { archiveTimeoutMs, exportZip, importZip, type ArchiveJob, type ExportMode, type MediaQuality, type SaveHandle } from './archiveTransfer'
import { optionLabel, quantity } from './gameLabels'
import QuizOptions from './QuizOptions.vue'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import MediaView from './MediaView.vue'
import PlayerQuestionPreview from './PlayerQuestionPreview.vue'
import HostQuestionMedia from './HostQuestionMedia.vue'
import QuestionFields from './QuestionFields.vue'
import FormattedField from './FormattedField.vue'
import StyledText from './StyledText'
import { editTextStyles, trimTextStyles, type TextField, type TextSpan } from './textStyles'
import { useTopicDrag } from './useTopicDrag'
import AttachmentTile from './AttachmentTile.vue'
import UiDialog from './UiDialog.vue'
import UiIcon from './UiIcon.vue'
import { api, ApiError, throwIfAborted, withRequestDeadline, type Snapshot } from './api'
import { diagnostic, pageId } from './diagnostics'
import { newId, type MediaClip, type Difficulty, type DraftView, type Mode, type Question, type Topic } from './draft'

const { active } = defineProps<{ active: boolean }>()
const emit = defineEmits<{ play: [snapshot: Snapshot] }>()
const Step = { Rounds: 0, Final: 1, Topics: 2, Questions: 3, Review: 4 } as const
const stages = ['Раунды', 'Финал', 'Темы', 'Вопросы', 'Проверка и экспорт']
const difficulties: Difficulty[] = ['easy', 'medium', 'hard']
const difficultyLabel = { easy: 'Лёгкие', medium: 'Средние', hard: 'Сложные' }

const library = ref<{id: string; title: string; rounds?: number; progress?: { ready: number; required: number }}[]>([])
const showLibrary = ref(false)
const libraryOffset = ref(0)
const libraryMore = ref(false)
const libraryLoading = ref(false)
const libraryError = ref(false)
let libraryRequest: AbortController | undefined
const archiveInput = ref<HTMLInputElement>()
const duration = ref<number>()
const videoTypes = 'video/mp4,video/webm,video/x-matroska,video/matroska,.mp4,.webm,.mkv'
const mediaByExtension: Record<string, string> = {
  png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', webp: 'image/webp', avif: 'image/avif', gif: 'image/gif',
  wav: 'audio/wav', mp3: 'audio/mpeg', ogg: 'audio/ogg', mp4: 'video/mp4', webm: 'video/webm', mkv: 'video/x-matroska',
}
const photoTypes = 'image/png,image/jpeg,image/webp,image/avif,.png,.jpg,.jpeg,.webp,.avif'
const fileTypes = photoTypes + ',image/gif,audio/wav,audio/mpeg,audio/ogg,.wav,.mp3,.ogg,' + videoTypes
// Draft snapshots are replaced after each server edit. Local form fields have their own refs.
const draft = shallowRef<DraftView>()
const step = ref<number>(Step.Rounds)
const showHiddenTopics = ref(false)
const error = ref('')
const saving = ref(false)
const round = ref(0)
const title = ref('')
const roundCount = ref(3)
const topicsPerRound = ref(4)
const questionsPerTopic = ref(5)
const roundsChanged = computed(() => roundCount.value !== draft.value?.draft.rounds.length
  || questionsPerTopic.value !== draft.value?.draft.questionsPerTopic
  || topicsPerRound.value !== draft.value?.draft.topicsPerRound)
function updateRounds() {
  if (!Number.isInteger(roundCount.value) || roundCount.value < 1 || roundCount.value > 20) {
    error.value = 'Введите количество раундов от 1 до 20.'
    return false
  }
  return patch('setRounds', { count: roundCount.value, topicsPerRound: topicsPerRound.value, questionsPerTopic: questionsPerTopic.value })
}
const customRounds = ref(false)
const topicId = ref('')
const slotIndex = ref(0)
const singleAnswer = ref(false)
const specialFinal = ref(false)
const prompt = ref('')
const answer = ref('')
const promptExplanation = ref('')
const explanation = ref('')
const textStyles = ref<Record<TextField, TextSpan[]>>({ prompt: [], answer: [], promptExplanation: [], explanation: [] })
const options = ref<string[]>([])
const correct = ref<number | null>(null)
const optionInputs = ref<HTMLInputElement[]>([])
function changeOptions(resetStyles = false, input?: Event) {
  const next = options.value[correct.value ?? -1] ?? ''
  if (resetStyles || next !== answer.value) {
    const caret = (input?.target as HTMLInputElement | undefined)?.selectionStart ?? undefined
    textStyles.value.answer = resetStyles ? [] : editTextStyles(textStyles.value.answer, answer.value, next, caret)
  }
  answer.value = next
  scheduleSave()
}
async function addOption() {
  if (!canAddOption.value) return
  options.value.push('')
  changeOptions()
  await nextTick()
  optionInputs.value.at(-1)?.focus()
}
function removeOption(i: number) {
  options.value.splice(i, 1)
  if (correct.value === i) correct.value = null
  else if (correct.value !== null && correct.value > i) correct.value--
  changeOptions()
}
const dirty = ref(false)
let timer: number | undefined
let queue: Promise<boolean> = Promise.resolve(true)
let draftEdits: Promise<void> = Promise.resolve()
let topicSave: Promise<boolean> = Promise.resolve(true)


const path = computed(() => '/drafts/' + draft.value?.draftId)
const pooled = computed(() => draft.value?.draft.topicMode === 'sharedPool')
const topicLimit = 200
function orderedSlots(items: Topic[], pool: boolean, minimum = 0) {
  const ordered = new Map<number, Topic>()
  const unplaced: Topic[] = []
  for (const item of items) {
    const slot = pool ? item.poolSlot : item.roundSlot
    if (slot == null || slot < 0 || slot >= topicLimit || ordered.has(slot)) unplaced.push(item)
    else ordered.set(slot, item)
  }
  let next = 0
  for (const item of unplaced) {
    while (ordered.has(next)) next++
    ordered.set(next, item)
  }
  const count = Math.max(minimum + items.filter(t => t.hidden || pool && t.excludeFromRounds).length, ...Array.from(ordered.keys(), slot => slot + 1))
  return Array.from({ length: Math.min(count, topicLimit) }, (_, slot) => ordered.get(slot))
}
const minimumTopics = computed(() => topicsPerRound.value * (pooled.value ? draft.value?.draft.rounds.length ?? 1 : 1))
const topicGroups = computed(() => {
  const data = draft.value?.draft
  if (!data) return []
  if (pooled.value) return [orderedSlots(data.topics.filter(t => !data.hiddenRounds?.includes(t.roundId ?? '')), true, minimumTopics.value)]
  return data.rounds.map(id => orderedSlots(data.topics.filter(t => t.roundId === id), false, minimumTopics.value))
})
const topicSlots = computed(() => topicGroups.value[pooled.value ? 0 : round.value] ?? [])
const topics = computed(() => topicSlots.value.filter((t): t is Topic => !!t))
const availableTopics = computed(() => topicGroups.value.flat().filter((t): t is Topic => !!t))
const finalDescriptions:Record<FinalMode,string> = {
  classic:'Игроки делают закрытые ставки и отвечают на один вопрос. Верный ответ приносит сумму ставки, ошибка её снимает.',
  hints:'Каждые 15 секунд открывается подсказка, а награда снижается. На ответ есть минута.',
  blitz:'Игроки распределяют ставку между тремя вопросами по 20 секунд. Заранее заданный вопрос сыграет третьим.',
  duel:'После обычного финала при разрыве до 100 очков лидеры играют на скорость за 200 очков. Нужен ещё один вопрос.',
}
const finalConfig = computed<FinalConfig>(() => {
  const config = draft.value?.draft.finalConfig
  return { mode: config?.mode ?? 'classic', hints: config?.hints ?? ['','',''], source: config?.source ?? 'reserve' }
})
const activeTopics = computed(() => availableTopics.value.filter(item => !item.hidden))
const selectedTopic = computed(() => activeTopics.value.find(t => t.questions.some(q=>q.specialFinal)))
const selectedFinal = computed(() => selectedTopic.value?.questions.find(q=>q.specialFinal))
const finalSource = computed(() => {
  if (finalConfig.value.source !== 'reserve') return finalConfig.value.source
  if (selectedFinal.value) return 'existing'
  // Older drafts can have hints mode without a question assigned.
  return finalConfig.value.mode === 'hints' ? 'unset' : 'reserve'
})
const finalSources = {reserve:'Случайный',pack:'Один на пак',topics:'По темам'} as const
const finalEditor = ref<'pack'|'topic'|'existing'>()
const wizardStep = computed(() => finalEditor.value && finalEditor.value !== 'topic' ? Step.Final : step.value)
const finalTab = ref(0)
const questionLayout = ref<HTMLElement>()
let parentScroll = 0
let parentQuestionId: string | undefined

// Keep the stepper and the topic heading stationary. Only the changed panes move.
watch([finalEditor, finalTab], async ([kind, tab], [previous, oldTab], onCleanup) => {
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return
  const layout = questionLayout.value
  const height = layout?.offsetHeight
  const animations: Animation[] = []
  let cancelled = false
  onCleanup(() => {
    cancelled = true
    animations.forEach(animation => animation.cancel())
  })
  await nextTick()
  const next = questionLayout.value
  if (cancelled || !next) return
  const entering = kind !== previous ? !!kind : tab > oldTab
  const timing = { duration: 210, easing: 'cubic-bezier(.2,.7,.2,1)' }
  const panes = kind !== previous ? ':scope > section, aside > :not(h2)' : ':scope > section'
  for (const pane of Array.from(next.querySelectorAll(panes))) {
    animations.push(pane.animate([
      { opacity: .25, translate: (entering ? 10 : -10) + 'px 0' },
      { opacity: 1, translate: '0 0' }
    ], { ...timing, id: 'final-pane' }))
  }
  if (layout === next && height && height !== next.offsetHeight && innerWidth > 670 && (kind || !parentScroll)) {
    animations.push(next.animate([
      { height: height + 'px', overflow: 'clip' },
      { height: next.offsetHeight + 'px', overflow: 'clip' }
    ], timing))
  }
})
const finalTabs = ['Вопрос','Подсказка 1','Подсказка 2','Подсказка 3']
const hintInputs = ref<FinalConfig['hints']>(['','',''])
const packCard = computed(() => draft.value?.draft.finalTopic?.questions[0])
const topicCard = (item?:Topic) => item?.questions.find(q=>q.finalHints)
const finalQuestionComplete = (card?: Question) => complete(card, card?.specialFinal ? selectedTopic.value : null)
const finalReady = (card?:Question) => !!card && finalQuestionComplete(card) &&
  (finalConfig.value.mode !== 'hints' || !!(card.finalHints ?? finalConfig.value.hints).every(h=>h.trim()))
const topicFinalReady = computed(() => finalReady(topicCard(topic.value)))
const finalInputReady = computed(() => complete({
  prompt: prompt.value, answer: answer.value, quiz: { options: options.value, correct: correct.value }
}))
const readyFinals = computed(() => activeTopics.value.filter(t=>finalReady(topicCard(t))).length)
const finalCard = computed(() => finalSource.value === 'pack' ? packCard.value : selectedFinal.value)
const finalHintCount = computed(() => (finalSource.value === 'pack'
  ? packCard.value?.finalHints : finalConfig.value.hints)?.filter(h => h.trim()).length ?? 0)
const finalSummary = computed(() => {
  if(finalSource.value==='topics')return 'По темам · '+readyFinals.value+' из '+activeTopics.value.length
  if(finalSource.value==='unset')return 'Выберите вопрос для трёх подсказок'
  if(finalSource.value==='reserve')return 'Случайный вопрос из резерва'
  return finalCard.value?.prompt || 'Финальный вопрос не заполнен'
})
const topic = computed<Topic|undefined>(() => {
  if(finalEditor.value==='pack') return draft.value?.draft.finalTopic ?? {id:topicId.value,name:'Финал',questions:[],roundId:null,roundSlot:null,poolSlot:null}
  const item = availableTopics.value.find(item => item.id === topicId.value)
  return item && finalEditor.value==='topic' ? {...item,quizCount:0} : item
})
async function saveFinal(mode: FinalMode, source: FinalSource = finalConfig.value.source) {
  if (finalConfig.value.mode === mode && finalConfig.value.source === source) return true
  if (!await patch('setFinalConfig', { mode, source, hints: finalConfig.value.hints })) return false
  if (draft.value?.draft.finalConfig?.source !== source) {
    error.value = 'Сервер не сохранил источник вопроса. Перезапустите сервер с новой сборкой и обновите страницу.'
    return false
  }
  return true
}
async function selectSource(source: FinalSource) {
  if (source !== 'reserve') return saveFinal(finalConfig.value.mode, source)
  const needsClassic = finalConfig.value.mode === 'hints'
  const clearsHints = selectedFinal.value && finalConfig.value.hints.some(h => h.trim())
  if (needsClassic || clearsHints) {
    const confirmed = await askConfirmation({
      title: needsClassic ? 'Перейти к классическому финалу?' : 'Выбрать случайный вопрос?',
      message: (needsClassic ? 'Для трёх подсказок нужен заранее заданный вопрос. В классическом финале игра выберет случайный вопрос из резерва.' : 'Режим финала сохранится.') +
        (selectedFinal.value ? ' Отметка особого вопроса будет снята, а его подсказки удалены.' : ' Подготовленные карточки и подсказки сохранятся.'),
      remove: needsClassic ? 'Перейти к классическому' : 'Выбрать случайный',
      primary: !selectedFinal.value,
    })
    if (!confirmed) return
  }
  if (!selectedFinal.value) return saveFinal(needsClassic ? 'classic' : finalConfig.value.mode, 'reserve')
  if (needsClassic && !await saveFinal('classic')) return
  return patch('setFinalQuestion', { questionId: null })
}
async function editFinal(kind:'pack'|'topic'|'existing') {
  if (kind === 'topic' && !await saveQuestion()) return
  if (kind==='pack') topicId.value = draft.value?.draft.finalTopic?.id ?? newId()
  if (kind==='existing' && selectedTopic.value) topicId.value = selectedTopic.value.id
  parentQuestionId = kind === 'topic' ? current.value?.question?.id : undefined
  parentScroll = window.scrollY
  finalEditor.value=kind
  selection.value=null
  step.value=Step.Questions
  finalTab.value=0
  loadFields()
  await nextTick()
  document.querySelector<HTMLElement>('.question-path')?.focus({ preventScroll: true })
  if (parentScroll) window.scrollTo({ top: 0, behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth' })
}
async function leaveFinal() {
  const editor = finalEditor.value
  if (!editor || !await saveQuestion() || editor !== finalEditor.value) return
  const fromTopic = editor === 'topic'
  finalEditor.value = undefined
  if (fromTopic) {
    // The parent question may have moved or disappeared in a newer server revision.
    const index = parentQuestionId ? slots.value.findIndex(slot => slot.question?.id === parentQuestionId) : -1
    slotIndex.value = index >= 0 ? index : Math.max(0, Math.min(slotIndex.value, slots.value.length - 1))
    if (!current.value) selection.value = questionRoot.value
    loadFields()
  } else step.value = Step.Final
  await nextTick()
  document.querySelector<HTMLElement>(fromTopic ? '.topic-final-open' : '.final-edit')?.focus({ preventScroll: true })
  window.scrollTo(0, parentScroll)
}
function finalPayload(){
  return finalEditor.value && finalEditor.value!=='existing'
    ? {packFinal:finalEditor.value==='pack',finalHints:[...hintInputs.value]} : {}
}
const hasEditableTopics = computed(() => availableTopics.value.some(item => item.name.trim() || item.questions.length))
const canEditQuestions = computed(() => draft.value?.themesReady || hasEditableTopics.value)
const canAddOption = computed(() => options.value.length < (topic.value?.quizCount ?? 0))
function slotsFor(item: Topic) {
  if (!draft.value) return []
  const index = draft.value.draft.rounds.indexOf(item.roundId ?? '')
  const quota = draft.value.draft.topicMode === 'sharedPool' ? draft.value.poolQuota : draft.value.roundQuotas[index]
  return difficulties.flatMap((difficulty, i) => {
    const existing = item.questions.filter(question => !question.finalHints && question.difficulty === difficulty)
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
const slots = computed(() => !finalEditor.value && topic.value ? slotsFor(topic.value) : [])
// Keep validation out of the input render path, especially for quizzes with many options.
const completedSlots = computed(() => slots.value.map(slot => complete(slot.question)))
const readyQuestions = computed(() => completedSlots.value.filter(Boolean).length)
const questionLimitReached = computed(() =>
  (topic.value?.questions.filter(question => !question.finalHints).length ?? 0) >= 100)
const current = computed(() => {
  if(!finalEditor.value) return slots.value[slotIndex.value]
  const question = finalEditor.value==='existing' ? selectedFinal.value : topicCard(topic.value)
  return {difficulty:'hard' as const, slot:question?.slot ?? undefined, question}
})
const percent = computed(() => draft.value?.progress.required ? Math.floor(100 * draft.value.progress.ready / draft.value.progress.required) : 0)

const currentRound = computed(() => Math.max(0, draft.value?.draft.rounds.indexOf(topic.value?.roundId ?? '') ?? 0))
const selection = ref<'round' | 'topic' | null>(null)
const difficultyFocus = ref<HTMLElement>()
const questionTopicTitle = ref<HTMLElement>()
watch(questionTopicTitle, (title, _, onCleanup) => {
  if (!title) return
  // Measure the title independently of the panel so resizing cannot change the threshold.
  const threeColumns = 3 * 47 + 2 * 5
  const observer = new ResizeObserver(([entry]) => {
    if (entry && title === questionTopicTitle.value && entry.contentRect.width > 0) {
      // This is layout-only. Avoid rerendering the entire question editor.
      difficultyFocus.value?.toggleAttribute('data-wide-topic', entry.contentRect.width > threeColumns)
    }
  })
  observer.observe(title)
  onCleanup(() => observer.disconnect())
}, { flush: 'post' })
const matrix = ref(false)
const matrixRound = ref(0)
const matrixOnlyIssues = ref(false)
const recent = ref<string[]>([])
try {
  const ids: unknown = JSON.parse(localStorage.getItem('selfgame:recent-drafts') ?? '[]')
  if (Array.isArray(ids)) recent.value = [...new Set(ids.filter(id => typeof id === 'string'))].slice(0, 8)
} catch {}
const visibleLibrary = computed(() => showLibrary.value ? library.value : recent.value.flatMap(id => library.value.filter(item => item.id === id)))
function storeRecent(ids: string[]) {
  recent.value = ids
  try { localStorage.setItem('selfgame:recent-drafts', JSON.stringify(ids)) } catch {}
}
function rememberDraft(id: string) { storeRecent([id, ...recent.value.filter(key => key !== id)].slice(0, 8)) }
function clearRecent() { storeRecent([]) }
interface Confirmation {
  title: string
  message: string
  keep?: string
  remove?: string
  primary?: boolean
  rounds?: { number: number; names: string[]; questions: number }[]
}
const confirmation = ref<Confirmation & { settle: (accepted: boolean) => void }>()
function askConfirmation(options: Confirmation) {
  if (!active) return Promise.resolve(false)
  confirmation.value?.settle(false)
  return new Promise<boolean>(settle => { confirmation.value = { ...options, settle } })
}
function counted(value: number, forms: [string, string, string]) {
  const last = value % 10
  const teen = value % 100 >= 11 && value % 100 <= 14
  return value + ' ' + forms[!teen && last === 1 ? 0 : !teen && last >= 2 && last <= 4 ? 1 : 2]
}
const roundLabel = (n: number) => counted(n, ['раунд', 'раунда', 'раундов'])
const topicLabel = (n: number) => counted(n, ['тема', 'темы', 'тем'])
const questionLabel = (n: number) => counted(n, ['вопрос', 'вопроса', 'вопросов'])

function roundReduction(view: DraftView, count: number): Confirmation {
  const ids = view.draft.rounds.slice(count)
  const rounds = ids.map((id, index) => {
    const topics = view.draft.topics.filter(item => item.roundId === id)
    return { number: count + index + 1, names: topics.map(item => item.name.trim()), questions: topics.reduce((sum, item) => sum + item.questions.length, 0) }
  })
  return {
    title: 'Сократить пак до ' + count + (count === 1 ? ' раунда?' : ' раундов?'),
    message: 'Перечисленные раунды, темы и вопросы будут скрыты. Увеличьте количество раундов, чтобы вернуть их.',
    keep: 'Оставить ' + roundLabel(view.draft.rounds.length),
    remove: 'Скрыть ' + roundLabel(ids.length),
    rounds,
  }
}
function resolveConfirmation(accepted: boolean) {
  const current = confirmation.value
  confirmation.value = undefined
  current?.settle(accepted)
}

function complete(question?: Pick<Question, "prompt" | "answer" | "quiz">, item: Topic | null | undefined = topic.value) {
  if (!question?.prompt.trim() || !question.answer.trim()) return false
  if (!item?.quizCount) return true
  const quiz = question.quiz
  const values = quiz?.options.map(s => s.trim().toLowerCase()) ?? []
  return !!quiz && values.length === item.quizCount && values.every(Boolean)
    && new Set(values).size === values.length && quiz.correct !== null
    && quiz.options[quiz.correct]?.trim() === question.answer.trim()
}
function roundTopics(id: string) { return activeTopics.value.filter(item => item.roundId === id) }
const matrixStatus = {
  done: { label: 'Готово', symbol: '✓' },
  partial: { label: 'Доработать', symbol: '◐' },
  empty: { label: 'Пусто', symbol: '○' },
}
function cardStatus(question?: Question, item = topic.value): keyof typeof matrixStatus {
  if (complete(question, item)) return 'done'
  return question?.quiz?.options.length || question?.prompt.trim() || question?.answer.trim() || question?.promptExplanation?.trim() || question?.explanation?.trim() || question?.promptPhoto || question?.answerPhoto ? 'partial' : 'empty'
}
// The editor also lists hidden topics. Review and the matrix share only playable rows.
const reviewRows = computed(() => activeTopics.value.map(item => {
  const cells = slotsFor(item).map((slot, index) => ({ ...slot, index, status: cardStatus(slot.question, item) }))
  const ready = !!item.name.trim() && cells.every(cell => cell.status === 'done')
  return { item, cells, ready }
}))
const matrixRows = computed(() => reviewRows.value
  .filter(({ item, ready }) => (pooled.value || item.roundId === draft.value?.draft.rounds[matrixRound.value])
    && (!matrixOnlyIssues.value || !ready))
  .map(({ item, cells, ready }) => ({
    item, ready, groups: difficulties.map(difficulty => cells.filter(cell => cell.difficulty === difficulty)),
  })))
const reviewAssets = computed(() => {
  if (!active || step.value !== Step.Review || !draft.value) return null
  const warmup = draft.value.draft.warmup
  const candidates = warmup?.enabled ? warmup.topics.filter(t => !t.hidden && (!warmup.selected || t.id === warmup.selected)) : []
  return [...new Set([...activeTopics.value, ...candidates, ...(draft.value.draft.finalTopic ? [draft.value.draft.finalTopic] : [])].flatMap(item => item.questions.flatMap(question =>
    [question.promptPhoto, question.answerPhoto].filter((id): id is string => !!id))))]
})
const attachmentStatus = ref<'empty' | 'checking' | 'available' | 'missing'>('empty')
watch(reviewAssets, async (ids, _, onCleanup) => {
  if (!ids?.length) { attachmentStatus.value = 'empty'; return }
  const request = new AbortController()
  onCleanup(() => request.abort())
  attachmentStatus.value = 'checking'
  try {
    const available = await withRequestDeadline(async signal => {
      for (let index = 0; index < ids.length; index += 6) {
        const batch = ids.slice(index, index + 6)
        const results = await Promise.all(batch.map(id => fetch(photoPath(id), { method: 'HEAD', signal })))
        if (results.some(result => !result.ok)) return false
      }
      return true
    }, { signal: request.signal, timeoutMs: 30000 })
    if (!request.signal.aborted) attachmentStatus.value = available ? 'available' : 'missing'
  } catch {
    if (!request.signal.aborted) attachmentStatus.value = 'missing'
  }
})
const attachmentLabel = computed(() => ({
  empty: 'Вложений нет',
  checking: 'Проверяем вложения…',
  available: 'Вложения доступны',
  missing: 'Некоторые вложения недоступны',
})[attachmentStatus.value])
const issues = computed(() => reviewRows.value.flatMap(({ item, cells }) => cells.flatMap(slot =>
  slot.status === 'done' ? [] : [{ id: item.id, name: item.name, quiz: !!item.quizCount, index: slot.index, slot }])))
const builderTitle = computed(() => {
  if (finalEditor.value) return 'Финальный вопрос'
  if (step.value === Step.Rounds) return 'Настройте раунды'
  if (step.value === Step.Final) return 'Настройте финал'
  if (step.value === Step.Topics) return 'Темы'
  if (step.value === Step.Review) return matrix.value ? (pooled.value ? 'Матрица общего пула' : 'Матрица раунда') : 'Проверка и экспорт'
  if (selection.value === 'round') return 'Выберите раунд'
  return selection.value === 'topic' ? 'Выберите тему' : 'Карточка вопроса'
})
function resetNavigation() { finalEditor.value = undefined; matrix.value = false; matrixRound.value = 0; matrixOnlyIssues.value = false; selection.value = null }
const questionOptions = ref<{ single: boolean; final: boolean }>()
function openQuestionOptions() {
  questionOptions.value = { single:singleAnswer.value, final:specialFinal.value }
}
async function applyQuestionOptions() {
  const options = questionOptions.value
  if (!options || saving.value) return
  const previous = { single:singleAnswer.value, final:specialFinal.value, dirty:dirty.value }
  if (options.single !== previous.single || options.final !== previous.final) {
    singleAnswer.value = options.single
    specialFinal.value = options.final
    dirty.value = true
  }
  if (await saveQuestion()) questionOptions.value = undefined
  else {
    singleAnswer.value = previous.single
    specialFinal.value = previous.final
    dirty.value = previous.dirty
  }
}
const questionRoot = computed(() => pooled.value ? 'topic' : 'round')
function back() {
  if (finalEditor.value) { void leaveFinal(); return }
  if (step.value === Step.Questions) {
    if (!selection.value) { void openSelection('topic'); return }
    if (!pooled.value && selection.value === 'topic') { selection.value = 'round'; return }
  }
  if (step.value === Step.Review && matrix.value) { matrix.value = false; return }
  if (step.value) void go(step.value - 1)
  else void close()
}
async function reviewQuestion(id: string, index: number) {
  if (!await choose(id, index)) return
  selection.value = null
  step.value = Step.Questions
}
async function openSelection(kind: 'round' | 'topic') {
  if (!await saveQuestion()) return
  round.value = currentRound.value
  selection.value = kind
}
function toggleHiddenTopics() {
  showHiddenTopics.value = !showHiddenTopics.value
}
async function selectTopic(id: string) { if (await choose(id, 0)) selection.value = null }
async function nextTopics() {
  if (!await flushTopicNames()) return
  if (!await compactTopics()) return
  if (!pooled.value && draft.value && round.value + 1 < draft.value.draft.rounds.length) await chooseRound(round.value + 1)
  else await go(Step.Questions)
}

const separators = [
  { label: 'Новая строка', symbol: '↵', pattern: /[\r\n]+/g }, { label: 'Табуляция', symbol: '⇥', pattern: /\t+/g },
  { label: 'Запятая', symbol: ',', pattern: /,+/g }, { label: 'Точка', symbol: '.', pattern: /\.+/g },
  { label: 'Точка с запятой', symbol: ';', pattern: /;+/g }, { label: 'Вертикальная черта', symbol: '|', pattern: /\|+/g },
  { label: 'Маркеры списка', symbol: '•', pattern: /[•●▪]+/g }, { label: 'Косая черта', symbol: '/', pattern: /\/+/g },
  { label: 'Двоеточие', symbol: ':', pattern: /:+/g }, { label: 'Тире', symbol: '—', pattern: /[—–]+/g },
]
const selectedSeparators = ref(separators.slice(0, 7).map(item => item.label))
const pasteOpen = ref(false)
const pasteText = ref('')
function unusedTopic(item?: Topic) {
  return !item || (!item.name.trim() && !item.questions.length && !item.hidden && !item.favorite && !item.excludeFromRounds
    && !item.singleAnswer && !item.doublePoints && !item.quizCount)
}
const remainingTopics = computed(() => {
  const ids = new Set(draft.value?.draft.topics.map(item => item.id))
  for (const edit of topicEdits.value.values()) ids.add(edit.topicId)
  return Math.max(0, topicLimit - ids.size)
})
const pasteSlots = computed(() => {
  const free: number[] = []
  let remaining = remainingTopics.value
  for (let slot = 0; slot < topicLimit; slot++) {
    const item = topicSlots.value[slot]
    if (topicEdits.value.has(slot)) continue
    if (item) {
      if (unusedTopic(item)) free.push(slot)
    } else if (remaining > 0) {
      free.push(slot)
      remaining--
    }
  }
  return free
})
const pastedTopics = computed(() => {
  const names = new Set(topics.value.map(item => item.name.trim().toLocaleLowerCase('ru')))
  const text = separators.filter(item => selectedSeparators.value.includes(item.label))
    .reduce((source, item) => source.replace(item.pattern, '\0'), pasteText.value.slice(0, 48000))
  return text.split('\0').map(name => name.trim()).filter(name => {
    const key = name.toLocaleLowerCase('ru')
    if (!key || name.length > 120 || names.has(key)) return false
    names.add(key)
    return true
  }).slice(0, pasteSlots.value.length)
})
async function insertTopics() {
  if (!await flushTopicNames()) return
  const roundId = draft.value?.draft.topicMode === 'perRound' ? draft.value.draft.rounds[round.value] : null
  const topics = pastedTopics.value.map((name, index) => {
    const slot = pasteSlots.value[index]
    const item = topicSlots.value[slot]
    return { topicId: item?.id ?? newId(), roundId: item?.roundId ?? roundId, slot, name }
  })
  if (!topics.length || !await patch('upsertTopics', { topics })) return
  pasteText.value = ''
  pasteOpen.value = false
}

const mediaSide = ref<'prompt' | 'answer' | null>(null)
const previewOpen = ref(false)
const previewPlayer = ref(false)
const previewPromptReduced = ref(false)
const previewAnswerReduced = ref(false)
const previewFullRecording = ref(false)
const mediaPosition = ref(0)
type Side = 'prompt' | 'answer'
const ranges = ref({ prompt: { from: '', to: '' }, answer: { from: '', to: '' } })
const sideLabel = { prompt: 'Фрагмент вопроса', answer: 'Фрагмент ответа' }
const conflict = ref(false)
const compared = shallowRef<DraftView>()
const autosaveFailed = ref(false)
const exportOpen = ref(false)
const cover = ref<InstanceType<typeof ArchiveCover>>()
const promptMime = computed(() => current.value?.question?.promptMime)
const canReusePrompt = computed(() => !!current.value?.question?.promptPhoto && !!promptMime.value && !promptMime.value.startsWith('image/'))
const otherVersion = computed(() => {
  const remote = compared.value?.draft
  if (finalEditor.value === 'pack') return remote?.finalTopic?.questions[0]
  const item = remote?.topics.find(item => item.id === topicId.value)
  if (finalEditor.value === 'topic') return topicCard(item)
  return item?.questions.find(question => question.id === current.value?.question?.id)
})
const otherHints = computed(() => finalEditor.value === 'existing'
  ? compared.value?.draft.finalConfig?.hints : otherVersion.value?.finalHints)
async function compareVersions() {
  try { compared.value = await api<DraftView>(path.value) }
  catch { error.value = 'Не удалось загрузить другую версию.' }
}
function useServerVersion() {
  if (!compared.value) return
  window.clearTimeout(timer)
  window.clearTimeout(topicTimer)
  topicEdits.value.clear()
  transferId.value = ''
  moved.value = undefined
  rules.value = undefined
  questionOptions.value = undefined
  pasteOpen.value = false
  draft.value = compared.value
  title.value = draft.value.draft.title
  topicsPerRound.value = draft.value.draft.topicsPerRound
  questionsPerTopic.value = draft.value.draft.questionsPerTopic
  roundCount.value = draft.value.draft.rounds.length
  customRounds.value = ![3, 4, 5].includes(roundCount.value)
  round.value = Math.max(0, Math.min(round.value, roundCount.value - 1))
  // The remote author can remove the topic or replace the selected final while we edit.
  if (finalEditor.value === 'existing' && selectedTopic.value?.id !== topicId.value) {
    resetNavigation()
    step.value = Step.Final
  } else if (step.value === Step.Questions && (!topic.value || !current.value)) {
    resetNavigation()
    selection.value = questionRoot.value
  }
  loadFields()
  conflict.value = false
  compared.value = undefined
  error.value = ''
}

const mediaInput = ref<HTMLInputElement>()
const mediaAccept = ref(fileTypes)
const mediaKinds = [
  { label: 'Фото', formats: 'Изображение', accept: photoTypes },
  { label: 'GIF', formats: 'Анимация', accept: 'image/gif' },
  { label: 'Аудио', formats: 'Звуковая запись', accept: 'audio/wav,audio/mpeg,audio/ogg,.wav,.mp3,.ogg' },
  { label: 'Видео', formats: 'Видеозапись', accept: videoTypes },
]
const pendingMedia = ref<{ id: string; mime: string; file?: File }>()
const selectedMedia = computed(() => {
  if (pendingMedia.value) return pendingMedia.value
  const q = current.value?.question
  const id = mediaSide.value === 'prompt' ? q?.promptPhoto : q?.answerPhoto
  const mime = mediaSide.value === 'prompt' ? q?.promptMime : q?.answerMime
  return id ? { id, mime } : null
})
const mediaHasSettings = computed(() => !!selectedMedia.value || (mediaSide.value === 'answer' && canReusePrompt.value))
const reusesPrompt = computed(() => !!selectedMedia.value && selectedMedia.value.id === current.value?.question?.promptPhoto)
const sharedPrompt = computed(() => canReusePrompt.value && current.value?.question?.promptPhoto === current.value?.question?.answerPhoto)
const clipSides = computed<Side[]>(() => {
  if (!mediaSide.value || !selectedMedia.value?.mime || selectedMedia.value.mime.startsWith('image/')) return []
  const shared = mediaSide.value === 'answer' ? reusesPrompt.value : !pendingMedia.value && sharedPrompt.value
  return shared ? ['prompt', 'answer'] : [mediaSide.value]
})
function storedClip(side: Side): MediaClip {
  const q = current.value?.question
  return side === 'prompt' ? q?.promptClip ?? { startMs: 0, endMs: q?.cutoffMs ?? null }
    : q?.answerClip ?? { startMs: sharedPrompt.value ? q?.cutoffMs ?? 0 : 0, endMs: null }
}
const previewCutoff = computed(() => previewFullRecording.value ? null : storedClip('prompt').endMs)
function mediaTime(ms: number) {
  const seconds = Math.floor(ms / 1000)
  const fraction = String(ms % 1000).padStart(3, '0').replace(/0+$/, '')
  return Math.floor(seconds / 60) + ':' + String(seconds % 60).padStart(2, '0') + (fraction ? '.' + fraction : '')
}
function parseTime(text: string) {
  const match = /^(?:(\d+):([0-5]?\d)|(\d+))(?:[.,](\d{1,3}))?$/.exec(text.trim())
  if (!match) return NaN
  return (Number(match[1] ?? 0) * 60 + Number(match[2] ?? match[3])) * 1000 + Number((match[4] ?? '').padEnd(3, '0'))
}
function readClip(side: Side): MediaClip {
  const { from, to } = ranges.value[side]
  return { startMs: from.trim() ? parseTime(from) : 0, endMs: to.trim() ? parseTime(to) : null }
}
function validateClip(side: Side) {
  if (!invalidClip(side)) return false
  error.value = sideLabel[side] + '. Введите время в формате м:сс. Начало должно быть раньше конца, обе границы — в пределах записи.'
  return true
}
function invalidClip(side: Side) {
  const {startMs, endMs} = readClip(side)
  const limit = Math.min(86400000, Math.round((duration.value ?? 86400) * 1000))
  return !Number.isFinite(startMs) || startMs >= limit || (endMs !== null && (!Number.isFinite(endMs) || endMs <= startMs || endMs > limit))
}
function resetRanges() {
  for (const side of ['prompt','answer'] as const) {
    const clip = pendingMedia.value && mediaSide.value === side ? { startMs: 0, endMs: null } : storedClip(side)
    ranges.value[side] = { from: mediaTime(clip.startMs), to: clip.endMs === null ? '' : mediaTime(clip.endMs) }
  }
}
watch(() => selectedMedia.value?.id, () => { duration.value = undefined; mediaPosition.value = 0; resetRanges() })
const mediaTitle = computed(() => {
  if (!selectedMedia.value && !(mediaSide.value === 'answer' && canReusePrompt.value)) return mediaSide.value === 'prompt' ? 'Медиа вопроса' : 'Медиа ответа'
  const mime = selectedMedia.value?.mime ?? promptMime.value
  const kind = mime?.startsWith('video/') ? 'Видео' : mime?.startsWith('audio/') ? 'Аудио' : 'Фото'
  return kind + (mediaSide.value === 'prompt' ? ' вопроса' : ' ответа')
})
function openPreview() {
  previewPlayer.value = false
  previewPromptReduced.value = false
  previewAnswerReduced.value = false
  previewFullRecording.value = false
  previewOpen.value = true
}
function reusePrompt() {
  const q = current.value?.question
  if (!q?.promptPhoto || !q.promptMime || saving.value || reusesPrompt.value) return
  clearPendingMedia()
  if (q.promptPhoto !== q.answerPhoto) pendingMedia.value = { id: q.promptPhoto, mime: q.promptMime }
}
const readingMedia = ref(false)
const mediaUpload = shallowRef<AbortController>()
const mediaBusy = computed(() => saving.value || readingMedia.value || !!mediaUpload.value)
onBeforeUnmount(() => mediaUpload.value?.abort())
async function saveMedia() {
  const side = mediaSide.value
  if (!side || mediaBusy.value || clipSides.value.some(validateClip)) return
  const changes: { promptClip?: MediaClip; answerClip?: MediaClip } = {}
  for (const clipSide of clipSides.value) {
    const clip = readClip(clipSide), saved = storedClip(clipSide)
    if (pendingMedia.value || clip.startMs !== saved.startMs || clip.endMs !== saved.endMs) {
      changes[clipSide === 'prompt' ? 'promptClip' : 'answerClip'] = clip
    }
  }
  const pending = pendingMedia.value
  if (pending) {
    if (!await saveQuestion() || !current.value || !topic.value) return
    saving.value = true
    error.value = ''
    try {
      const uploaded = pending.file ? await uploadMedia(pending.file) : undefined
      if (uploaded && uploaded.mime.split('/')[0] !== pending.mime.split('/')[0]) {
        error.value = pending.mime === 'image/avif' && uploaded.mime === 'video/mp4'
          ? 'Сервер распознал AVIF как видео. Перезапустите обновлённый сервер и откройте конструктор заново.'
          : 'Тип файла отличается от предпросмотра. Проверьте формат и расширение файла.'
        return
      }
      const photoId = uploaded?.id ?? pending.id
      if (!current.value.question && !await patch('upsertQuestion', {
        topicId: topic.value.id, questionId: newId(), difficulty: current.value.difficulty, slot: current.value.slot, ...finalPayload(),
      })) return
      if (!await patch('setPhoto', { questionId: current.value.question?.id, answer: side === 'answer', photoId, ...changes })) return
    } catch (failure) {
      if (failure instanceof DOMException && failure.name === 'AbortError') return
      error.value = 'Не удалось загрузить вложение. Повторите попытку.'
      return
    } finally {
      saving.value = false
    }
  } else if (Object.keys(changes).length && !await patch('setMediaClips', {questionId: current.value?.question?.id, ...changes})) {
    return
  }
  closeMedia()
}
function clearPendingMedia() {
  if (pendingMedia.value?.file) URL.revokeObjectURL(pendingMedia.value.id)
  pendingMedia.value = undefined
}
function closeMedia() {
  mediaSide.value = null
  clearPendingMedia()
}
onBeforeUnmount(clearPendingMedia)
function openMedia(side: Side) {
  duration.value = undefined
  mediaPosition.value = 0
  resetRanges()
  mediaSide.value = side
}
function pickMedia(accept: string) {
  mediaAccept.value = accept
  if (!mediaInput.value) return
  mediaInput.value.accept = accept
  mediaInput.value.click()
}

async function loadLibrary(offset = libraryOffset.value) {
  libraryRequest?.abort()
  const request = new AbortController()
  libraryRequest = request
  libraryLoading.value = true
  libraryError.value = false
  try {
    const query = showLibrary.value ? 'offset=' + offset : 'ids=' + encodeURIComponent(recent.value.join(','))
    const page = await api<{ drafts: typeof library.value; more: boolean }>('/drafts?' + query,
      undefined, 'GET', { signal: request.signal })
    if (!request.signal.aborted) {
      library.value = page.drafts
      libraryMore.value = page.more
      libraryOffset.value = offset
    }
  } catch {
    if (!request.signal.aborted) libraryError.value = true
  } finally {
    if (libraryRequest === request) {
      libraryLoading.value = false
      libraryRequest = undefined
    }
  }
}
function showSavedPacks() {
  showLibrary.value = !showLibrary.value
  libraryOffset.value = 0
  library.value = []
  void loadLibrary()
}
function changeLibraryPage(direction: number) {
  void loadLibrary(Math.max(0, libraryOffset.value + direction * 20))
}
onMounted(loadLibrary)
onBeforeUnmount(() => {
  window.clearTimeout(timer)
  window.clearTimeout(topicTimer)
  libraryRequest?.abort()
  confirmation.value?.settle(false)
})
watch(() => active, visible => { if (!visible) resolveConfirmation(false) })

async function open(id?: string, imported?: DraftView) {
  saving.value = true
  error.value = ''
  try {
    draft.value = imported ?? (id ? await api<DraftView>('/drafts/' + id) : await api<DraftView>('/drafts', {}))
    topicSave = Promise.resolve(true)
    title.value = draft.value.draft.title
    topicsPerRound.value = draft.value.draft.topicsPerRound
    questionsPerTopic.value = draft.value.draft.questionsPerTopic
    roundCount.value = draft.value.draft.rounds.length
    customRounds.value = ![3, 4, 5].includes(roundCount.value)
    round.value = 0
    showHiddenTopics.value = false
    resetNavigation()
    rememberDraft(draft.value.draftId)
    step.value = Step.Rounds
    if (canEditQuestions.value && draft.value.draft.cursor) {
      selection.value = questionRoot.value
      step.value = Step.Questions
    }
  } catch { error.value = 'Не удалось открыть пак.' }
  finally { saving.value = false }
}

function patch(type: string, payload: object) {
  const target = path.value
  // Read the revision when the edit starts so pending writes from this tab cannot overlap.
  const operation = draftEdits.then(() => applyPatch(target, type, payload))
  draftEdits = operation.then(() => {}, () => {})
  return operation
}

async function applyPatch(target: string, type: string, payload: object) {
  if (!draft.value || target !== path.value) return false
  saving.value = true
  error.value = ''
  try {
    const operation = {
      operationId: newId(), baseRevision: draft.value.revision, type, payload,
    }
    let updated
    try {
      updated = await api<DraftView>(target, operation, 'PATCH')
    } catch (failure) {
      if (failure instanceof ApiError && ![0, 504].includes(failure.status)) throw failure
      updated = await api<DraftView>(target, operation, 'PATCH')
    }
    if (target !== path.value) return false
    draft.value = updated
    return true
  } catch (failure) {
    if (!draft.value || target !== path.value) return false
    const code = failure instanceof ApiError ? failure.code : ''
    if (code === 'CONFIRMATION_REQUIRED' && !('confirm' in payload)) {
      const options = type === 'setRounds'
        ? roundReduction(draft.value, (payload as { count: number }).count)
        : { title: 'Удалить вопрос?', message: 'Вопрос, ответ и их вложения будут удалены из темы.', remove: 'Удалить вопрос' }
      if (await askConfirmation(options)) {
        return await applyPatch(target, type, { ...payload, confirm: true })
      }
    } else if (code === 'FAVORITE_LIMIT') {
      error.value = 'Для избранных тем не хватает мест. Снимите лишние отметки в настройках тем или увеличьте число раундов либо тем в раунде.'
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

function trackTopicSave(operation: Promise<boolean>) {
  const tracked = operation.finally(() => {
    if (topicSave === tracked) topicSave = Promise.resolve(true)
  })
  topicSave = tracked
}

function loadFields() {
  hintInputs.value = [...(current.value?.question?.finalHints ?? (finalEditor.value==='existing' ? finalConfig.value.hints : ['','',''] as const))]
  singleAnswer.value = !!current.value?.question?.singleAnswer
  specialFinal.value = !!current.value?.question?.specialFinal
  prompt.value = current.value?.question?.prompt ?? ''
  answer.value = current.value?.question?.answer ?? ''
  promptExplanation.value = current.value?.question?.promptExplanation ?? ''
  explanation.value = current.value?.question?.explanation ?? ''
  const styles = current.value?.question?.textStyles
  textStyles.value = {
    prompt: styles?.prompt ?? [], answer: styles?.answer ?? [],
    promptExplanation: styles?.promptExplanation ?? [], explanation: styles?.explanation ?? [],
  }
  const quiz = current.value?.question?.quiz
  options.value = quiz ? [...quiz.options] : answer.value ? [answer.value] : []
  correct.value = quiz ? quiz.correct : answer.value ? 0 : null
  dirty.value = false
  autosaveFailed.value = false
  duration.value = undefined
}

function saveQuestion() {
  window.clearTimeout(timer)
  queue = queue.then(async () => {
    while (dirty.value && current.value && topic.value) {
      const savedHints = [...hintInputs.value]
      const savedSingle = singleAnswer.value
      const savedFinal = specialFinal.value
      const savedPrompt = prompt.value
      const savedAnswer = answer.value
      const savedPromptExplanation = promptExplanation.value
      const savedExplanation = explanation.value
      const styles = { ...textStyles.value }
      const quiz = topic.value.quizCount ? { options: [...options.value], correct: correct.value } : undefined
      const questionId = current.value.question?.id ?? newId()
      if (!await patch('upsertQuestion', {
        topicId: topic.value.id, questionId, difficulty: current.value.difficulty, slot: current.value.slot,
        ...finalPayload(), singleAnswer:savedSingle, specialFinal:savedFinal, prompt: savedPrompt, promptExplanation: savedPromptExplanation, answer: savedAnswer, explanation: savedExplanation, quiz,
        textStyles: {
          prompt: trimTextStyles(styles.prompt, savedPrompt),
          answer: trimTextStyles(styles.answer, savedAnswer),
          promptExplanation: trimTextStyles(styles.promptExplanation, savedPromptExplanation),
          explanation: trimTextStyles(styles.explanation, savedExplanation),
        },
      })) { if (!conflict.value) autosaveFailed.value = true; return false }
      if (finalEditor.value==='existing' && savedHints.some((h,i)=>h!==finalConfig.value.hints[i]) &&
          !await patch('setFinalConfig',{...finalConfig.value,hints:savedHints})) {
        autosaveFailed.value=true
        return false
      }
      autosaveFailed.value = false
      dirty.value = savedHints.some((h,i)=>h!==hintInputs.value[i]) || savedSingle !== singleAnswer.value || savedFinal !== specialFinal.value || prompt.value !== savedPrompt || promptExplanation.value !== savedPromptExplanation
        || answer.value !== savedAnswer || explanation.value !== savedExplanation
        || (Object.keys(styles) as TextField[]).some(field => styles[field] !== textStyles.value[field])
        || !!quiz && (quiz.correct !== correct.value || JSON.stringify(quiz.options) !== JSON.stringify(options.value))
    }
    return true
  })
  return queue
}

function scheduleSave() {
  dirty.value = true
  window.clearTimeout(timer)
  timer = window.setTimeout(saveQuestion, 400)
}

async function saveRounds() {
  if (!draft.value) return false
  if (!title.value.trim()) {
    error.value = 'Введите название пака.'
    return false
  }
  if (roundsChanged.value && !await updateRounds()) return false
  if (title.value.trim() !== draft.value.draft.title && !await patch('setInfo', { title: title.value })) return false
  round.value = Math.min(round.value, roundCount.value - 1)
  return true
}

async function go(target: number) {
  if (!draft.value || (saving.value && step.value !== Step.Topics)) return
  if (finalEditor.value && target === wizardStep.value) return leaveFinal()
  if (step.value === Step.Topics && (!await flushTopicNames() || !await compactTopics())) return
  if (step.value === Step.Rounds && target > Step.Rounds && !await saveRounds()) return
  if (step.value === Step.Questions && !await saveQuestion()) return
  const fromChild = !!finalEditor.value
  finalEditor.value = undefined
  if ((target === Step.Questions && !canEditQuestions.value) || (target === Step.Review && !draft.value.themesReady)) {
    error.value = 'Заполните обязательные темы и проверьте, что названия не повторяются.'
    step.value = Step.Topics
    return
  }
  if (target === Step.Review) resetNavigation()
  if (target === Step.Questions) {
    selection.value = questionRoot.value
  }
  error.value = ''
  const leavingFinal = step.value === Step.Final
  step.value = target
  if (fromChild || leavingFinal || target === Step.Final) window.scrollTo(0, 0)
}

async function choose(topicKey: string, index: number) {
  if (!await saveQuestion()) return false
  topicId.value = topicKey
  slotIndex.value = index
  loadFields()
  return true
}

async function setMode(mode: Mode) {
  if (orderingTopics.value || mode === draft.value?.draft.topicMode) return
  orderingTopics.value = true
  try {
    if (await flushTopicNames() && await patch('setTopicMode', { mode })) {
      round.value = 0
      moved.value = undefined
    }
  } finally { orderingTopics.value = false }
}

async function chooseRound(index: number) {
  if (!orderingTopics.value && await flushTopicNames()) {
    round.value = index
    moved.value = undefined
  }
}

interface TopicEdit { topicId: string; roundId: string | null; slot: number; name: string }
const specialTab = ref(false)
const rules = ref<{ doublePoints: boolean; topicId: string; name: string; hidden: boolean; singleAnswer: boolean; favorite: boolean; excludeFromRounds: boolean; quiz: boolean; count: number }>()
function setDraw(choice: 'random' | 'favorite' | 'reserve') {
  if (!rules.value) return
  rules.value.favorite = choice === 'favorite'
  rules.value.excludeFromRounds = choice === 'reserve'
}
const reserveCount = computed(() => pooled.value ? activeTopics.value.filter(t => t.excludeFromRounds).length : 0)
const favoriteCount = computed(() => activeTopics.value.filter(t => t.favorite).length)
const otherFavorites = computed(() => activeTopics.value.filter(t => t.favorite && t.id !== rules.value?.topicId).length)
const favoriteFull = computed(() => pooled.value && otherFavorites.value >= minimumTopics.value)
const favoriteConflict = computed(() => favoriteFull.value && rules.value?.favorite && !rules.value.hidden)
const selectedFavorites = computed(() => otherFavorites.value + Number(!!rules.value?.favorite && !rules.value.hidden && !favoriteConflict.value))
async function openRules(slot: number) {
  if (!await flushTopicNames()) return
  const item = topicSlots.value[slot]
  specialTab.value = false
  if (item) rules.value = { doublePoints: !!item.doublePoints, topicId: item.id, name: item.name, hidden: !!item.hidden,
    favorite: !!item.favorite, excludeFromRounds: !!item.excludeFromRounds, singleAnswer: !!item.singleAnswer, quiz: !!item.quizCount, count: item.quizCount || 4 }
}
async function saveRules() {
  const r = rules.value
  if (!r || saving.value || favoriteConflict.value || r.quiz && (!Number.isInteger(r.count) || r.count < 2 || r.count > 100)) return
  if (await patch('setTopicRules', {topicId: r.topicId, hidden: r.hidden, singleAnswer: r.singleAnswer, doublePoints: r.doublePoints, favorite: pooled.value ? r.favorite : undefined, excludeFromRounds: pooled.value ? r.excludeFromRounds : undefined, quizCount: r.quiz ? r.count : 0})) rules.value = undefined
}
const topicEdits = ref(new Map<number, TopicEdit>())
let topicTimer: number | undefined
const topicNames = computed(() => {
  const positions = new Map<string, number[]>()
  let count = 0
  let eligible = 0
  topicSlots.value.forEach((item, slot) => {
    const name = (topicEdits.value.get(slot)?.name ?? item?.name ?? '').trim().toLowerCase()
    if (!name || item?.hidden) return
    count++
    if (!pooled.value || !item?.excludeFromRounds) eligible++
    const rows = positions.get(name) ?? []
    rows.push(slot + 1)
    positions.set(name, rows)
  })
  const duplicates = [...positions.values()].filter(rows => rows.length > 1).flat()
  return { count, eligible, duplicates }
})

function updateTopic(event: Event, slot: number, item?: Topic) {
  if (!draft.value) return
  const name = (event.target as HTMLInputElement).value
  const previous = topicEdits.value.get(slot)
  const roundId = pooled.value ? item?.roundId ?? null : draft.value.draft.rounds[round.value]
  topicEdits.value.set(slot, { topicId: previous?.topicId ?? item?.id ?? newId(), roundId, slot, name })
  window.clearTimeout(topicTimer)
  topicTimer = window.setTimeout(flushTopicNames, 400)
}

function flushTopicNames(): Promise<boolean> {
  window.clearTimeout(topicTimer)
  if (!topicEdits.value.size) return topicSave
  const operation = topicSave.then(async () => {
    while (topicEdits.value.size) {
      const edits = [...topicEdits.value]
      const saved = new Map(draft.value?.draft.topics.map(item => [item.id, item.name]))
      const topics = edits.map(([, edit]) => edit).filter(edit => (saved.get(edit.topicId) ?? '') !== edit.name)
      if (topics.length && !await patch('upsertTopics', { topics })) return false
      // Keep edits typed while this request was in flight.
      for (const [slot, edit] of edits) {
        if (topicEdits.value.get(slot) === edit) topicEdits.value.delete(slot)
      }
    }
    return true
  })
  trackTopicSave(operation)
  return operation
}

const orderingTopics = ref(false)
const transferId = ref('')
const moved = ref<{ id: string; index: number; message: string }>()
watch([step, path], () => { moved.value = undefined; transferId.value = '' })

async function transferTopic(id: string, toRoundId?: string) {
  if (!draft.value || pooled.value || roundCount.value < 2 || orderingTopics.value || conflict.value) return
  const fromRoundId = draft.value.draft.rounds[round.value]
  if (!toRoundId) {
    if (await flushTopicNames() && step.value === Step.Topics && !pooled.value && !conflict.value &&
        draft.value.draft.rounds[round.value] === fromRoundId && topics.value.some(t => t.id === id)) transferId.value = id
    return
  }
  if (fromRoundId === toRoundId) return
  orderingTopics.value = true
  try {
    if (!await flushTopicNames() || saving.value || step.value !== Step.Topics || pooled.value ||
        draft.value.draft.rounds[round.value] !== fromRoundId) return
    const item = topics.value.find(t => t.id === id)
    const index = draft.value.draft.rounds.indexOf(toRoundId)
    if (!item || index < 0) return
    const sourceSlot = topicSlots.value.indexOf(item)
    const operation = patch('moveTopic', { topicId: id, fromRoundId, toRoundId })
    trackTopicSave(operation)
    if (!await operation) return
    transferId.value = ''
    const missing = difficulties.flatMap((level, i) => {
      const count = draft.value!.roundQuotas[index][i] - item.questions.filter(q => !q.finalHints && q.difficulty === level && complete(q, item)).length
      return count > 0 ? [difficultyLabel[level].toLowerCase() + ' — ' + count] : []
    })
    moved.value = { id, index, message: 'Тема «' + item.name + '» перенесена в раунд ' + (index + 1) + '.'
      + (missing.length && !item.hidden ? ' Осталось заполнить ' + missing.join(', ') + '.' : '') }
    orderingTopics.value = false
    await nextTick()
    let nearest = -1
    topicSlots.value.forEach((topic, slot) => {
      if (!topic && !remainingTopics.value) return
      if (nearest < 0 || Math.abs(slot - sourceSlot) < Math.abs(nearest - sourceSlot)) nearest = slot
    })
    const focusTarget = nearest < 0
      ? document.querySelector<HTMLElement>('.topic-editor-layout .rounds .current')
      : document.getElementById('topic-field-' + nearest)
    focusTarget?.focus({ preventScroll: true })
  } finally { orderingTopics.value = false }
}
async function showMoved() {
  const target = moved.value
  if (!target) return
  await chooseRound(target.index)
  await nextTick()
  document.querySelector<HTMLInputElement>('.topic-slot[data-topic-id="' + target.id + '"] input')?.focus()
}
const topicDrag = useTopicDrag(() => active && step.value === Step.Topics && !!draft.value, async (from, to) => {
  if (orderingTopics.value || conflict.value || !draft.value) return false
  orderingTopics.value = true
  const group = pooled.value ? null : draft.value.draft.rounds[round.value]
  try {
    if (!await flushTopicNames() || saving.value || step.value !== Step.Topics ||
        group !== (pooled.value ? null : draft.value.draft.rounds[round.value])) return false
    const slots = topicSlots.value.map(t => t?.id ?? null)
    if (!slots[from] || to < 0 || to >= slots.length) return false
    if (topicSlots.value[to]?.name.trim()) slots.splice(to, 0, ...slots.splice(from, 1))
    else [slots[from], slots[to]] = [slots[to], slots[from]]
    const operation = patch('reorderTopics', { roundId: group, slots })
    trackTopicSave(operation)
    return await operation
  } finally { orderingTopics.value = false }
}, transferTopic)

async function addTopic() {
  if (!await flushTopicNames() || !draft.value || saving.value || !remainingTopics.value) return
  if (topicSlots.value.length >= topicLimit) {
    document.getElementById('topic-field-' + topicSlots.value.findIndex(item => !item))?.focus()
    return
  }
  const roundId = draft.value.draft.topicMode === 'perRound' ? draft.value.draft.rounds[round.value] : null
  trackTopicSave(patch('upsertTopic', { topicId: newId(), roundId, slot: topicSlots.value.length, name: '' }))
}

function compactTopics() {
  const hasGaps = topicSlots.value.some((item, i) => !item?.name.trim()
    && topicSlots.value.slice(i + 1).some(t => t?.name.trim()))
  const empty = topics.value.some(unusedTopic)
  if (!hasGaps && !empty) return Promise.resolve(true)
  return patch('compactTopics', { roundId: pooled.value ? null : draft.value?.draft.rounds[round.value] })
}
async function topicAction(item: Topic, slot: number) {
  if (!await flushTopicNames() || saving.value) return
  if (item.name.trim()) {
    await patch('upsertTopic', { topicId:item.id, roundId:item.roundId, slot, name:'' })
  } else if (topics.value.length > minimumTopics.value) {
    if (!unusedTopic(item) && !await askConfirmation({ title: 'Удалить тему?', message: 'Настройки и все вопросы этой темы будут удалены.', keep: 'Отмена', remove: 'Удалить' })) return
    await patch('removeTopic', { topicId: item.id, confirm: true })
  }
}
async function toggleTopic(item: Topic) {
  if (await flushTopicNames() && !saving.value) await patch('hideTopic', { topicId:item.id, hidden:!item.hidden })
}
const questionQuota = computed(() => {
  if (!draft.value || !topic.value) return []
  return pooled.value ? draft.value.poolQuota : draft.value.roundQuotas[draft.value.draft.rounds.indexOf(topic.value.roundId ?? '')] ?? []
})
const canRemoveQuestion = computed(() => {
  const card = current.value?.question
  return !finalEditor.value && !!card && slots.value.filter(q => q.difficulty === card.difficulty).length
    > (questionQuota.value[difficulties.indexOf(card.difficulty)] ?? 0)
})
async function addQuestion(difficulty: Difficulty) {
  if (!topic.value || !await saveQuestion()) return
  const slot = slots.value.filter(s => s.difficulty === difficulty).length
  const id = newId()
  if (await patch('upsertQuestion', { topicId:topic.value.id, questionId:id, difficulty, slot })) {
    await choose(topic.value.id, slots.value.findIndex(s => s.question?.id === id))
  }
}
async function removeQuestion() {
  const card = current.value?.question
  if (!card || !topic.value || !await saveQuestion()) return
  const index = slotIndex.value
  if (await patch('removeQuestion', { questionId: card.id })) {
    await choose(topic.value.id, Math.min(index, slots.value.length - 1))
  }
}
const roundCards = computed(() => (draft.value?.draft.rounds ?? []).map(id => {
  const items = availableTopics.value.filter(t => t.roundId === id)
  const names = items.filter(t => !t.hidden && t.name.trim()).map(t => t.name.trim())
  const total = Math.max(topicsPerRound.value, items.filter(t => !t.hidden).length)
  return { id, names, total, named: names.length }
}))
const roundQuestionProgress = computed(() => roundCards.value.map(card => {
  const items = roundTopics(card.id).filter(t => t.name.trim())
  const ratios = items.map(item => topicProgress(item).ratio)
  const ready = ratios.filter(n => n === 1).length
  const names = showHiddenTopics.value ? availableTopics.value.filter(t => t.roundId === card.id && t.name.trim()).map(t => t.name.trim()) : card.names
  return { ...card, names, ready, done: ready === card.total, ratio: ratios.reduce((sum, n) => sum + n, 0) / card.total }
}))
const mediaLabels = { audio: 'Аудио', video: 'Видео', photo: 'Фото' }
function questionMedia(item: Topic) {
  const prompt = { audio: 0, video: 0, photo: 0 }
  const answer = { audio: 0, video: 0, photo: 0 }
  // Older packs may omit the MIME type for a photo.
  const kindOf = (mime?: string | null) =>
    mime?.startsWith('audio/') ? 'audio' : mime?.startsWith('video/') ? 'video' : 'photo'
  for (const question of item.questions) {
    if (question.promptPhoto) prompt[kindOf(question.promptMime)]++
    if (question.answerPhoto) answer[kindOf(question.answerMime)]++
  }
  return (['audio', 'video', 'photo'] as const).flatMap(kind => {
    const sides = []
    if (prompt[kind]) sides.push('В вопросах (' + prompt[kind] + ')')
    if (answer[kind]) sides.push('В ответах (' + answer[kind] + ')')
    return sides.length ? [{ kind, label: [mediaLabels[kind], ...sides].join(' · ') }] : []
  })
}
const topicCards = computed(() => topics.value.filter(item => (showHiddenTopics.value || !item.hidden) && (item.name.trim() || item.questions.length)).map(item => ({
  ...topicProgress(item), media: questionMedia(item),
})))
function topicProgress(item: Topic) {
  const cards = slotsFor(item)
  const ready = cards.filter(s => complete(s.question, item)).length
  return { item, ready, total: cards.length, done: !item.hidden && cards.length > 0 && ready === cards.length, ratio: cards.length ? ready / cards.length : 0 }
}

function photoPath(id: string) {
  return '/api/v1' + path.value + '/assets/' + id
}

async function readMedia(file: Blob) {
  // Storage validates the container even when this browser cannot preview its tracks.
  if (file.type === 'video/x-matroska') {
    if (file.size > 250 * 1024 * 1024) throw new Error('Media size')
    return
  }
  if (file.type.startsWith('image/')) {
    if (file.size > 8 * 1024 * 1024) throw new Error('Image size')
    const image = new Image()
    const source = URL.createObjectURL(file)
    let timer: number | undefined
    try {
      image.src = source
      await Promise.race([
        image.decode(),
        new Promise<never>((_, reject) => { timer = window.setTimeout(reject, 8000) }),
      ])
    } finally {
      window.clearTimeout(timer)
      image.removeAttribute('src')
      URL.revokeObjectURL(source)
    }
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

async function attachSelectedMedia(event: Event) {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file || !mediaSide.value || mediaBusy.value) return
  readingMedia.value = true
  error.value = ''
  try {
    const extension = file.name.split('.').at(-1)?.toLowerCase() ?? ''
    const mime = Object.hasOwn(mediaByExtension, extension) ? mediaByExtension[extension]
      : /^(video|application)\/(x-)?matroska$/.test(file.type) ? 'video/x-matroska' : file.type
    // File pickers can report an empty or generic MIME. Slice shares the underlying bytes.
    const preview = mime === file.type ? file : file.slice(0, file.size, mime)
    await readMedia(preview)
    clearPendingMedia()
    pendingMedia.value = { file, mime, id: URL.createObjectURL(preview) }
  } catch {
    error.value = 'Выберите читаемое изображение, аудио или видео. Пределы: фото — 8 МиБ, запись — 250 МиБ.'
  } finally {
    readingMedia.value = false
  }
}

async function uploadMedia(file: File) {
  const controller = new AbortController()
  mediaUpload.value = controller
  const operationId = newId()
  diagnostic('media.upload_started', { operationId, bytes: file.size })
  try {
    const result = await withRequestDeadline(async signal => {
      const response = await fetch('/api/v1' + path.value + '/assets', {
        method: 'POST', body: file, signal,
        headers: { 'X-SelfGame-Operation': operationId, 'X-SelfGame-Page': pageId },
      })
      if (!response.ok) {
        const body = await response.json().catch(() => null)
        throw new ApiError(response.status, body?.error?.code ?? 'UPLOAD_FAILED')
      }
      return await response.json() as { id: string; mime: string }
    }, { signal: controller.signal, timeoutMs: archiveTimeoutMs })
    diagnostic('media.uploaded', { operationId, bytes: file.size, mime: result.mime })
    return result
  } catch (failure) {
    diagnostic(controller.signal.aborted ? 'media.upload_cancelled' : 'media.upload_failed', { operationId, code: failure instanceof ApiError ? failure.code : undefined })
    throw failure
  } finally {
    mediaUpload.value = undefined
  }
}

const questionEditor = ref<HTMLElement>()
const changingMedia = ref(false)
function mediaPositions() {
  const editor = questionEditor.value
  if (!editor) return []
  // A second swap can start while the previous transition is still running.
  for (const animation of editor.getAnimations({ subtree: true })) {
    if (animation.id === 'media-swap') animation.cancel()
  }
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return []
  const root = editor.getBoundingClientRect()
  return Array.from(editor.querySelectorAll<HTMLElement>('.attachment-tile'), tile => {
    const box = tile.getBoundingClientRect()
    return { tile, x: box.left - root.left, y: box.top - root.top, width: box.width }
  })
}

function animateSwap(before: ReturnType<typeof mediaPositions>) {
  if (!before.length || !active) return
  const after = mediaPositions()
  if (before.length !== after.length) return
  after.reverse().forEach(({ tile, x, y, width }, i) => {
    const from = before[i]
    if (!width || !from.width) return
    const dx = from.x - x, dy = from.y - y
    const bend = after.length > 1 ? Math.sign(dy) * 12 : 0
    tile.animate([
      { transform: `translate(${dx}px,${dy}px) scaleX(${from.width / width})`, opacity: .55 },
      { transform: `translate(${dx / 2 + bend}px,${dy / 2}px) scaleX(${(1 + from.width / width) / 2})`, borderColor: '#939eff', opacity: .9 },
      { transform: 'none', opacity: 1 },
    ], { id: 'media-swap', duration: 360, easing: 'cubic-bezier(.22,.65,.25,1)' })
  })
}
const draggingMedia = ref<Side>()
const mediaOver = ref<Side>()
const bothMedia = computed(() => !!current.value?.question?.promptPhoto && !!current.value.question.answerPhoto)
async function changeMedia(action: Side | 'swap') {
  const questionId = current.value?.question?.id
  if (!questionId || saving.value || changingMedia.value) return
  changingMedia.value = true
  try {
    if (!await saveQuestion() || current.value?.question?.id !== questionId) return
    if (action !== 'swap') {
      await patch('setPhoto', { questionId, answer: action === 'answer', photoId: null })
      return
    }
    const before = mediaPositions()
    if (!await patch('swapMedia', { questionId })) return
    await nextTick()
    if (current.value?.question?.id === questionId) animateSwap(before)
  } finally { changingMedia.value = false }
}

const savePicker = (window as Window & { showSaveFilePicker?: (options: object) => Promise<SaveHandle> }).showSaveFilePicker
const archive = ref<ArchiveJob>()
const minimized = ref(false)
const archiveBusy = computed(() => archive.value?.state === 'running')
const picking = ref(false)
let operation: AbortController | undefined
const retryArchive = ref<() => void>()
let archiveKey = 0

function warnBeforeLeaving(event: BeforeUnloadEvent) {
  event.preventDefault()
  event.returnValue = true
}
watch(archiveBusy, busy => {
  if (busy) window.addEventListener('beforeunload', warnBeforeLeaving)
  else window.removeEventListener('beforeunload', warnBeforeLeaving)
})
onBeforeUnmount(() => {
  operation?.abort()
  window.removeEventListener('beforeunload', warnBeforeLeaving)
})
watch(() => active, visible => { if (!visible && archive.value) minimized.value = true })

function clearArchive() {
  archive.value = undefined
  retryArchive.value = undefined
}

function showExistingArchive() {
  if (picking.value) return true
  if (!archiveBusy.value) return false
  minimized.value = false
  return true
}

function startArchive(kind: ArchiveJob['kind'], name: string, total = 0, id = newId()) {
  operation = new AbortController()
  archiveKey++
  minimized.value = !active
  retryArchive.value = undefined
  const successMotion = (['relay', 'tear', 'seal'] as const)[Math.floor(Math.random() * 3)]
  archive.value = { id, kind, name, successMotion, stage: 0, state: 'running', summary: '', bytes: 0, total, error: '' }
  diagnostic('archive.started', { operationId: id, kind, total })
  return { job: archive.value, signal: operation.signal }
}

function archiveFailure(job: ArchiveJob, signal: AbortSignal, failure: unknown) {
  diagnostic(signal.aborted ? 'archive.cancelled' : 'archive.failed', {
    operationId: job.id, kind: job.kind, stage: job.stage, bytes: job.bytes, total: job.total,
    code: failure instanceof ApiError ? failure.code : undefined,
    status: failure instanceof ApiError ? failure.status : undefined,
    error: failure instanceof Error ? failure.name : undefined,
  })
  if (signal.aborted) {
    job.state = 'cancelled'
    retryArchive.value = undefined
    minimized.value = true
    return
  }
  job.state = 'error'
  if (failure instanceof ApiError && failure.status === 409) {
    job.error = 'Версия пака изменилась. Проверьте правки и запустите новый экспорт.'
    retryArchive.value = undefined
  } else if (failure instanceof ApiError && failure.code === 'REQUEST_TIMEOUT') {
    job.error = 'Сервер не ответил вовремя. Проверьте подключение и повторите попытку.'
  } else if (job.kind === 'import' && failure instanceof ApiError && [413, 422].includes(failure.status)) {
    job.error = failure.status === 413 ? 'Архив слишком большой.' : 'Выберите ZIP пака из конструктора.'
    retryArchive.value = undefined
  } else {
    job.error = job.kind === 'export' ? 'Не удалось сохранить архив. Проверьте доступ к папке и подключение.' : 'Не удалось открыть архив. Проверьте подключение и файл.'
  }
}

const exportMode = ref<ExportMode>('draft')
const openingGame = ref(false)
const archiveSummary = computed(() => {
  if (!draft.value) return ''
  const pack = draft.value.draft
  const rounds = quantity(pack.rounds.length, 'раунд', 'раунда', 'раундов')
  if (exportMode.value === 'game') {
    return [rounds, topicLabel(draft.value.playableCount ?? 0)].join(' · ')
  }
  const topics = [...pack.topics, ...pack.warmup.topics]
  const count = topics.reduce((sum, topic) => sum + topic.questions.length, pack.finalTopic?.questions.length ?? 0)
  return [rounds, topicLabel(topics.length), questionLabel(count)].join(' · ')
})

function saveArchive(mode: ExportMode = 'draft') {
  if (showExistingArchive() || !draft.value || (saving.value && step.value !== Step.Topics)) return
  clearArchive()
  exportMode.value = mode
  exportOpen.value = true
}

async function flushArchiveEdits() {
  if (!draft.value) return false
  if (step.value === Step.Topics && !await flushTopicNames()) return false
  if (!await saveQuestion()) return false
  if (step.value === Step.Rounds && title.value.trim() !== draft.value.draft.title &&
      !await patch('setInfo', { title: title.value })) return false
  if (step.value === Step.Rounds && roundsChanged.value && !await updateRounds()) return false
  await draftEdits
  return true
}

async function playDraft() {
  if (!draft.value?.playableCount || openingGame.value || saving.value) return
  const target = path.value
  const operationId = newId()
  openingGame.value = true
  diagnostic('draft.play_started', { operationId })
  try {
    if (!await flushArchiveEdits() || !draft.value || target !== path.value) {
      diagnostic('draft.play_cancelled', { operationId, stage: 'saving_edits' })
      return
    }
    const view = await api<Snapshot>(target + '/play', { revision: draft.value.revision }, 'POST',
      { timeoutMs: 140000, operationId })
    diagnostic('draft.play_ready', { operationId, revision: view.revision })
    emit('play', view)
  } catch (failure) {
    const code = failure instanceof ApiError ? failure.code : undefined
    diagnostic('draft.play_failed', { operationId, code })
    error.value = code === 'GAME_ACTIVE' ? 'Партия уже идёт. Завершите её перед сменой пака.'
      : code === 'PACK_INCOMPLETE' ? 'Для игры пока недостаточно готовых тем.'
      : code === 'REVISION_CONFLICT' ? 'Версия пака изменилась. Проверьте правки и повторите.'
      : code === 'ASSET_NOT_FOUND' || code === 'UNSUPPORTED_MEDIA' || code === 'MEDIA_CORRUPT' ? 'Не удалось открыть одно из вложений. Проверьте медиа в конструкторе.'
      : 'Не удалось открыть пак в игре. Проверьте соединение и повторите.'
  } finally { openingGame.value = false }
}

async function writeArchive(filename: string, quality: MediaQuality) {
  if (showExistingArchive() || !draft.value || (saving.value && step.value !== Step.Topics)) return
  error.value = ''
  const target = path.value
  const mode = exportMode.value
  let handle: SaveHandle | undefined
  picking.value = true
  try {
    handle = await savePicker?.call(window, {
      suggestedName: filename,
      types: [{ description: 'Архив пака', accept: { 'application/zip': ['.zip'] } }],
    })
  } catch (failure) {
    if (failure instanceof DOMException && failure.name === 'AbortError') {
      if (cover.value) void cover.value.dismiss()
      else exportOpen.value = false
      return
    }
    if (!(failure instanceof DOMException && failure.name === 'SecurityError')) {
      exportOpen.value = false
      error.value = 'Не удалось выбрать место сохранения.'
      return
    }
  } finally { picking.value = false }

  if (target !== path.value) {
    exportOpen.value = false
    return
  }
  const { job, signal } = startArchive('export', handle?.name || filename)
  // Mount the destination before removing the cover so both rectangles are measurable.
  await nextTick()
  exportOpen.value = false
  try {
    if (!await flushArchiveEdits() || !draft.value) return clearArchive()
    throwIfAborted(signal)
    if (target !== path.value) return clearArchive()
    const revision = draft.value.revision
    const summary = archiveSummary.value
    // Do not read mutable editor state after capturing this revision, including on retry.
    async function runExport(current: ArchiveJob, controller: AbortSignal) {
      current.summary = summary
      retryArchive.value = () => {
        const next = startArchive('export', current.name)
        void runExport(next.job, next.signal)
      }
      try {
        await exportZip(current, target, revision, mode, quality, handle, controller)
        retryArchive.value = undefined
      }
      catch (failure) { archiveFailure(current, controller, failure) }
    }
    await runExport(job, signal)
  } catch (failure) { archiveFailure(job, signal, failure) }
}

async function readArchive(file: File, operationId = newId()) {
  if (showExistingArchive()) return
  error.value = ''
  const { job, signal } = startArchive('import', file.name, file.size, operationId)
  retryArchive.value = () => void readArchive(file, operationId)
  try {
    const imported = await importZip(file, job, signal)
    throwIfAborted(signal)
    job.stage = 2
    diagnostic('archive.imported', { operationId: job.id, bytes: file.size })
    job.summary = imported.draft.title
    retryArchive.value = undefined
    // A package opened while the upload was minimized must stay in the editor.
    if (active && !minimized.value && !draft.value && !saving.value) {
      await open(undefined, imported)
      clearArchive()
    } else {
      rememberDraft(imported.draftId)
      if (!draft.value) void loadLibrary(0)
      job.state = 'done'
    }
  } catch (failure) { archiveFailure(job, signal, failure) }
}

function importArchive(event: Event) {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (file) void readArchive(file)
}

async function close() {
  if (!draft.value) return
  if (step.value === Step.Rounds && (title.value.trim() !== draft.value.draft.title ||
      roundsChanged.value) && !await saveRounds()) return
  if (step.value === Step.Topics && !await flushTopicNames()) return
  if (step.value === Step.Questions && !await saveQuestion()) return
  draft.value = undefined
  resetNavigation()
  await loadLibrary()
}
</script>

<template>
  <UiToast v-if="active && moved && !error" :message="moved.message" @close="moved = undefined">
    <button @click="showMoved">Перейти</button>
  </UiToast>
  <UiToast v-if="active && error" :persistent="autosaveFailed && dirty"
    :message="autosaveFailed && dirty ? error + ' Введённое осталось в форме.' : error" @close="error = ''">
    <template v-if="autosaveFailed && dirty" #default>
      <button @click="autosaveFailed = false; saveQuestion()">Повторить сохранение</button>
    </template>
  </UiToast>
  <section v-if="!draft" class="builder workspace" :class="{ 'matrix-pool-screen': step === Step.Review && matrix && pooled }">
    <h1>Конструктор паков</h1>
    <div class="routes">
      <button class="route-create" :disabled="saving" @click="open()"><UiIcon name="plus"/><strong>Создать пак</strong><span>Настроить раунды, темы и вопросы&nbsp;→</span></button>
      <button :disabled="saving" @click="showExistingArchive() || archiveInput?.click()"><UiIcon name="upload"/><strong>Открыть ZIP</strong><span>Продолжить работу с архивом&nbsp;→</span></button>
    </div>
    <input ref="archiveInput" type="file" accept=".zip,application/zip" hidden @change="importArchive">
    <div class="section-heading"><h2>{{ showLibrary ? 'Все сохранённые паки' : 'Недавние черновики' }}</h2><button v-if="!showLibrary && visibleLibrary.length" @click="clearRecent">Очистить список</button></div>
    <ul class="draft-library">
      <li v-for="item in visibleLibrary" :key="item.id"><strong>{{ item.title || 'Без названия' }}</strong><small v-if="item.rounds">Раундов · {{ item.rounds }}</small><div v-if="item.progress" class="draft-mini"><small>{{ item.progress.ready }} из {{ item.progress.required }}</small><progress aria-label="Готовые вопросы" :value="item.progress.ready" :max="item.progress.required"></progress></div><button :disabled="saving" @click="open(item.id)">Открыть ↗</button></li>
    </ul>
    <p v-if="libraryLoading" class="muted" role="status">Загружаем список…</p>
    <UiToast v-else-if="active && libraryError" require-action message="Не удалось открыть список паков."><button @click="loadLibrary()">Обновить</button></UiToast>
    <p v-else-if="!visibleLibrary.length" class="muted">Черновиков пока нет.</p>
    <template v-if="showLibrary && (libraryOffset || libraryMore)">
      <button class="library-link" :disabled="libraryLoading || !libraryOffset" @click="changeLibraryPage(-1)">Назад</button>
      <button class="library-link" :disabled="libraryLoading || !libraryMore" @click="changeLibraryPage(1)">Далее</button>
    </template>
    <button class="library-link" @click="showSavedPacks">{{ showLibrary ? '← Недавние черновики' : 'Все сохранённые паки →' }}</button>
  </section>
  <section v-else class="builder workspace" :class="{ 'matrix-pool-screen': step === Step.Review && matrix && pooled }">
    <button type="button" class="library-link" :disabled="saving && step !== Step.Topics" @click="close">← К списку паков</button>
    <nav class="steps wizard-steps" aria-label="Шаги конструктора">
      <button v-for="(label, index) in stages" :key="label" :class="{ current: index === wizardStep, done: index < wizardStep }"
        :aria-current="index === wizardStep ? 'step' : undefined"
        :disabled="(saving && step !== Step.Topics) || (index === Step.Review && step !== Step.Review && !(step === Step.Questions && selection === questionRoot)) || (index === Step.Questions && !canEditQuestions) || (index === Step.Review && !draft.themesReady) || (index > Step.Rounds && !title.trim())" @click="go(index)">
        <span class="step-number">{{ index < wizardStep ? '✓' : index + 1 }}</span>{{ label }}
      </button>
    </nav>
    <div class="builder-head">
      <button class="icon-button" aria-label="Назад" :disabled="saving && step !== Step.Topics" @click="back"><UiIcon name="back"/></button>
      <div class="builder-heading">
        <h1>{{ builderTitle }}</h1>
        <p v-if="step === Step.Review && matrix" class="muted matrix-caption">{{ draft.draft.title }} · {{ draft.progress.ready }} из {{ draft.progress.required }} готовы</p>
      </div>
      <div v-if="step === Step.Topics" class="segmented topic-mode">
        <button :aria-pressed="draft.draft.topicMode === 'perRound'" @click="setMode('perRound')">По раундам</button>
        <button :aria-pressed="draft.draft.topicMode === 'sharedPool'" @click="setMode('sharedPool')">Общий пул</button>
      </div>
      <button v-if="step === Step.Review && matrix" class="matrix-filter" :aria-pressed="matrixOnlyIssues" @click="matrixOnlyIssues = !matrixOnlyIssues">Только с пропусками</button>
      <div class="builder-archive-tools">
        <button v-if="step === Step.Questions && !selection && current && !finalEditor" class="icon-button question-gear" type="button"
          aria-label="Настройки вопроса" title="Настройки вопроса" :disabled="saving"
          :class="{ configured: topic?.singleAnswer || singleAnswer || specialFinal }"
          @click="openQuestionOptions"><UiIcon name="settings"/></button>
        <button v-if="step === Step.Topics || step === Step.Questions && selection === 'topic'" class="icon-button hidden-topics-button" type="button"
          aria-label="Отображать скрытые темы" :aria-pressed="showHiddenTopics"
          :title="showHiddenTopics ? 'Убрать скрытые темы из списка' : 'Отображать скрытые темы'"
          @click="toggleHiddenTopics"><UiIcon :name="showHiddenTopics ? 'eye' : 'eyeOff'"/></button>
        <button class="icon-button archive-button" type="button" :disabled="saving && step !== Step.Topics" title="Сохранить архив…" aria-label="Сохранить архив…" @click="saveArchive()"><UiIcon name="download"/></button>
      </div>
    </div>
    <form v-if="step === Step.Rounds" class="edit" @submit.prevent="go(Step.Final)">
      <label>Название пака<input v-model="title" required maxlength="120" placeholder="Вечер викторин"></label>
      <div><label>Количество раундов</label><div class="round-options" aria-label="Количество раундов">
        <button v-for="n in [3, 4, 5]" :key="n" type="button" :disabled="saving" :class="{ current: !customRounds && n === roundCount }"
          :aria-pressed="!customRounds && n === roundCount" @click="roundCount = n; customRounds = false">
          <strong>{{ n }}</strong><small>{{ topicLabel(n * topicsPerRound) }} · {{ questionLabel(n * topicsPerRound * questionsPerTopic) }}</small>
        </button>
        <button type="button" :disabled="saving" :class="{ current: customRounds }" :aria-pressed="customRounds" @click="customRounds = true">
          <strong>Своё</strong><small>От 1 до 20 раундов</small>
        </button>
      </div></div>
      <label v-if="customRounds">Число раундов<input v-model.number="roundCount" :disabled="saving" type="number" required min="1" max="20"></label>
      <section class="size-ticket">
        <div class="size-options">
          <div class="round-size">
            <strong id="round-size-label"><UiIcon name="list"/>Тем в раунде</strong>
            <div class="segmented" role="group" aria-labelledby="round-size-label">
              <button v-for="size in [2, 3, 4, 5, 6]" :key="size" type="button" :aria-pressed="topicsPerRound === size"
                :disabled="saving" @click="topicsPerRound = size">{{ size }}</button>
            </div>
          </div>
          <div class="round-size">
            <strong id="question-size-label"><UiIcon name="grid"/>Вопросов в теме</strong>
            <div class="segmented" role="group" aria-labelledby="question-size-label">
              <button v-for="size in [3, 4, 5, 6, 7]" :key="size" type="button" :aria-pressed="questionsPerTopic === size"
                :disabled="saving" @click="questionsPerTopic = size">{{ size }}</button>
            </div>
          </div>
        </div>
        <div class="size-stub" aria-live="polite">
          <div><strong>Поле раунда</strong><small>{{ topicsPerRound }} × {{ questionsPerTopic }}</small></div>
          <RoundGrid :rows="topicsPerRound" :columns="questionsPerTopic"/>
          <small>{{ questionLabel(topicsPerRound * questionsPerTopic) }} за раунд</small>
        </div>
      </section>
      <div class="size-footer">
        <button v-if="draft.playableCount" type="button" :disabled="openingGame || saving" @click="playDraft">
          {{ openingGame ? 'Подготавливаем лобби…' : 'Открыть в игре' }}
        </button>
        <button class="primary next-rounds" :disabled="saving">Перейти к финалу →</button>
      </div>
    </form>
    <div v-else-if="step === Step.Final" class="edit">
      <section class="final-block" aria-labelledby="final-heading">
        <div class="final-rules">
          <strong id="final-heading"><UiIcon name="star"/>Финал</strong>
          <div class="segmented final-modes" role="group" aria-label="Режим финала">
            <button v-for="(label,mode) in finalModes" :key="mode" type="button" :aria-pressed="finalConfig.mode===mode"
              :disabled="saving" @click="saveFinal(mode,mode==='hints' && finalConfig.source==='reserve' && !selectedFinal ? 'pack' : finalConfig.source)">{{ label }}</button>
          </div>
          <p class="final-description">{{ finalDescriptions[finalConfig.mode] }}</p>
          <div v-if="finalConfig.mode === 'hints'" class="final-timeline" aria-label="Множитель ставки">
            <div v-for="(factor,i) in ['2,5','2','1,5','1']" :key="factor">
              <b>×{{ factor }}</b><small>{{ i ? i*15+' с' : 'Старт' }}</small>
            </div>
          </div>
        </div>
        <div class="size-stub final-question">
          <div class="final-label">
            <strong id="final-source-label">Финальный вопрос</strong>
            <small v-if="finalSource==='topics'">Готово финальных карточек · {{ readyFinals }} из {{ activeTopics.length }}</small>
            <small v-else-if="finalSource==='pack' || finalSource==='existing'" :class="{good:finalReady(finalCard)}">
              <UiIcon v-if="finalReady(finalCard)" name="completed"/>
              {{ !finalCard?.prompt.trim() || !finalCard.answer.trim() ? 'Заполните вопрос и ответ' :
                !finalQuestionComplete(finalCard) ? 'Проверьте варианты ответа' :
                finalConfig.mode==='hints' ? finalHintCount+' из 3 подсказок' : 'Вопрос готов' }}
            </small>
          </div>
          <div role="group" class="segmented final-sources" aria-labelledby="final-source-label">
            <button v-for="(label,source) in finalSources" :key="source" type="button" :aria-pressed="finalSource===source"
              :disabled="saving" @click="selectSource(source)">{{ label }}</button>
            <button v-if="selectedFinal" type="button" :aria-pressed="finalSource==='existing'" :disabled="saving" @click="saveFinal(finalConfig.mode,'reserve')">Из карточки</button>
          </div>
          <template v-if="finalSource==='pack' || finalSource==='existing'">
            <p class="final-prompt">{{ finalSummary }}</p>
            <button type="button" class="primary inline-icon final-edit" :disabled="saving" @click="editFinal(finalSource)"><UiIcon name="edit"/>Настроить вопрос</button>
          </template>
          <p v-else-if="finalSource==='topics'" class="final-description">На шаге «Вопросы» откройте тему и выберите «Финал». В отбор попадут готовые темы с заполненной карточкой{{ finalConfig.mode==='hints' ? ' и тремя подсказками' : '' }}.</p>
          <p v-else-if="finalSource==='unset'" class="final-description">Для трёх подсказок выберите «Один на пак» или «По темам». Для случайного вопроса можно перейти к классическому финалу.</p>
          <p v-else class="final-description">После выбора темы игра возьмёт случайный сложный вопрос из резерва.</p>
        </div>
      </section>
      <div class="size-footer">
        <small>В каждой теме нужны ещё 2 сложных вопроса в резерв.<br>Финал можно отключить в настройках лобби.</small>
        <button class="primary next-final" :disabled="saving" @click="go(Step.Topics)">Перейти к темам →</button>
      </div>
    </div>
    <div v-else-if="step === Step.Topics" class="edit topic-step">
      <div class="topic-layout topic-editor-layout">
        <nav v-if="!pooled" class="rounds" aria-label="Раунды">
          <button v-for="(card, i) in roundCards" :key="card.id" :data-round-id="card.id" :class="{ current: i === round }" @click="chooseRound(i)">
            Раунд {{ i + 1 }} <small>{{ card.named }}/{{ card.total }}</small>
            <span class="topic-progress" :class="{ empty: !card.named, full: card.named === card.total }" aria-hidden="true"><i :style="{ width: card.named / card.total * 100 + '%' }"/></span>
          </button>
        </nav>
        <section class="builder-panel topic-panel" :key="round + draft.draft.topicMode">
          <div class="section-heading" :class="{ 'pool-heading': pooled }">
            <h2 v-if="pooled">Общий пул <span><i>· </i>{{ topicNames.count }} из {{ Math.max(minimumTopics + reserveCount, activeTopics.length) }}</span></h2>
            <h2 v-else>Раунд {{ round + 1 }}</h2>
            <small v-if="pooled" class="favorite-count">Избранное <span><i>· </i>{{ favoriteCount }} из {{ minimumTopics }}</span></small>
            <button @click="pasteOpen = true">Вставить список…</button>
          </div>
          <p v-if="reserveCount" class="distribution-preview" role="status">
            Вне раундов · {{ reserveCount }}. Для поля доступно {{ topicNames.eligible }}, нужно минимум {{ minimumTopics }}.
          </p>
          <p v-if="topicNames.duplicates.length" class="distribution-preview" role="status">
            Повторяются названия в строках {{ topicNames.duplicates.join(', ') }}. Переименуйте темы перед проверкой пака.
          </p>
          <p v-if="!remainingTopics" class="distribution-preview muted">В паке уже 200 тем. Чтобы добавить тему, освободите место.</p>
          <div class="topic-grid" :class="{ pool: pooled }" :inert="orderingTopics">
            <div v-for="(item, slot) in topicSlots" v-show="showHiddenTopics || !item?.hidden" :key="slot" class="topic-slot" :data-slot="slot" :data-topic-id="item?.id ?? topicEdits.get(slot)?.topicId">
              <div class="topic-number">
                <button type="button" class="topic-grip" :disabled="!(topicEdits.get(slot)?.name ?? item?.name ?? '').trim()"
                  :aria-label="'Переместить тему ' + (slot + 1)" title="Перетащите тему или используйте стрелки для смены порядка"
                  @click="($event.detail === 0) && transferTopic(item?.id ?? topicEdits.get(slot)?.topicId ?? '')" @pointerdown="topicDrag.start($event, slot)" @keydown="topicDrag.key($event, slot)"><UiIcon name="grip"/></button>
                <label :for="'topic-field-' + slot">Тема {{ slot + 1 }} <span v-if="pooled && item?.favorite && !item.hidden" class="favorite-star" title="Избранное" aria-label="Избранное">★</span><span v-if="pooled && item?.excludeFromRounds && !item.hidden" class="reserve-mark">Вне раундов</span></label>
              </div>
              <div class="topic-input topic-controls" :class="{ 'topic-hidden':item?.hidden }">
                <button v-if="item && (topicEdits.get(slot)?.name ?? item.name).trim()" type="button" class="topic-eye" :title="item.hidden ? 'Показать тему' : 'Скрыть тему'" :aria-label="item.hidden ? 'Показать тему' : 'Скрыть тему'" @click="toggleTopic(item)"><UiIcon :name="item.hidden ? 'eyeOff' : 'eye'"/></button>
                <input :id="'topic-field-' + slot" :value="topicEdits.get(slot)?.name ?? item?.name ?? ''" :placeholder="item && !unusedTopic(item) && !item.name ? 'Без названия' : undefined"
                  :disabled="!item && !topicEdits.has(slot) && !remainingTopics" :aria-invalid="topicNames.duplicates.includes(slot + 1)" maxlength="120" @input="updateTopic($event, slot, item)">
                <button v-if="(topicEdits.get(slot)?.name ?? item?.name ?? '').trim()" type="button" class="topic-gear" :aria-label="'Настройки темы ' + (slot + 1)" title="Настройки темы" @click="openRules(slot)"><UiIcon name="settings"/></button>
                <button v-if="item && (item.name || topics.length > minimumTopics)" type="button" class="entry-cross" :class="{ 'remove-entry': !item.name }" :aria-label="item.name ? 'Очистить название' : 'Удалить тему'" :title="item.name ? 'Очистить название' : 'Удалить тему'" @click="topicAction(item, slot)"><UiIcon name="close"/></button>
              </div>
            </div>
            <div class="topic-add-slot">
              <div v-if="remainingTopics && topicSlots.length < topicLimit" class="topic-number" id="next-topic-number">
                <span>Тема {{ topicSlots.length + 1 }}</span>
              </div>
              <button type="button" class="add-topic" :aria-describedby="remainingTopics && topicSlots.length < topicLimit ? 'next-topic-number' : undefined" :disabled="!remainingTopics || orderingTopics" @click="addTopic">{{ pooled ? '+ Добавить ещё тему' : '+ Запасная тема' }}</button>
            </div>
          </div>
        </section>
      </div>
      <aside class="topic-sidebar" :aria-label="pooled ? 'Как работает общий пул' : 'Как устроены раунды'">
        <div class="builder-panel topic-guide">
          <template v-if="pooled">
            <section>
              <h3>Для запуска</h3>
              <p>Минимум <strong>{{ topicLabel(minimumTopics) }}</strong> без повторов. На каждый раунд нужно <strong>{{ topicLabel(topicsPerRound) }}</strong>. При загрузке в игру незаполненные темы скроются.</p>
            </section>
            <section>
              <h3>В игре</h3>
              <p>Темы распределяются <strong>случайно</strong>. Избранные обязательно попадут на поле. Темы с отметкой «Вне раундов» доступны только для разминки и финала.</p>
            </section>
            <section>
              <h3>При переходе к раундам</h3>
              <p v-if="draft.automaticDistribution">Темы распределятся по порядку списка. Остаток достанется первым раундам.</p>
              <p v-else>Сохранится текущая раскладка. Если изменить состав или порядок пула, темы распределятся заново.</p>
              <ol class="guide-values">
                <li v-for="(size, i) in draft.roundSizes" :key="i">Раунд {{ i + 1 }} <b>{{ topicLabel(size) }}</b></li>
              </ol>
            </section>
          </template>
          <template v-else>
            <section>
              <h3>Для запуска</h3>
              <p>В каждом раунде нужно минимум <strong>{{ topicLabel(topicsPerRound) }}</strong> с разными названиями. Если готовых тем больше, игра выберет их случайно <strong>внутри раунда</strong>.</p>
            </section>
            <section>
              <h3>{{ roundCount > 1 ? 'Перенос между раундами' : 'Порядок тем' }}</h3>
              <p v-if="roundCount > 1">Потяните за шесть точек и отпустите тему <strong>на вкладке раунда</strong>. Можно и просто нажать на точки и выбрать раунд.</p>
              <p v-else>Перетащите тему за шесть точек или выберите ручку клавишей Tab и перемещайте тему стрелками.</p>
            </section>
            <section>
              <h3>Раунд {{ round + 1 }} · вопросы на тему</h3>
              <p>В число сложных вопросов уже входит резерв для финала.</p>
              <ul class="guide-values">
                <li v-for="(difficulty, i) in difficulties" :key="difficulty">{{ difficultyLabel[difficulty] }} <b>{{ draft.roundQuotas[round][i] }}</b></li>
              </ul>
            </section>
          </template>
        </div>
        <button class="primary next-rounds" :disabled="pooled && !topicNames.count && !hasEditableTopics" @click="nextTopics">{{ !pooled && round + 1 < draft.draft.rounds.length ? 'Раунд ' + (round + 2) : 'Перейти к вопросам' }} →</button>
      </aside>
    </div>
    <div v-else-if="step === Step.Questions" class="edit">
      <template v-if="selection">
        <p v-if="selection === 'round'" class="muted selection-caption">Откройте раунд для выбора темы.</p>
        <div v-else-if="!pooled" class="question-path">
          <button type="button" @click="selection = 'round'">Раунд {{ round + 1 }}</button>
        </div>
        <div v-if="selection === 'round'" class="selection-grid round-selection">
          <button v-for="(card, index) in roundQuestionProgress" :key="card.id" :class="{ current: index === currentRound, completed: card.done }" @click="round = index; selection = 'topic'">
            <strong>Раунд {{ index + 1 }}<span v-if="card.done" class="completion-mark"><UiIcon name="completed"/></span></strong>
            <small>{{ card.names.join(' · ') || 'Тем пока нет' }}</small>
            <small v-if="card.done" class="completion-label">Готово · {{ card.ready }} из {{ counted(card.total, ['темы', 'тем', 'тем']) }}</small>
            <small v-else>Готовые темы · {{ card.ready }}/{{ card.total }}</small>
            <span class="topic-progress" :class="{ empty: !card.ratio, full: card.done }" aria-hidden="true"><i :style="{ width: card.ratio * 100 + '%' }"/></span>
          </button>
        </div>
        <div v-else class="selection-grid">
          <button v-for="{ item, ready, total, ratio, done, media } in topicCards" :key="item.id" :class="{ 'with-topic-media': media.length, current: item.id === topicId, completed: done, 'inactive-topic': item.hidden }" :title="item.hidden ? 'Открыть скрытую тему для редактирования' : item.name" @click="selectTopic(item.id)">
            <span v-if="media.length" class="topic-media">
              <span v-for="mark in media" :key="mark.kind" :class="mark.kind" role="img" :aria-label="mark.label" :title="mark.label">
                <UiIcon :name="mark.kind"/>
              </span>
            </span>
            <strong><span class="topic-card-name"><span v-if="pooled && item.favorite && !item.hidden" class="favorite-star" title="Избранное">★</span><span v-if="pooled && item.excludeFromRounds && !item.hidden" class="reserve-mark">Вне раундов</span>{{ item.name || 'Без названия' }}</span>
              <span v-if="item.hidden || done" class="completion-mark"><UiIcon :name="item.hidden ? 'eyeOff' : 'completed'"/></span>
            </strong>
            <small v-if="done" class="completion-label">Готово · {{ ready }} из {{ counted(total, ['вопроса', 'вопросов', 'вопросов']) }}</small>
            <small v-else>{{ ready }} из {{ total }} вопросов готовы</small>
            <span class="topic-progress" :class="{ empty: !ratio, full: done }" aria-hidden="true"><i :style="{ width: ratio * 100 + '%' }"/></span>
          </button>
        </div>
        <div class="editor-actions">
          <small v-if="!draft.themesReady">Проверьте названия на шаге «Темы». Минимум активных тем на раунд — {{ topicsPerRound }}.</small>
          <button v-if="selection === questionRoot" :disabled="!draft.themesReady" class="primary" @click="go(Step.Review)">Перейти к проверке →</button>
          <button v-else @click="selection = 'round'">← К выбору раунда</button>
        </div>
      </template>
      <template v-else-if="current">
        <nav v-if="finalEditor" class="question-path" aria-label="Путь к карточке" tabindex="-1">
          <template v-if="finalEditor === 'topic'">
            <button @click="leaveFinal">{{ topic?.name }}</button><span aria-hidden="true">/</span>
          </template>
          <button v-if="finalEditor !== 'topic'" @click="leaveFinal">Финал</button>
          <button v-else @click="finalTab = 0; difficultyFocus?.focus()">Финал</button>
          <strong aria-current="page"><span aria-hidden="true">/</span> {{ finalTabs[finalTab] }}</strong>
        </nav>
        <div v-else class="question-path">
          <template v-if="!pooled"><button @click="openSelection('round')">Раунд {{ currentRound + 1 }}</button><span>/</span></template>
          <button @click="openSelection('topic')">{{ topic?.name }}</button><span>/</span><button @click="difficultyFocus?.focus()">{{ difficultyLabel[current.difficulty] }}</button>
          <span v-if="topic?.hidden" class="hidden-topic-note"><UiIcon name="eyeOff"/> Тема скрыта · в игру не попадёт</span>
          <small>Карточка {{ slotIndex + 1 }} из {{ slots.length }}</small>
        </div>
        <div ref="questionLayout" class="question-layout">
          <aside ref="difficultyFocus" tabindex="-1" class="builder-panel" :class="{ 'final-sidebar': finalEditor }">
            <h2 ref="questionTopicTitle">{{ finalEditor && finalEditor !== 'topic' ? 'Финал' : topic?.name }}</h2>
            <template v-if="finalEditor">
              <small>{{ finalEditor === 'topic' ? 'Финал темы' : finalEditor === 'pack' ? 'Один вопрос на пак' : topic?.name }}</small>
              <nav aria-label="Карточка финала">
                <button v-for="(label,i) in finalTabs" :key="label" type="button" :aria-pressed="finalTab===i" @click="finalTab=i">
                  {{ label }}<UiIcon v-if="i ? hintInputs[i-1].trim() : finalInputReady" name="completed"/>
                </button>
              </nav>
            </template>
            <template v-else>
              <div class="topic-question-count">
                <span>Готово<span class="count-detail"> вопросов</span></span>
                <b :class="{ 'is-ready': readyQuestions === slots.length }">{{ readyQuestions }} / {{ slots.length }}</b>
              </div>
              <div v-for="difficulty in difficulties" :key="difficulty" class="difficulty">
                <small>{{ difficultyLabel[difficulty] }}</small>
                <div class="steps">
                  <template v-for="(slot, i) in slots" :key="i">
                    <button v-if="slot.difficulty === difficulty" :disabled="saving" :class="{ current: slotIndex === i, done: completedSlots[i] }"
                      @click="choose(topicId, i)"><span v-if="completedSlots[i]" aria-hidden="true">✓</span>{{ i + 1 }}</button>
                  </template>
                  <button type="button" :disabled="saving || questionLimitReached" :aria-label="'Добавить вопрос · ' + difficultyLabel[difficulty]" class="add-question" title="Добавить ещё вопрос" @click="addQuestion(difficulty)">+</button>
                </div>
              </div>
              <div class="topic-final">
                <button class="topic-final-open inline-icon" :class="{ done: topicFinalReady }" type="button" :disabled="saving" @click="editFinal('topic')">
                  <UiIcon name="star"/>Финал<UiIcon v-if="topicFinalReady" name="completed"/>
                </button>
                <small>{{ finalSource==='topics' ? 'Вопрос этой темы' : 'Для режима «По темам»' }}</small>
              </div>
            </template>
          </aside>
          <section v-if="finalEditor && finalTab" :key="finalTab" class="builder-panel hint-panel">
            <label :for="'hint-'+finalTab">{{ finalTabs[finalTab] }}<small>Через {{ finalTab*15 }} с · ×{{ ['2','1,5','1'][finalTab-1] }}</small></label>
            <textarea :id="'hint-'+finalTab" v-model="hintInputs[finalTab-1]" maxlength="300" rows="5" @input="scheduleSave" placeholder="Текст подсказки"/>
            <small>{{ hintInputs[finalTab-1].length }} / 300</small>
            <p v-if="finalConfig.mode!=='hints'" class="muted">Подсказки появятся в игре при выборе режима «3 подсказки» на шаге «Финал».</p>
            <div class="hint-context"><small>Вопрос</small><p>{{ prompt || 'Вопрос ещё не заполнен' }}</p></div>
          </section>
          <section v-else ref="questionEditor" :key="finalEditor ?? 'regular'" class="question-editor" :class="{ 'quiz-list-editor': topic?.quizCount }">
            <div class="builder-panel">
              <QuestionFields :key="topicId + slotIndex" v-model="promptExplanation" v-model:spans="textStyles.promptExplanation" side="prompt" @update:model-value="scheduleSave" @update:spans="scheduleSave">
                <template #text>
                  <FormattedField id="editor-prompt" v-model="prompt" v-model:spans="textStyles.prompt" label="Вопрос"
                    @update:model-value="scheduleSave" @update:spans="scheduleSave">
                    <template #action><button v-if="canRemoveQuestion" class="entry-cross remove-entry" type="button" :disabled="saving" aria-label="Удалить вопрос" title="Удалить вопрос" @click="removeQuestion"><UiIcon name="close"/></button></template>
                  </FormattedField>
                </template>
                <AttachmentTile side="prompt" v-model:dragging="draggingMedia" v-model:over="mediaOver" :both="bothMedia" @swap="changeMedia('swap')"
                  :busy="!active || saving || changingMedia" label="Медиа вопроса" :src="current.question?.promptPhoto ? photoPath(current.question.promptPhoto) : undefined"
                  :mime="current.question?.promptMime" @remove="changeMedia('prompt')" @open="openMedia('prompt')" />
              </QuestionFields>
            </div>
            <section v-if="topic?.quizCount" class="builder-panel quiz-editor">
              <div class="section-heading"><h3>Варианты ответа</h3><small>{{ options.length }} из {{ topic.quizCount }}</small></div>
              <small>Отметьте один правильный ответ.</small>
              <div v-for="(_, i) in options" :key="i" class="quiz-option" :class="{ picked: correct === i }">
                <input type="radio" name="quiz-correct" :aria-label="'Правильный вариант ' + (i + 1)" :checked="correct === i" @change="correct = i; changeOptions(true)">
                <span>{{ optionLabel(i) }}</span><input ref="optionInputs" type="text" :aria-label="'Вариант ' + (i + 1)" maxlength="4000" placeholder="Введите ответ" v-model="options[i]" @input="changeOptions(false, $event)">
                <button type="button" :aria-label="'Удалить вариант ' + (i + 1)" @click="removeOption(i)"><UiIcon name="close"/></button>
              </div>
              <small v-if="options.length > topic.quizCount">Удалите лишние варианты до заданного количества.</small>
              <small v-if="new Set(options.filter(s => s.trim()).map(s => s.trim().toLowerCase())).size !== options.filter(s => s.trim()).length">Варианты должны отличаться.</small>
              <button v-if="canAddOption" type="button" class="quiz-add" @click="addOption"><UiIcon name="plus"/> Добавить вариант</button>
              <div class="quiz-solution-media">
                <QuestionFields :key="topicId + slotIndex" v-model="explanation" v-model:spans="textStyles.explanation" side="answer" @update:model-value="scheduleSave" @update:spans="scheduleSave">
                  <template v-if="correct !== null" #text>
                    <FormattedField :key="correct" id="editor-quiz-answer" v-model="answer" v-model:spans="textStyles.answer" label="Правильный ответ" :rows="2" readonly
                      @update:spans="scheduleSave"/>
                  </template>
                  <template #media-heading><h3>Медиа правильного ответа</h3></template>
                  <AttachmentTile side="answer" v-model:dragging="draggingMedia" v-model:over="mediaOver" :both="bothMedia" @swap="changeMedia('swap')"
                  :busy="!active || saving || changingMedia" label="Медиа правильного ответа" :src="current.question?.answerPhoto ? photoPath(current.question.answerPhoto) : undefined"
                    :mime="current.question?.answerMime" :caption="sharedPrompt ? 'Та же запись' : 'Отдельный файл'"
                    :detail="sharedPrompt ? 'С ' + mediaTime(storedClip('answer').startMs) + (storedClip('answer').endMs == null ? ' до конца' : ' по ' + mediaTime(storedClip('answer').endMs!)) : undefined"
                    @remove="changeMedia('answer')" @open="openMedia('answer')" />
                </QuestionFields>
              </div>
            </section>
            <div v-else class="builder-panel">
              <QuestionFields :key="topicId + slotIndex" v-model="explanation" v-model:spans="textStyles.explanation" side="answer" @update:model-value="scheduleSave" @update:spans="scheduleSave">
                <template #text>
                  <FormattedField id="editor-answer" v-model="answer" v-model:spans="textStyles.answer" label="Ответ"
                    @update:model-value="scheduleSave" @update:spans="scheduleSave"/>
                </template>
                <AttachmentTile side="answer" v-model:dragging="draggingMedia" v-model:over="mediaOver" :both="bothMedia" @swap="changeMedia('swap')"
                  :busy="!active || saving || changingMedia" label="Медиа ответа" :src="current.question?.answerPhoto ? photoPath(current.question.answerPhoto) : undefined"
                  :mime="current.question?.answerMime" @remove="changeMedia('answer')" @open="openMedia('answer')" />
              </QuestionFields>
            </div>
          </section>
        </div>
        <div v-if="finalEditor" class="editor-actions">
          <small aria-live="polite">{{ saving ? 'Сохраняем…' : dirty ? 'Есть правки' : '✓ Сохранено' }}</small>
          <button v-if="dirty && autosaveFailed" :disabled="saving" @click="autosaveFailed = false; saveQuestion()">Повторить сохранение</button>
          <button v-if="finalTab" @click="finalTab--">← Назад</button>
          <button v-else class="inline-icon" @click="openPreview"><UiIcon name="eye"/> Превью</button>
          <button v-if="finalTab<3 && finalConfig.mode==='hints'" @click="finalTab++">{{ finalTabs[finalTab+1] }} →</button>
          <button class="primary" :disabled="saving" @click="leaveFinal">Готово</button>
        </div>
        <div v-else class="editor-actions">
          <button v-if="slotIndex + 1 < slots.length" class="back-to-matrix" @click="openSelection('topic')">← К списку тем</button>
          <small aria-live="polite">{{ saving ? 'Сохраняем…' : dirty ? 'Есть правки' : '✓ Сохранено' }}</small>
          <button v-if="dirty && autosaveFailed" :disabled="saving" @click="autosaveFailed = false; saveQuestion()">Повторить сохранение</button>
          <button :disabled="saving || slotIndex === 0" @click="choose(topicId, slotIndex - 1)">← Предыдущая</button>
          <button type="button" class="inline-icon" @click="openPreview"><UiIcon name="eye"/> Превью</button>
          <button class="primary" :disabled="saving" @click="slotIndex + 1 < slots.length ? choose(topicId, slotIndex + 1) : openSelection('topic')">{{ slotIndex + 1 < slots.length ? 'Следующая →' : 'К списку тем →' }}</button>
        </div>
      </template>
    </div>
    <div v-else class="edit matrix-review">
      <template v-if="matrix">
        <div class="topic-layout matrix-layout">
          <nav v-if="!pooled" class="rounds builder-panel" aria-label="Раунды матрицы">
            <h2>Раунды</h2>
            <button v-for="(id, index) in draft.draft.rounds" :key="id" :class="{ current: matrixRound === index }" @click="matrixRound = index">Раунд {{ index + 1 }}</button>
          </nav>
          <div class="builder-panel matrix-scroll">
            <div class="section-heading matrix-heading"><h2>{{ pooled ? 'Темы в игре · ' + activeTopics.length : 'Раунд ' + (matrixRound + 1) }}</h2><div class="matrix-legend"><span v-for="(status, key) in matrixStatus" :key="key" :class="{ good: key === 'done', partial: key === 'partial' }">{{ status.symbol }} {{ status.label }}</span></div></div>
            <div class="matrix-table-scroll" tabindex="0" role="region" aria-label="Таблица вопросов"><table class="matrix-table">
              <thead><tr><th scope="col">Тема</th><th v-for="difficulty in difficulties" :key="difficulty" scope="col">{{ difficultyLabel[difficulty] }}</th></tr></thead>
              <tbody>
                <tr v-if="!matrixRows.length"><td colspan="4">Пропусков нет</td></tr>
                <tr v-for="{ item, groups, ready } in matrixRows" :key="item.id">
                  <th scope="row" :class="{ good: ready }">{{ item.name || 'Без названия' }}</th>
                  <td v-for="(group, index) in groups" :key="difficulties[index]">
                    <div class="steps">
                      <button v-for="cell in group" :key="cell.index" :class="cell.status"
                        :aria-label="item.name + ', вопрос ' + (cell.index + 1) + ' · ' + matrixStatus[cell.status].label"
                        @click="reviewQuestion(item.id, cell.index)">
                        <span aria-hidden="true">{{ matrixStatus[cell.status].symbol }}</span>{{ cell.index + 1 }}
                      </button>
                    </div>
                  </td>
                </tr>
              </tbody>
            </table></div>
          </div>
        </div>
      </template>
      <template v-else>
        <div class="review-columns">
          <section class="builder-panel"><h2>{{ draft.ready ? 'Все карточки готовы' : 'Требуют внимания · ' + issues.length }}</h2>
            <ul v-if="issues.length" class="issue-list">
              <li v-for="issue in issues" :key="issue.id + ':' + issue.index"><div><strong>{{ issue.name }} · № {{ issue.index + 1 }}</strong><small>{{ difficultyLabel[issue.slot.difficulty] }} · {{ !issue.slot.question?.prompt ? 'Добавьте вопрос' : issue.quiz ? 'Проверьте варианты и правильный ответ' : 'Добавьте ответ' }}</small></div><button @click="reviewQuestion(issue.id, issue.index)">Открыть</button></li>
            </ul>
          </section>
          <section class="builder-panel pack-summary">
            <h2>Состав пака</h2>
            <strong>Финал · {{ finalModes[finalConfig.mode] }}</strong>
            <p class="final-description">{{ finalSummary }}</p>
            <div class="pack-summary-progress">
              <strong>{{ draft.draft.title }}</strong>
              <small>Готово вопросов: {{ draft.progress.ready }} из {{ draft.progress.required }}</small>
            </div>
            <p>{{ roundLabel(draft.draft.rounds.length) }} · {{ topicLabel(activeTopics.length) }} · {{ questionLabel(draft.progress.required) }}</p>
            <span v-if="draft.themesReady" class="summary-status good"><UiIcon name="check"/>Названия тем заполнены</span>
            <span class="summary-status" :class="issues.length ? 'needs-attention' : 'good'">
              <UiIcon :name="issues.length ? 'alert' : 'check'"/>{{ issues.length ? 'Осталось заполнить: ' + issues.length : 'Все вопросы заполнены' }}
            </span>
            <UiToast v-if="active && attachmentStatus === 'missing'" :message="attachmentLabel"/>
            <span v-else class="summary-status" aria-live="polite" :class="{ good: ['empty', 'available'].includes(attachmentStatus) }">
              <UiIcon :name="attachmentStatus === 'missing' ? 'alert' : attachmentStatus === 'checking' ? 'clock' : 'paperclip'"/>{{ attachmentLabel }}
            </span>
            <button @click="matrix = true"><UiIcon name="grid"/> Открыть полную матрицу</button>
          </section>
        </div>
      </template>
      <section class="builder-panel export-strip">
        <div>
          <strong>{{ draft.playableCount ? 'Пак готов к игре' : 'Черновик' }}</strong>
          <p v-if="draft.ready">Все обязательные данные заполнены.</p>
          <p v-else-if="draft.playableCount">Для игры доступны {{ topicLabel(draft.playableCount) }}. Полный черновик можно сохранить отдельно.</p>
          <p v-else>Для запуска нужно больше готовых тем. Проверьте пропуски в карточках.</p>
        </div>
        <div class="export-options">
          <button v-if="draft.playableCount" class="primary" :disabled="openingGame || saving" @click="playDraft">
            {{ openingGame ? 'Подготавливаем лобби…' : 'Открыть в игре' }}
          </button>
          <button v-if="draft.playableCount" :disabled="openingGame" @click="saveArchive('game')">Экспортировать игровой пак…</button>
          <button :disabled="openingGame" @click="saveArchive('draft')">Экспортировать черновик…</button>
        </div>
      </section>
    </div>
    <footer v-if="step > Step.Rounds" class="fill"><span>Заполнение пака</span><progress :value="percent" max="100"></progress><strong>{{ draft.progress.ready }} из {{ draft.progress.required }} вопросов　·　{{ percent }}%</strong></footer>
  </section>
  <UiDialog v-if="active && confirmation" :title="confirmation.title" @close="resolveConfirmation(false)">
    <p>{{ confirmation.message }}</p>
    <ul v-if="confirmation.rounds" class="reduction-rounds">
      <li v-for="item in confirmation.rounds" :key="item.number">
        <strong>Раунд {{ item.number }} · {{ topicLabel(item.names.length) }} · {{ questionLabel(item.questions) }}</strong>
        <small v-if="item.names.length">{{ item.names.map(name => name || 'Без названия').join(' · ') }}</small>
      </li>
    </ul>
    <template #actions><button @click="resolveConfirmation(false)">{{ confirmation.keep ?? 'Отмена' }}</button><button :class="confirmation.primary ? 'primary' : 'danger'" @click="resolveConfirmation(true)">{{ confirmation.remove ?? 'Подтвердить' }}</button></template>
  </UiDialog>
  <UiDialog v-if="active && pasteOpen" title="Вставить список тем" class="paste-dialog" :block-dismiss="saving" @close="pasteOpen = false">
    <p class="paste-hint">Темы займут первые свободные поля.</p>
    <label>Названия тем<textarea v-model="pasteText" maxlength="48000" autofocus placeholder="Кино, Музыка, Природа"></textarea></label>
    <details><summary>Разделители <small>{{ selectedSeparators.length }} из {{ separators.length }}</small></summary><div class="separator-options"><label v-for="option in separators" :key="option.label"><input v-model="selectedSeparators" type="checkbox" :value="option.label"><code aria-hidden="true">{{ option.symbol }}</code><span>{{ option.label }}</span></label></div></details>
    <h3>Предпросмотр</h3><ol class="paste-preview"><li v-for="name in pastedTopics" :key="name">{{ name }}</li></ol>
    <template #actions><small class="paste-count">К вставке: {{ pastedTopics.length }}</small><button @click="pasteOpen = false">Отмена</button><button class="primary" :disabled="!pastedTopics.length || saving" @click="insertTopics">Вставить ({{ pastedTopics.length }})</button></template>
  </UiDialog>
  <UiDialog v-if="active && mediaSide" :title="mediaTitle" class="builder-media-dialog" :class="{ 'media-settings': mediaHasSettings }" :block-dismiss="mediaBusy" @close="closeMedia">
    <div v-if="mediaSide === 'answer' && canReusePrompt" class="media-origin">
      <button :aria-pressed="reusesPrompt" :disabled="mediaBusy" @click="reusePrompt"><strong>Та же запись, что в вопросе</strong><small>Один файл, отдельные интервалы для вопроса и ответа</small></button>
      <button :aria-pressed="!!selectedMedia && !reusesPrompt" :disabled="mediaBusy" @click="pickMedia(fileTypes)"><strong>Отдельный файл…</strong><small>Выбрать на устройстве</small></button>
    </div>
    <template v-if="selectedMedia">
      <MediaView :key="selectedMedia.id" :src="pendingMedia?.file ? pendingMedia.id : photoPath(selectedMedia.id)" :mime="selectedMedia.mime" label="Вложение" @duration="duration = $event" @position="mediaPosition = $event" />
      <div class="section-heading media-file"><small>{{ selectedMedia.mime || 'Изображение' }}</small><button :disabled="mediaBusy" @click="pickMedia(fileTypes)">Заменить…</button></div>
      <fieldset v-for="side in clipSides" :key="side" class="clip-range">
        <legend>{{ sideLabel[side] }}</legend>
        <div v-for="field in (['from', 'to'] as const)" :key="field">
          <label :for="`clip-${side}-${field}`">{{ field === 'from' ? 'С' : 'По' }}</label>
          <div class="clip-time-input">
            <input :id="`clip-${side}-${field}`" v-model="ranges[side][field]" :aria-invalid="invalidClip(side)" @blur="validateClip(side)" type="text" :placeholder="field === 'from' ? '0:00' : 'До конца'" :aria-label="sideLabel[side] + (field === 'from' ? ' с' : ' по')">
            <button type="button" :disabled="!duration" @click="ranges[side][field] = mediaTime(Math.round(mediaPosition * 1000))">Из плеера</button>
          </div>
        </div>
      </fieldset>
    </template>
    <div v-else-if="!mediaHasSettings" class="media-types"><button v-for="kind in mediaKinds" :key="kind.label" :disabled="mediaBusy" @click="pickMedia(kind.accept)"><strong>{{ kind.label }}</strong><small>{{ kind.formats }}</small></button></div>
    <input ref="mediaInput" type="file" :accept="mediaAccept" hidden @change="attachSelectedMedia">
    <template v-if="mediaHasSettings" #actions>
      <template v-if="mediaUpload">
        <small role="status">Загружаем вложение…</small>
        <button @click="mediaUpload.abort()">Прервать загрузку</button>
      </template>
      <template v-else>
        <button v-if="selectedMedia && !pendingMedia" class="remove-media inline-icon" :disabled="mediaBusy || changingMedia" @click="changeMedia(mediaSide)"><UiIcon name="trash"/> Удалить</button>
        <button :disabled="mediaBusy" @click="closeMedia">Отмена</button>
        <button class="primary" :disabled="mediaBusy || !selectedMedia" @click="saveMedia">Сохранить</button>
      </template>
    </template>
  </UiDialog>
  <UiDialog v-if="active && transferId" title="Перенести тему в раунд" :block-dismiss="orderingTopics" @close="transferId = ''">
    <p>{{ topics.find(t => t.id === transferId)?.name }}</p>
    <div class="round-destinations">
      <button v-for="(card, i) in roundCards" :key="card.id" :disabled="i === round || orderingTopics" @click="transferTopic(transferId, card.id)">
        Раунд {{ i + 1 }} · {{ card.named }}/{{ card.total }}
      </button>
    </div>
  </UiDialog>
  <UiDialog v-if="active && questionOptions && current" title="Настройки вопроса" class="question-options" :block-dismiss="saving" @close="questionOptions = undefined">
    <h3 class="rules-topic-name"><small>{{ difficultyLabel[current.difficulty] }} · Вопрос {{ slotIndex + 1 }}</small>{{ topic?.name }}</h3>
    <div class="topic-rule-list">
      <label><UiIcon name="firstPlayer"/><span><b>Один отвечающий</b>
        <small>{{ topic?.singleAnswer ? 'Включено для всей темы. Изменить можно в настройках темы.' : 'После первой оценки вопрос закрывается, даже если ответ неверный.' }}</small></span>
        <input type="checkbox" aria-label="Один отвечающий" :checked="topic?.singleAnswer || questionOptions.single" :disabled="topic?.singleAnswer" @change="questionOptions.single = !questionOptions.single">
      </label>
      <label v-if="current.difficulty === 'hard'"><UiIcon name="star"/><span><b>Особый финальный вопрос</b>
        <small v-if="questionOptions.final !== specialFinal && selectedFinal && finalConfig.hints.some(h => h.trim())" role="alert">При сохранении подсказки прежнего финального вопроса будут удалены.</small>
        <small v-else>{{ questionOptions.final ? 'Карточка останется для финала. В блице она сыграет третьей.' : 'Если включить, эта карточка заменит прежний финальный вопрос пака.' }}</small></span>
        <input type="checkbox" aria-label="Особый финальный вопрос" v-model="questionOptions.final">
      </label>
    </div>
    <p v-if="autosaveFailed" role="alert">Не удалось сохранить настройки. Повторите попытку.</p>
    <template #actions><button :disabled="saving" @click="questionOptions = undefined">Отмена</button><button class="primary" :disabled="saving" @click="applyQuestionOptions">Сохранить</button></template>
  </UiDialog>
  <UiDialog v-if="active && rules" :title="specialTab ? 'Особые условия' : 'Настройки темы'" class="topic-rules-dialog" :block-dismiss="saving" @close="rules = undefined">
    <template v-if="specialTab">
      <div class="condition-nav">
        <button type="button" @click="specialTab = false">← Настройки темы</button>
        <span class="muted">{{ rules.name }}</span>
      </div>
      <section class="condition-card">
        <div class="condition-body">
          <strong aria-hidden="true">×2</strong>
          <div>
            <label><b>Двойная цена</b><input type="checkbox" role="switch" aria-label="Двойная цена" v-model="rules.doublePoints"></label>
            <p>У одного случайного вопроса цена удвоится. Игроки увидят ×2 только после выбора ячейки.</p>
          </div>
        </div>
        <div class="condition-example"><span>Цена 300</span><b>Верно +600</b><b>Ошибка −600</b></div>
      </section>
      <small>Без штрафов за ошибку — 0. Условие действует только в основном раунде и не совмещается с другими событиями.</small>
    </template>
    <template v-else>
    <h3 class="rules-topic-name"><small>{{ pooled ? 'Общий пул' : 'По раундам' }}</small>{{ rules.name }}</h3>
    <button type="button" class="condition-open" @click="specialTab = true">Особые условия <span>{{ rules.doublePoints ? '×2' : 'Нет' }}</span><UiIcon name="arrow"/></button>
    <section v-if="pooled" class="topic-draw">
      <div class="section-heading">
        <b id="topic-draw-label">Как тема попадёт в раунд</b>
        <span class="draw-count" aria-live="polite" title="Места в избранном">{{ selectedFavorites }} из {{ minimumTopics }}</span>
      </div>
      <div class="segmented" role="group" aria-labelledby="topic-draw-label" aria-describedby="topic-draw-hint">
        <button type="button" :aria-pressed="!rules.favorite && !rules.excludeFromRounds" :disabled="saving" @click="setDraw('random')">
          <UiIcon name="shuffle"/>Случайно
        </button>
        <button type="button" :aria-pressed="rules.favorite" :disabled="saving || (!rules.favorite && (rules.hidden || favoriteFull))" @click="setDraw('favorite')">
          <UiIcon name="star" class="draw-star"/>Гарантированно
        </button>
        <button type="button" :aria-pressed="rules.excludeFromRounds" :disabled="saving || rules.hidden" @click="setDraw('reserve')">
          <UiIcon name="minimize"/>Не попадёт
        </button>
      </div>
      <small id="topic-draw-hint" aria-live="polite">
        <template v-if="rules.hidden">Скрытая тема не участвует в игре и не занимает место в избранном.</template>
        <template v-else-if="rules.excludeFromRounds">Тема останется для разминки и финала. В основные раунды она не попадёт даже на замену.</template>
        <template v-else-if="favoriteConflict">Все места заняты. Выберите «Случайно» или освободите место в избранном.</template>
        <template v-else-if="favoriteFull">Все места в избранном заняты. Снимите отметку с другой темы.</template>
        <template v-else-if="rules.favorite">В разминке не участвует. В финале действует общий отбор.</template>
        <template v-else>Тема участвует в жеребьёвке наравне с другими темами пула.</template>
      </small>
    </section>
    <div class="topic-rule-list">
      <label><UiIcon name="firstPlayer"/><span><b>Первый отвечающий</b><small>После первой оценки вопрос закрывается.</small></span>
        <input type="checkbox" v-model="rules.singleAnswer"></label>
      <div class="quiz-rule">
        <label for="topic-quiz"><UiIcon name="list"/><span><b>Викторина</b><small>Игроки выбирают ответ из вариантов.</small></span></label>
        <input v-if="rules.quiz" class="quiz-count" type="number" v-model.number="rules.count" min="2" max="100"
          aria-label="Вариантов на вопрос" title="Вариантов на вопрос">
        <input id="topic-quiz" type="checkbox" v-model="rules.quiz">
      </div>
      <label><UiIcon name="eyeOff"/><span><b>Скрыть тему</b><small>Тема останется только в конструкторе.</small></span>
        <input type="checkbox" v-model="rules.hidden"></label>
    </div>
    </template>
    <template #actions><button :disabled="saving" @click="rules = undefined">Отмена</button><button class="primary" :disabled="saving || favoriteConflict || rules.quiz && (!Number.isInteger(rules.count) || rules.count < 2 || rules.count > 100)" @click="saveRules">Сохранить</button></template>
  </UiDialog>
  <UiDialog v-if="active && previewOpen && current" title="Превью вопроса" wide class="builder-preview-dialog" :class="{ 'player-preview-dialog': previewPlayer }" @close="previewOpen = false">
    <template #tools>
      <div class="mode-control preview-switch" role="group" aria-label="Экран превью">
        <button type="button" :aria-pressed="!previewPlayer" @click="previewPlayer = false">Ведущий</button>
        <button type="button" :aria-pressed="previewPlayer" @click="previewPlayer = true">Игрок</button>
      </div>
    </template>
    <PlayerQuestionPreview v-if="previewPlayer" :resolve-media="photoPath" :question="{
      topic: topic?.name, points: 100, promptExplanation, prompt: prompt || 'Текст вопроса ещё не введён',
      answer: answer || 'Ответ ещё не введён', explanation, textStyles, options: topic?.quizCount ? options : null,
      promptPhoto: current.question?.promptPhoto ?? null, promptMime: current.question?.promptMime ?? null,
      answerPhoto: current.question?.answerPhoto ?? null, answerMime: current.question?.answerMime ?? null,
      promptStartMs: storedClip('prompt').startMs, cutoffMs: storedClip('prompt').endMs, answerClip: storedClip('answer')
    }" @close="previewOpen = false"/>
    <div v-else class="host-question">
      <section class="question-stage" :class="{ 'media-prompt': current.question?.promptPhoto }">
        <div class="question-meta"><span>{{ topic?.name }}</span><span aria-hidden="true">/</span><span>{{ finalEditor ? 'Финальный вопрос' : { easy: 'Лёгкий вопрос', medium: 'Средний вопрос', hard: 'Сложный вопрос' }[current.difficulty] }}</span></div>
        <h3><StyledText :text="prompt || 'Текст вопроса ещё не введён'" :spans="textStyles.prompt"/></h3>
        <p v-if="promptExplanation.trim()" class="answer-explanation"><StyledText :text="promptExplanation" :spans="textStyles.promptExplanation"/></p>
        <QuizOptions v-if="topic?.quizCount" :options="options"/>
      </section>
      <HostQuestionMedia v-if="current.question?.promptPhoto" v-model:reduced="previewPromptReduced"
        :src="photoPath(current.question.promptPhoto)" :mime="current.question.promptMime" side="вопрос" :context="topic?.name ?? ''" connected
        caption="Медиа вопроса" :start-ms="previewFullRecording ? 0 : storedClip('prompt').startMs" :cutoff-ms="previewCutoff" :timecode="previewCutoff ? mediaTime(previewCutoff) : undefined"
        :full-label="previewCutoff ? 'Отключить таймкод' : undefined" @full="previewFullRecording = true"/>
      <section class="host-answer" :class="{ 'with-media': current.question?.answerPhoto }">
        <div class="answer-toolbar">
          <div class="answer-private"><small>Ответ для ведущего</small><strong><StyledText :text="answer || 'Ответ ещё не введён'" :spans="textStyles.answer"/></strong><p v-if="explanation.trim()" class="answer-explanation"><StyledText :text="explanation" :spans="textStyles.explanation"/></p></div>
          <button type="button" class="inline-icon" @click="previewOpen = false"><UiIcon name="back"/> Вернуться к редактированию</button>
        </div>
        <HostQuestionMedia v-if="current.question?.answerPhoto" v-model:reduced="previewAnswerReduced"
          :src="photoPath(current.question.answerPhoto)" :mime="current.question.answerMime" :start-ms="storedClip('answer').startMs" :cutoff-ms="storedClip('answer').endMs" side="ответ" :context="topic?.name ?? ''" connected caption="Медиа ответа"/>
      </section>
    </div>
  </UiDialog>
  <UiDialog v-if="active && conflict" title="Конфликт правок" @close="conflict = false">
    <p>В другой вкладке изменён пак. Ваш вариант сохранён в форме.</p>
    <div v-if="compared" class="review-columns">
      <section class="builder-panel"><h3>Ваша версия</h3><p>{{ prompt }}</p><p>{{ answer }}</p>
        <ol v-if="finalEditor"><li v-for="(hint,i) in hintInputs" :key="i">{{ hint || '—' }}</li></ol>
      </section>
      <section class="builder-panel"><h3>На сервере</h3><p>{{ otherVersion?.prompt }}</p><p>{{ otherVersion?.answer }}</p>
        <ol v-if="finalEditor && otherHints"><li v-for="(hint,i) in otherHints" :key="i">{{ hint || '—' }}</li></ol>
      </section>
    </div>
    <template #actions><button @click="conflict = false">Отмена</button><button v-if="!compared" class="primary" @click="compareVersions">Сравнить версии</button><button v-else class="primary" @click="useServerVersion">Открыть версию сервера</button></template>
  </UiDialog>
  <ArchiveProgress v-if="archive && active" :key="archiveKey" :job="archive" v-model:minimized="minimized"
    :intro="exportOpen ? cover?.fly : undefined" :retryable="!!retryArchive" @retry="retryArchive?.()" @cancel="operation?.abort()" @close="clearArchive"/>
  <ArchiveCover v-if="active && exportOpen" ref="cover" :title="title" :summary="archiveSummary"
    :picker="!!savePicker" :busy="picking" :game="exportMode === 'game'" @close="exportOpen = false" @save="writeArchive"/>
</template>

<style scoped>
.final-block{display:grid;background:#19191f;border:1px solid #35353d;border-radius:11px;overflow:hidden;grid-template-columns:minmax(0,1.12fr) minmax(0,1fr)}
.final-rules,.final-question{display:grid;min-width:0;grid-template-columns:minmax(0,1fr);align-content:start;gap:14px;padding:20px 24px}
.final-rules strong,.final-label small{display:flex;align-items:center;gap:7px}
.final-rules strong{font-size:17px}
.final-rules .ui-icon{color:#b8c1ff}
.final-description{overflow-wrap:anywhere;font-size:13px;line-height:1.45;color:var(--secondary);margin:8px 0 0}
.final-block .final-description{margin:0;color:#bfc0ce}
.final-block .segmented{background:#101014;display:grid;grid-auto-flow:column;grid-auto-columns:auto}
.final-block .segmented button{padding:8px 5px;font-size:14px;font-weight:600}
.final-block .final-sources{background:#161827}
.final-sources button[aria-pressed=true]{background:#343e76;border-color:#7786dc}
.final-sources button:disabled{opacity:.48}
.final-timeline{display:grid;grid-template-columns:repeat(4,1fr);gap:6px}
.final-timeline div{display:grid;justify-items:center;gap:4px;background:#111116;border:1px solid #32333e;border-radius:7px;padding:9px 0}
.final-timeline b{font-size:18px;color:#a0adff}
.final-timeline div:nth-child(2) b{color:#b2a6ff}
.final-timeline div:nth-child(3) b{color:#d3aff5}
.final-timeline div:nth-child(4) b{color:#f1bbca}
.final-timeline small{font-size:12px}
.final-question{align-content:space-between}
.final-label{flex-wrap:wrap}
.final-label small{font-size:13px}
.final-label .good{color:#a2dbbb}
.final-prompt{font-weight:550;overflow-wrap:anywhere;display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:3;overflow:hidden}
.final-edit{justify-content:center;width:100%;font-weight:600}
.topic-final{padding-top:14px;margin-top:14px;border-top:1px solid #34343d}
.topic-final-open{color:#d5dcff;background:#2b3358;border-color:#5965a5;font-weight:600}
@media(max-width:970px){
  .final-block{grid-template-columns:minmax(0,1fr)}
  .final-question{border:0;border-top:1px dashed #626889}
  .final-question::before,.final-question::after{top:-8px;height:15px;width:8px}
  .final-question::before{left:0;border-radius:0 9px 9px 0}
  .final-question::after{left:auto;right:0;border-radius:9px 0 0 9px}
  .wizard-steps button:not(:last-child){margin-right:0}
  .wizard-steps button:not(:last-child)::after{content:none}
}
@media(max-width:520px){
  .final-rules,.final-question{padding:16px 14px}
  .final-block .segmented{grid-auto-flow:row;grid-template-columns:repeat(2,minmax(0,1fr))}
  .final-block .segmented button{font-size:13px;padding:8px 1px}
  .final-block .final-sources:has(button:nth-child(3):last-child){grid-template-columns:repeat(3,minmax(0,1fr))}
  .final-block .final-sources button{font-size:12px}
  .final-timeline b{font-size:16px}
  .wizard-steps{gap:5px}
  .wizard-steps button{padding:7px;gap:4px;font-size:13px}
}
@media(max-width:355px){
  .final-block .final-sources:has(button:nth-child(3):last-child){grid-template-columns:repeat(2,minmax(0,1fr))}
  .final-sources button:nth-child(3):last-child{grid-column:1/-1}
}
.question-path strong{display:flex;gap:10px;font-weight:600}
.question-path strong span{color:#b6b6c1}
@media(max-width:480px){
  nav.question-path,nav.question-path strong{gap:6px;font-size:13px}
  nav.question-path button{font-size:13px;padding-inline:8px}
}
.topic-final-open{width:100%;justify-content:center}
.topic-final small{display:block;font-size:12px;margin-top:6px;text-align:center}
.final-sidebar nav{display:grid;gap:6px;margin-top:16px}
.final-sidebar button{display:flex;align-items:center;justify-content:space-between;font-size:14px}
.final-sidebar button[aria-pressed=true]{background:#2b3358;border-color:#6272ee}
.final-sidebar small,.hint-context{overflow-wrap:anywhere}
.final-sidebar .ui-icon{color:#96dfb4}
.hint-panel{min-width:0;align-self:start}
.review-columns .builder-panel{overflow-wrap:anywhere}
@media(prefers-reduced-motion:no-preference){
  .final-block .segmented button,.final-sidebar button{transition:background-color .15s,border-color .15s,color .15s}
  .final-block,.final-timeline{animation:show-final .17s ease-out}
  @keyframes show-final{from{opacity:0;translate:0 4px}}
}
.hint-panel label{display:flex;justify-content:space-between;gap:8px;flex-wrap:wrap;color:inherit;font-weight:600}
.hint-panel textarea{resize:vertical;width:100%}
.hint-context{border-top:1px solid var(--line);margin-top:16px;padding-top:16px}
@media(max-width:670px){
  .question-layout>aside.final-sidebar{width:100%}
  .final-sidebar nav{grid-template-columns:1fr 1fr}
  .final-sidebar button{padding:8px 5px;font-size:13px}
}
.question-gear.configured{position:relative;color:#bcc5ff;background:#272d54;border-color:#5965a5}
.question-gear.configured::after{content:'';position:absolute;right:4px;top:4px;background:#abb8ff;border-radius:50%;width:5px;height:5px}
.question-options .topic-rule-list{margin-top:14px}
.question-options .topic-rule-list label{align-items:center}
.question-options .topic-rule-list input:disabled{opacity:.65;cursor:not-allowed}
.reserve-mark{display:inline-block;color:#f2c491;font-size:11px;line-height:1.3;padding:2px 5px;background:#392d24;border-radius:4px;margin:0 5px}
@media(max-width:560px){
  .builder-head:has(.question-gear){flex-wrap:nowrap;gap:6px}
  .builder-head:has(.question-gear) h1{font-size:20px}
}
</style>
