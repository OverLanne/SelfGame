<script setup lang="ts">
import { finalModes } from './draft'
import PlayerStatus from './PlayerStatus.vue'
import UiToast from './UiToast.vue'
import { computed, nextTick, onMounted, onUnmounted, ref, shallowRef, watch } from 'vue'
import Builder from './Builder.vue'
import Round from './Round.vue'
import LobbySettings from './LobbySettings.vue'
import DisplayLobby from './DisplayLobby.vue'
import LobbyPlayers from './LobbyPlayers.vue'
import UiIcon from './UiIcon.vue'
import UiDialog from './UiDialog.vue'
import { newId } from './draft'
import { closeOnBackdrop, trackBackdropPress } from './dialogBackdrop'
import { diagnostic, downloadDiagnostics, pageId } from './diagnostics'
import { api, ApiError, DEFAULT_PLAYER_LIMIT, mediaPath, warmupReplacements, type GameView, type Invitation, type Player, type Snapshot } from './api'

const screen = ref<'game' | 'builder'>('game')
const builderOpened = ref(false)
const room = /^\/join\/([a-f0-9]+)\/?$/.exec(location.pathname)?.[1]
const displayRoom = /^\/display\/([a-f0-9]+)\/?$/.exec(location.pathname)?.[1]
const displayLinkOpen = ref(false)
const displayLink = ref('')
const requestingDisplayLink = ref(false)
async function showDisplayLink() {
  const current = snapshot.value
  if (current?.role !== 'host' || requestingDisplayLink.value) return
  if (!inviteOrigin.value) {
    await refreshNetwork()
    if (!inviteOrigin.value) { error.value = networkHint.value || 'Подождите, определяется адрес компьютера.'; return }
  }
  requestingDisplayLink.value = true
  try {
    const ticket = await api<{path:string}>('/rooms/' + current.roomId + '/display', {})
    if (snapshot.value?.roomId !== current.roomId) return
    displayLink.value = new URL(ticket.path, inviteOrigin.value).href
    displayLinkOpen.value = true
  } catch {
    if (snapshot.value?.roomId === current.roomId) error.value = 'Не удалось получить ссылку общего экрана.'
  } finally {
    requestingDisplayLink.value = false
  }
}
const closeTarget = ref<{ roomId: string; phaseId: string }>()
const closingLobby = ref(false)
async function closeLobby() {
  const target = closeTarget.value
  if (!target || closingLobby.value) return
  recoveringHost = false
  closingLobby.value = true
  try {
    await api('/rooms/' + target.roomId, { phaseId: target.phaseId }, 'DELETE')
    if (snapshot.value?.roomId === target.roomId) {
      const old = channel
      releaseChannel()
      old?.close()
      endSession(true)
    }
    closeTarget.value = undefined
  } catch {
    error.value = 'Не удалось закрыть лобби. Проверьте соединение и состояние комнаты.'
  } finally { closingLobby.value = false }
}

async function returnToLobby() {
  if (!snapshot.value || returningToLobby.value) return
  returningToLobby.value = true
  try { await api('/rooms/' + snapshot.value.roomId + '/reset', {}) }
  catch { error.value = 'Не удалось вернуться в лобби. Проверьте состояние игры перед повтором.' }
  finally { returningToLobby.value = false }
}
async function copyDisplayLink() {
  try { await navigator.clipboard.writeText(displayLink.value) }
  catch { document.querySelector<HTMLInputElement>('#display-link')?.select() }
}
const snapshot = shallowRef<Snapshot>()
const ticketOpen = ref(false)
const invitationText = ref('')
const invitationError = ref('')
function enterInvitation() {
  try {
    const url = new URL(invitationText.value.trim())
    if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password || !/^\/join\/[a-f0-9]+\/?$/.test(url.pathname)) throw new Error()
    location.assign(url.origin + url.pathname)
  } catch { invitationError.value = 'Вставьте полную ссылку приглашения с /join/ из лобби ведущего.' }
}
const scoreChange = ref(0)
const scoreNoticeKey = ref(0)
watch(snapshot, (current, previous) => {
  const id = current?.playerId
  if (!current?.game || current.game.phase === 'lobby' || current.roomId !== previous?.roomId || id !== previous?.playerId) {
    scoreChange.value = 0
    return
  }
  if (!id || current.role !== 'player' || !previous?.game || previous.game.phase === 'lobby') return
  const delta = (current.game.scores[id] ?? 0) - (previous.game.scores[id] ?? 0)
  if (!delta) return
  scoreChange.value = delta
  scoreNoticeKey.value++
})
const returningToLobby = ref(false)
const playerLimit = computed(() => snapshot.value?.playerLimit ?? DEFAULT_PLAYER_LIMIT)
const name = ref('')
const error = ref('')
const busy = ref(true)
const uploadProgress = ref<number>()
const uploadDetail = ref('')
const uploadTopics = ref<[number, number]>()
const uploadTopicsLabel = computed(() => uploadTopics.value ? uploadTopics.value.join(' из ') + ' тем' : 'Темы пака')
const uploadBytes = ref('')
const importStage = computed(() => {
  const percent = uploadProgress.value ?? 0
  return percent < 30 ? 0 : percent < 65 ? 1 : percent < 94 ? 2 : 3
})
const importStages = ['Загрузка архива', 'Проверка тем и вопросов', 'Формирование пака', 'Подготовка лобби']
const uploadCancelling = ref(false)
const uploadNotice = ref('')
const uploadFailure = ref('')
let activeUpload: { id: string; request?: XMLHttpRequest; finishTransfer?: () => void; reportedPercent?: number } | undefined
watch(() => snapshot.value?.importProgress, value => {
  if (!value || !activeUpload || snapshot.value?.importOperationId !== activeUpload.id ||
      uploadProgress.value === undefined || uploadFailure.value) return
  // The server reports progress only after it has received the whole ZIP.
  activeUpload?.finishTransfer?.()
  if (activeUpload && value[0] !== activeUpload.reportedPercent &&
      (value[0] === 94 || value[0] - (activeUpload.reportedPercent ?? 0) >= 5)) {
    activeUpload.reportedPercent = value[0]
    diagnostic('pack.preparing', { operationId: activeUpload.id, percent: value[0], topics: value[2] })
  }
  uploadProgress.value = Math.max(uploadProgress.value, Math.min(99, value[0]))
  if (value[1]) uploadDetail.value = value[1]
  if (value[2]) uploadTopics.value = value[2]
})
const sizeFormatter = new Intl.NumberFormat('ru-RU', { maximumFractionDigits: 1 })
function uploadSize(bytes: number) {
  if (bytes < 1024) return bytes + ' Б'
  const mb = bytes >= 1_048_576
  return sizeFormatter.format(bytes / (mb ? 1_048_576 : 1024)) + (mb ? ' МБ' : ' КБ')
}
async function cancelUpload() {
  const operation = activeUpload
  if (!operation || uploadCancelling.value || uploadProgress.value === 100) return
  if ((uploadProgress.value ?? 0) < 30) { operation.request?.abort(); return }
  uploadCancelling.value = true
  try {
    await api('/rooms/import/' + operation.id, undefined, 'DELETE', { timeoutMs: 5000, operationId: operation.id })
  } catch (failure) {
    if (activeUpload !== operation) return
    // The server may have committed the pack while its POST response is still in flight.
    if (failure instanceof ApiError && failure.code === 'IMPORT_NOT_ACTIVE') return
    uploadNotice.value = 'Сервер не подтвердил отмену. Проверьте, какой пак открыт в лобби.'
  } finally {
    if (activeUpload === operation) uploadCancelling.value = false
  }
  if (activeUpload === operation) operation.request?.abort()
}
const uploadName = ref('')
const dragging = ref(false)
const hostNameDraft = ref('')
const renameOpen = ref(false)
const playerToRemove = ref<Player>()
const editInvitation = ref(false)
const joinMode = ref<'name' | 'code' | 'request'>('name')
const recovery = ref('')
const recoveryRequest = ref('')
const invitation = ref<Invitation>()
const restoringSeat = ref(false)
const dismissedRecoveries = ref(new Set<string>())
const decidingRecovery = ref(false)
const recoveryDecisionError = ref('')
let recoveryTimer: number | undefined
let recoveryCheck: AbortController | undefined
let recoveryUntil = 0
let recoveryAccepted = false
let recoveryClaimId: string | undefined
const pendingRecovery = computed(() => snapshot.value?.recoveryRequests?.find(request => !dismissedRecoveries.value.has(request.id)))
watch(() => snapshot.value?.recoveryRequests, requests => {
  const pending = new Set(requests?.map(request => request.id))
  for (const id of dismissedRecoveries.value) {
    if (!pending.has(id)) dismissedRecoveries.value.delete(id)
  }
})
watch(() => pendingRecovery.value?.id, () => { recoveryDecisionError.value = '' })

function stopRecoveryCheck() {
  clearTimeout(recoveryTimer)
  recoveryTimer = undefined
  recoveryCheck?.abort()
}

function scheduleRecoveryCheck(delay = 1800) {
  if (room && recoveryRequest.value && pageActive && !document.hidden && !recoveryCheck && recoveryTimer === undefined) {
    recoveryTimer = window.setTimeout(() => {
      recoveryTimer = undefined
      void finishRecovery()
    }, Math.min(delay, Math.max(0, recoveryUntil - Date.now())))
  }
}

async function finishRecovery() {
  const request = recoveryRequest.value
  if (!room || !request || recoveryCheck || !pageActive || document.hidden) return
  if (Date.now() >= recoveryUntil) {
    recoveryRequest.value = ''
    error.value = 'Время запроса истекло. Отправьте новый запрос ведущему.'
    return
  }
  const controller = new AbortController()
  recoveryCheck = controller
  const options = () => ({ signal: controller.signal, timeoutMs: Math.max(0, Math.min(6000, recoveryUntil - Date.now())) })
  try {
    const base = '/rooms/' + room
    let view: Snapshot | undefined
    if (!recoveryAccepted) {
      try {
        const result = await api<{requestId?:string}>(base + '/recover/' + request, { attemptId: recoveryClaimId }, 'POST', options())
        if (result.requestId) return
      } catch (failure) {
        if (!(failure instanceof ApiError) || ![404, 410].includes(failure.status)) throw failure
        // The response that consumed the request may have reached the cookie store before a disconnect.
        try { view = await api<Snapshot>(base + '/state?role=player', undefined, 'GET', options()) }
        catch (stateError) {
          if (stateError instanceof ApiError && [401, 404].includes(stateError.status)) throw failure
          throw stateError
        }
      }
      recoveryAccepted = true
    }
    view ??= await api<Snapshot>(base + '/state?role=player', undefined, 'GET', options())
    if (controller.signal.aborted || recoveryRequest.value !== request) return
    recoveryRequest.value = ''
    error.value = ''
    activateConnection(view)
  } catch (failure) {
    if (controller.signal.aborted || recoveryRequest.value !== request) return
    if (failure instanceof ApiError && failure.status >= 400 && failure.status < 500 && failure.status !== 408 && failure.status !== 429) {
      recoveryRequest.value = ''
      error.value = failure.code === 'RECOVERY_DECLINED'
        ? 'Ведущий отклонил запрос.' : failure.status === 410
          ? 'Время запроса истекло. Отправьте новый запрос ведущему.'
          : 'Возврат места не завершился. Отправьте новый запрос.'
    }
  } finally {
    recoveryCheck = undefined
    scheduleRecoveryCheck()
  }
}
async function resolveRecovery(approve: boolean) {
  if (!snapshot.value || !pendingRecovery.value || decidingRecovery.value) return
  const request = pendingRecovery.value.id
  decidingRecovery.value = true
  recoveryDecisionError.value = ''
  try {
    await api('/rooms/' + snapshot.value.roomId + '/recover/' + request + '/decision', { approve })
    dismissedRecoveries.value.add(request)
  } catch (failure) {
    if (failure instanceof ApiError && (failure.status === 404 || failure.status === 410 || failure.code === 'RECOVERY_DECIDED')) {
      dismissedRecoveries.value.add(request)
    } else if (pendingRecovery.value?.id === request) {
      recoveryDecisionError.value = 'Сервер не подтвердил решение. Повторите действие.'
    }
  } finally {
    decidingRecovery.value = false
  }
}

const joinError = ref('')
const joinConflictPackName = ref('')
const joinUnavailable = computed(() => {
  if (joinError.value === 'GAME_STARTED' || invitation.value?.acceptingPlayers === false) return 'started'
  if (joinError.value === 'ROOM_FULL' || (invitation.value && invitation.value.playerCount >= invitation.value.playerLimit)) return 'full'
  return null
})
const invitationTitle = computed(() => invitation.value?.packName || joinConflictPackName.value || 'Вход в игру')
const nameConflictTitle = ref<HTMLElement>()
const loginNameField = ref<HTMLInputElement>()
const recoveryCodeField = ref<HTMLInputElement>()
async function exitNameConflict(mode: 'name' | 'code') {
  joinError.value = ''
  error.value = ''
  joinMode.value = mode
  if (mode === 'name' && !invitation.value) await refreshInvitation()
  await nextTick()
  if (mode === 'name') {
    loginNameField.value?.focus()
    loginNameField.value?.select()
  } else recoveryCodeField.value?.focus()
}
const recoveryFeedback = ref('')
let recoveryCopyTimer: number | undefined
const pageVisible = ref(!document.hidden)
const topicIndex = ref(0)
const visibleTheme = computed(() => snapshot.value?.packTopics?.[topicIndex.value % (snapshot.value.packTopics?.length || 1)])
const playerToastPlacement = computed(() => snapshot.value?.role === 'player' && snapshot.value.game ? 'top' : undefined)
const isHost = computed(() => snapshot.value?.role === 'host')
const isPlayer = computed(() => snapshot.value?.role === 'player')
const playerLayout = computed(() => !!room || isPlayer.value)
const phoneLayout = computed(() => playerLayout.value || ticketOpen.value)
const playStage = computed(() => screen.value === 'game' && !!snapshot.value?.game && snapshot.value.game.phase !== 'lobby')
const waitingStage = computed(() => screen.value === 'game' && !playStage.value)
const roundScene = computed(() => playStage.value && ['round', 'themes', 'roundComplete'].includes(snapshot.value?.game?.phase ?? ''))
const playerInRound = computed(() => isPlayer.value && playStage.value && !restoringSeat.value)
const playerRoundScreen = computed(() => {
  const game = snapshot.value?.game
  return playerInRound.value && !!(game?.paused || game?.event || game?.question || game?.phase === 'preparing')
})
const playerRemote = computed(() => playerRoundScreen.value && !snapshot.value?.game?.paused)
const playerBoard = computed(() => playerInRound.value && !playerRoundScreen.value &&
  ['building', 'waiting', 'field'].includes(snapshot.value?.game?.phase ?? ''))
const playerLobby = computed(() => isPlayer.value && waitingStage.value && !restoringSeat.value)
const playerGame = computed(() => playerInRound.value && !roundScene.value && !playerRoundScreen.value)
const playerSurface = computed(() => playerLayout.value && (
  !playStage.value || restoringSeat.value || snapshot.value?.game?.paused || snapshot.value?.game?.question || snapshot.value?.game?.event
  || ['round', 'themes', 'building', 'waiting', 'field', 'preparing', 'roundComplete', 'roundSummary', 'final', 'finished'].includes(snapshot.value?.game?.phase ?? '')
))
const mainSurface = ref<HTMLElement>()
watch([playerLobby, joinMode], () => {
  if (phoneLayout.value && mainSurface.value) mainSurface.value.scrollTop = 0
}, { flush: 'post' })
const legacyViewportHeight = ref<number>()
watch(phoneLayout, (enabled, _, onCleanup) => {
  if (!enabled || CSS.supports('height', '100dvh')) return
  const viewport = window.visualViewport
  function measure() {
    if (!viewport || viewport.scale === 1) legacyViewportHeight.value = viewport?.height ?? window.innerHeight
  }
  measure()
  window.addEventListener('resize', measure)
  viewport?.addEventListener('resize', measure)
  onCleanup(() => {
    window.removeEventListener('resize', measure)
    viewport?.removeEventListener('resize', measure)
    legacyViewportHeight.value = undefined
  })
}, { immediate: true })
const ownName = computed(() => snapshot.value?.players.find(player => player.id === snapshot.value?.playerId)?.name)
const lobbyStatus = computed(() => !connected.value ? 'Подключаемся…' : snapshot.value?.game?.startReview ? 'Ведущий проверяет пак' : 'Ожидаем старта игры')
const recoveryCodeGroups = computed(() => snapshot.value?.recoveryCode?.match(/.{1,8}/g) ?? [])
const groupedRecovery = computed(() => recoveryCodeGroups.value.join('–'))
const firstName = computed(() => snapshot.value?.players.find(player =>
  player.connected && player.id === snapshot.value?.game?.settings.first)?.name)
const plannedWarmup = computed(() => {
  const game = snapshot.value?.game
  const warmup = game?.settings.warmup
  if (!warmup?.enabled) return
  const topics = game?.warmupTopics ?? []
  const topic = topics.find(t => t.id === warmup.topic)
  const replacement = warmupReplacements(topics, topic, game?.eventCapacity).find(t => t.id === warmup.replacement)
  return { topic, replacement }
})

function openRename() {
  hostNameDraft.value = snapshot.value?.hostName ?? ''
  renameOpen.value = true
}
async function renameHost() {
  try {
    await api('/host/name', { name: hostNameDraft.value })
    renameOpen.value = false
  } catch { error.value = 'Не удалось изменить имя ведущего.' }
}
async function removeSeat() {
  if (!snapshot.value || !playerToRemove.value) return
  try {
    await api('/rooms/' + snapshot.value.roomId + '/players/' + playerToRemove.value.id, undefined, 'DELETE')
    playerToRemove.value = undefined
  } catch { error.value = 'Не удалось удалить игрока.' }
}
async function copyRecovery() {
  if (!snapshot.value?.recoveryCode) return
  const value = snapshot.value.recoveryCode
  let copied = false
  try {
    await navigator.clipboard.writeText(value)
    copied = true
  } catch {
    // Clipboard API is unavailable on plain HTTP over the local network.
    const field = document.createElement('textarea')
    const previous = document.activeElement
    field.value = value
    field.readOnly = true
    field.style.cssText = 'position:fixed;inset:0 auto auto -9999px'
    document.body.append(field)
    field.select()
    try { copied = document.execCommand('copy') }
    catch { /* Leave the visible code selected for manual copying. */ }
    finally {
      field.remove()
      if (previous instanceof HTMLElement) previous.focus({ preventScroll: true })
    }
  }
  if (!copied) {
    const code = document.querySelector('#recovery-value')
    if (code) {
      const range = document.createRange()
      range.selectNodeContents(code)
      getSelection()?.removeAllRanges()
      getSelection()?.addRange(range)
    }
  }
  recoveryFeedback.value = copied ? 'Код скопирован' : 'Скопируйте выделенный код'
  window.clearTimeout(recoveryCopyTimer)
  recoveryCopyTimer = window.setTimeout(() => { recoveryFeedback.value = '' }, 2200)
}

const connected = ref(false)
const copied = ref(false)
let inviteFeedbackTimer: number | undefined
const receivedAt = ref(0)
const packInput = ref<HTMLInputElement>()
const settingsBox = ref(false)
const settingsDialog = ref<HTMLDialogElement>()
const settingsSaveError = ref('')
const startConfirmation = ref(false)
const starting = ref(false)
const startPlayerIndex = ref(0)
const startPlayers = computed(() => snapshot.value?.players.filter(player => player.connected) ?? [])
const startPlayersLabel = computed(() => startPlayers.value[startPlayerIndex.value - 1]?.name ?? 'Игроков · ' + startPlayers.value.length)
watch(() => pageVisible.value && startConfirmation.value && screen.value === 'game' && startPlayers.value.length > 0, (open, _, onCleanup) => {
  startPlayerIndex.value = 0
  if (!open) return
  const interval = window.setInterval(() => {
    startPlayerIndex.value = (startPlayerIndex.value + 1) % (startPlayers.value.length + 1)
  }, 500)
  onCleanup(() => window.clearInterval(interval))
})
async function showSettings() {
  settingsSaveError.value = ''
  settingsBox.value = true
  await nextTick()
  settingsDialog.value?.showModal()
}
function hideSettings() {
  settingsDialog.value?.close()
  settingsBox.value = false
}
function saveSettings(settings: GameView['settings']) {
  if (send('room.settings', settings)) {
    hideSettings()
    return
  }
  settingsSaveError.value = connected.value
    ? 'Не удалось отправить настройки. Повторите попытку.'
    : 'Связь с сервером прервалась. Дождитесь подключения и повторите попытку.'
}
function startGame() {
  starting.value = send('room.start')
}
const checking = ref(false)
type CheckIssue = { id?: string; code: string; cards?: string[]; mime?: string | null }
type CheckAsset = { id: string; mime: string; cards: string[] }
const checkResult = ref<{ total: number; issues: CheckIssue[] }>()
const checkProgress = ref<{ done: number; total: number }>()
let packCheck: AbortController | undefined
watch(() => snapshot.value?.game?.phaseId, () => {
  // Another host tab can replace the pack while these controls are open.
  if (settingsBox.value) hideSettings()
  startConfirmation.value = false
  starting.value = false
  packCheck?.abort()
  checkResult.value = undefined
})
function checkIssueTitle(issue: CheckIssue) {
  if (issue.mime?.startsWith('video/')) return 'Видео недоступно'
  if (issue.mime?.startsWith('audio/')) return 'Аудио недоступно'
  if (issue.mime?.startsWith('image/')) return 'Изображение недоступно'
  return issue.id ? 'Вложение недоступно' : 'Проверка прервана'
}
const inviteOrigin = ref('')
const networkBusy = ref(false)
const networkHint = ref('')
const networkHintDismissed = ref(false)
async function refreshNetwork() {
  if (networkBusy.value) return
  networkBusy.value = true
  networkHintDismissed.value = false
  copied.value = false
  try {
    const { origin } = await api<{origin: string | null}>('/host/network')
    inviteOrigin.value = origin ?? ''
    networkHint.value = origin ? '' : 'LAN-адрес недоступен. Проверьте сеть и адрес прослушивания сервера.'
  } catch {
    inviteOrigin.value = ''
    networkHint.value = 'Не удалось получить адрес компьютера. Обновите ссылку или укажите адрес вручную.'
  } finally { networkBusy.value = false }
}
watch(() => isHost.value, host => { if (host) void refreshNetwork() }, { immediate: true })
const invite = computed(() => snapshot.value && inviteOrigin.value ? inviteOrigin.value.replace(/\/$/, '') + '/join/' + snapshot.value.roomId : '')
const reconnectDelays = [1500, 3000, 6000, 12000]
const reconnectExhausted = ref(false)
const reconnecting = ref(false)
const waitingForNetwork = ref(false)
const initializationFailed = ref(false)
const checkingInvitation = ref(false)
const commandNotice = ref('')
const heartbeatInterval = 3000
const heartbeatTimeout = 10000
const stableConnectionTime = 30000
const commandTimeout = 6000
const maxCommands = 16
let reconnectAttempt = 0
let recoveringHost = false
const buzzPhase = ref<string>()
let channel: WebSocket | undefined
let retry: number | undefined
let socketDeadline: number | undefined
let heartbeatTimer: number | undefined
let checkSession: AbortController | undefined
let initializeCheck: AbortController | undefined
let invitationCheck: AbortController | undefined
let needsInitialization = true
let pageActive = true
let resumeSocket = false
let lastTraffic = 0
let stableSince: number | undefined
let resumeGrace = 0

interface PendingCommand {
  type: string
  phaseId: string
  fingerprint: string
  timer?: number
}

const pendingCommands = new Map<string, PendingCommand>()
const changesScore = (type: string) => type === 'score.adjust' || type === 'score.transfer'

function cancelRetry() {
  if (retry !== undefined) diagnostic('socket.retry_cancelled', { hidden: document.hidden })
  clearTimeout(retry)
  retry = undefined
}

function viewPath(view: Pick<Snapshot, 'roomId' | 'role'>) {
  return '/rooms/' + view.roomId + '/state?role=' + view.role
}

function updateCommandNotice() {
  commandNotice.value = [...pendingCommands.values()].some(command => command.timer === undefined)
    ? 'Сервер ещё не подтвердил действие. Проверьте состояние игры. Для повтора отправьте то же действие.' : ''
}

function dismissCommandNotice() {
  for (const [id, command] of pendingCommands) {
    if (command.timer === undefined) pendingCommands.delete(id)
  }
  updateCommandNotice()
}

function forgetCommands(phaseId?: string) {
  for (const [id, command] of pendingCommands) {
    if (phaseId && (command.phaseId === phaseId || changesScore(command.type))) continue
    clearTimeout(command.timer)
    if (command.type === 'room.start') starting.value = false
    pendingCommands.delete(id)
  }
  updateCommandNotice()
}

function releaseChannel() {
  buzzPhase.value = undefined
  channel = undefined
  connected.value = false
  starting.value = false
  clearTimeout(socketDeadline)
  clearInterval(heartbeatTimer)
  for (const command of pendingCommands.values()) {
    clearTimeout(command.timer)
    command.timer = undefined
  }
  updateCommandNotice()
}

function endSession(missing: boolean) {
  const reopenHost = missing && snapshot.value?.role === 'host'
  snapshot.value = undefined
  restoringSeat.value = false
  reconnectExhausted.value = false
  reconnecting.value = false
  forgetCommands()
  if (reopenHost) {
    closeTarget.value = undefined
    uploadFailure.value = ''
    uploadNotice.value = ''
    startConfirmation.value = false
    displayLinkOpen.value = false
    settingsBox.value = false
    playerToRemove.value = undefined
    // A stale host/home response must not create a tight HTTP → socket → 4002 loop.
    if (recoveringHost) {
      recoveringHost = false
      needsInitialization = false
      initializationFailed.value = true
      error.value = 'Комната снова недоступна. Повторите подключение.'
      return
    }
    recoveringHost = true
    needsInitialization = true
    void initializeSession()
    return
  }
  if (room && !missing) {
    joinMode.value = 'code'
    joinError.value = ''
    error.value = 'Место недоступно в этой вкладке. Вернитесь по коду или запросите возврат у ведущего.'
    void refreshInvitation()
    return
  }
  invitation.value = undefined
  joinMode.value = 'name'
  error.value = displayRoom ? 'Получите новую ссылку общего экрана у ведущего.'
    : room ? 'Комната недоступна. Проверьте ссылку приглашения.'
    : 'Откройте актуальную ссылку ведущего из терминала.'
  initializationFailed.value = true
}

function scheduleReconnect(immediate = false) {
  if (!pageActive || document.hidden || retry !== undefined || channel || checkSession || !snapshot.value) return
  const backoff = reconnectDelays[reconnectAttempt]
  if (backoff === undefined) {
    if (!reconnectExhausted.value) diagnostic('socket.retry_exhausted', { attempts: reconnectAttempt })
    reconnectExhausted.value = true
    reconnecting.value = false
    restoringSeat.value = false
    return
  }
  reconnecting.value = true
  waitingForNetwork.value = !navigator.onLine
  if (waitingForNetwork.value) return
  const delay = immediate ? 0 : backoff
  diagnostic('socket.retry_scheduled', { attempt: reconnectAttempt + 1, delayMs: delay })
  retry = window.setTimeout(() => {
    retry = undefined
    if (!pageActive || document.hidden || !snapshot.value) return
    reconnectAttempt++
    openChannel(snapshot.value)
  }, delay)
}

async function revalidateSession(view: Snapshot, open = true) {
  if (checkSession || channel || !pageActive || document.hidden) return
  const controller = new AbortController()
  checkSession = controller
  try {
    await api<Snapshot>(viewPath(view), undefined, 'GET', { signal: controller.signal, timeoutMs: 5000 })
    if (open && !controller.signal.aborted && !document.hidden && pageActive) openChannel(view)
  } catch (failure) {
    if (!controller.signal.aborted && failure instanceof ApiError && [401, 403, 404].includes(failure.status)) {
      diagnostic('socket.session_ended', { status: failure.status })
      endSession(failure.status === 404)
    }
  } finally {
    checkSession = undefined
    if (!channel) scheduleReconnect()
  }
}

function failChannel(socket: WebSocket, reason: string) {
  if (channel !== socket) return
  diagnostic('socket.deadline', { reason, hidden: document.hidden })
  releaseChannel()
  socket.close()
  scheduleReconnect()
}

function checkHeartbeat(socket: WebSocket, onResume = false) {
  if (!connected.value || channel !== socket || document.hidden) return
  const now = performance.now()
  if (onResume && !resumeGrace) resumeGrace = now + heartbeatInterval * 2
  if (now - lastTraffic >= heartbeatTimeout && now >= resumeGrace) {
    failChannel(socket, 'heartbeat')
    return
  }
  if (socket.readyState === WebSocket.OPEN) {
    if (socket.bufferedAmount > 64 * 1024) failChannel(socket, 'send_queue')
    else socket.send(JSON.stringify({ v: 1, kind: 'ping' }))
  }
}

function finishCommand(message: { id?: string; kind: string; code?: string }) {
  const command = message.id ? pendingCommands.get(message.id) : undefined
  if (!command || !message.id) return
  clearTimeout(command.timer)
  pendingCommands.delete(message.id)
  updateCommandNotice()
  if (command.type === 'room.start') starting.value = false
  if (message.kind === 'error' && command.type === 'buzz.press' && buzzPhase.value === command.phaseId) buzzPhase.value = undefined
  if (message.kind === 'ack' || message.code === 'SIGNAL_CLOSED') return
  if (message.code === 'STALE_PHASE' && !changesScore(command.type)) return
  const errors: Record<string, string> = {
    INVALID_SETTINGS: 'Настройки не применены. Проверьте состав игроков, разминку и число событий.',
    FINAL_WARMUP_CONFLICT: 'Разминка займёт резерв финала. Выберите другую тему или отключите разминку.',
    INVALID_FINAL_CONFIG: 'Проверьте режим финала в конструкторе или отключите финал в настройках лобби.',
    INVALID_FINAL_BET: 'Проверьте сумму ставки и доступный предел.',
    INVALID_BID: 'Ставка недоступна. Проверьте ставку и свой предел.',
    RISK_PLAYER_REQUIRED: 'Для вопроса без риска нужен игрок. Подключите игрока или установите количество событий в ноль.',
    RECIPIENT_OFFLINE: 'Игрок вне сети. Дождитесь его возвращения или пропустите вопрос.',
    FINAL_ACTION_UNAVAILABLE: 'Этот шаг финала уже изменился. Проверьте текущее состояние игры.',
    SCORE_LIMIT: 'После этого действия счёт выйдет за допустимый предел.',
    STALE_PHASE: 'Изменение очков не принято. Проверьте счёт и при необходимости повторите действие.',
    ROOM_STORAGE_UNAVAILABLE: 'Сервер не подтвердил сохранение партии. Проверьте её состояние и повторите действие.',
  }
  error.value = errors[message.code ?? ''] ?? 'Действие не принято. Проверьте текущее состояние игры.'
}

function openChannel(view: Snapshot) {
  if (channel || !pageActive || document.hidden) return
  cancelRetry()
  const url = new URL('/api/v1/rooms/' + view.roomId + '/live', location.origin)
  url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:'
  url.searchParams.set('role', view.role)
  url.searchParams.set('diag', pageId)
  diagnostic('socket.connect', { attempt: reconnectAttempt, role: view.role })
  let socket: WebSocket
  try { socket = new WebSocket(url) }
  catch {
    diagnostic('socket.error')
    scheduleReconnect()
    return
  }
  channel = socket
  let lastLock: string | null = null
  let revision = -1
  resumeGrace = 0
  socketDeadline = window.setTimeout(() => failChannel(socket, 'connect'), 8000)
  let upgraded = false
  socket.onopen = () => {
    if (channel !== socket) return
    upgraded = true
    diagnostic('socket.open')
    clearTimeout(socketDeadline)
    socketDeadline = window.setTimeout(() => failChannel(socket, 'first_snapshot'), 6000)
  }
  socket.onerror = () => {
    if (channel === socket) diagnostic('socket.error')
  }
  socket.onmessage = event => {
    if (channel !== socket) return
    let message
    try { message = JSON.parse(event.data) }
    catch { return }
    if (!message || message.v !== 1 || !['pong', 'ack', 'error', 'snapshot'].includes(message.kind)) return
    const now = performance.now()
    if (!document.hidden && connected.value) {
      if (stableSince === undefined || now - lastTraffic >= heartbeatTimeout) stableSince = now
      if (now - stableSince >= stableConnectionTime) {
        reconnectAttempt = 0
        recoveringHost = false
      }
    }
    resumeGrace = 0
    lastTraffic = now

    if (message.kind === 'ack' || message.kind === 'error') {
      finishCommand(message)
      return
    }
    if (message.kind !== 'snapshot') return
    const incoming = message.payload as Snapshot | undefined
    if (!incoming || incoming.roomId !== view.roomId || incoming.role !== view.role
        || !Number.isSafeInteger(incoming.revision) || incoming.revision <= revision || !Array.isArray(incoming.players)) return
    // An HTTP upload can publish a newer room state before its queued socket frames.
    // On a new connection always accept the initial snapshot, including after restart.
    if (connected.value && incoming.revision <= (snapshot.value?.revision ?? -1)) return
    revision = incoming.revision
    if (!connected.value) {
      diagnostic('socket.synchronized', { revision })
      socket.send(JSON.stringify({ v:1, kind:'ping' }))
      clearTimeout(socketDeadline)
      stableSince = document.hidden ? undefined : now
      heartbeatTimer = window.setInterval(() => checkHeartbeat(socket), heartbeatInterval)
    }
    reconnectExhausted.value = false
    reconnecting.value = false
    connected.value = true
    restoringSeat.value = false
    const gameReset = incoming.game?.phase === 'lobby' && snapshot.value?.game?.phase !== 'lobby'
    receivedAt.value = now
    snapshot.value = incoming
    forgetCommands(gameReset ? undefined : incoming.game?.phaseId)
    const lock = incoming.game?.signalWindow
    if (incoming.role === 'player' && lock && lock !== lastLock) {
      lastLock = lock
      send('buzz.lockAck', {}, lock)
    }
  }
  socket.onclose = event => {
    if (channel !== socket) return
    diagnostic('socket.closed', { code: event.code, clean: event.wasClean, hidden: document.hidden })
    releaseChannel()
    if (event.code === 4002) endSession(true)
    else if ((!upgraded || event.code === 4001) && snapshot.value && !document.hidden && navigator.onLine) void revalidateSession(snapshot.value, false)
    else scheduleReconnect()
  }
}

function activateConnection(view: Snapshot) {
  snapshot.value = view
  receivedAt.value = performance.now()
  reconnectAttempt = 0
  reconnectExhausted.value = false
  initializationFailed.value = false
  if (pageActive && !document.hidden) openChannel(view)
}

function reconnectManually() {
  if (!snapshot.value || channel || checkSession) return
  diagnostic('socket.manual_retry')
  waitingForNetwork.value = false
  reconnectAttempt = 0
  reconnectExhausted.value = false
  reconnecting.value = true
  cancelRetry()
  void revalidateSession(snapshot.value)
}

async function refreshInvitation() {
  if (!room || snapshot.value || invitationCheck || !pageActive || document.hidden) return
  const controller = new AbortController()
  invitationCheck = controller
  checkingInvitation.value = true
  try {
    const updated = await api<Invitation>('/rooms/' + room + '/invitation', undefined, 'GET', { signal: controller.signal })
    if (controller.signal.aborted || snapshot.value) return
    invitation.value = updated
    if (joinError.value === 'GAME_STARTED' || joinError.value === 'ROOM_FULL') {
      joinError.value = ''
      error.value = ''
    }
  } catch (failure) {
    if (controller.signal.aborted || snapshot.value) return
    if (failure instanceof ApiError && failure.status === 404) endSession(true)
    else error.value = 'Не удалось проверить доступность комнаты. Повторите попытку.'
  } finally {
    checkingInvitation.value = false
    invitationCheck = undefined
  }
}

function suspendConnection() {
  pageVisible.value = false
  pageActive = false
  stopRecoveryCheck()
  cancelRetry()
  checkSession?.abort()
  initializeCheck?.abort()
  invitationCheck?.abort()
  const socket = channel
  resumeSocket = !!socket && connected.value
  releaseChannel()
  if (socket) {
    diagnostic('socket.suspended')
    socket.close()
  }
}

function syncVisibility() {
  if (!pageActive) return
  pageVisible.value = !document.hidden
  if (document.hidden) {
    stableSince = undefined
    cancelRetry()
    stopRecoveryCheck()
    return
  }
  scheduleRecoveryCheck(0)
  if (channel) checkHeartbeat(channel, true)
  else if (resumeSocket && snapshot.value) {
    resumeSocket = false
    reconnecting.value = true
    void revalidateSession(snapshot.value)
  } else if (snapshot.value) scheduleReconnect()
  else if (needsInitialization && (!initializationFailed.value || navigator.onLine)) void initializeSession()
  else if (invitation.value && joinUnavailable.value) void refreshInvitation()
}

function networkOffline() {
  if (!snapshot.value) return
  cancelRetry()
  checkSession?.abort()
  if (channel) failChannel(channel, 'offline')
  else scheduleReconnect()
}

function networkOnline() {
  if (!snapshot.value || channel || checkSession) {
    syncVisibility()
    return
  }
  cancelRetry()
  scheduleReconnect(true)
}

function resumeConnection() {
  pageActive = true
  syncVisibility()
}

let startupAttemptId: string | undefined

function startupAttempt() {
  const saved = history.state?.selfgameStartupAttemptId
  startupAttemptId ??= typeof saved === 'string' ? saved : newId()
  if (saved !== startupAttemptId) {
    try { history.replaceState({ ...history.state, selfgameStartupAttemptId: startupAttemptId }, '') }
    catch { /* Keep the attempt in this document if browser history is unavailable. */ }
  }
  return startupAttemptId
}

async function initializeSession() {
  if (initializeCheck || !pageActive || document.hidden) return
  const controller = new AbortController()
  initializeCheck = controller
  busy.value = true
  initializationFailed.value = false
  error.value = ''
  const options = { signal: controller.signal }
  const role = displayRoom ? 'display' : room ? 'player' : 'host'
  try {
    if (room) {
      try {
        const view = await api<Snapshot>(viewPath({ roomId: room, role: 'player' }), undefined, 'GET', options)
        restoringSeat.value = true
        activateConnection(view)
      } catch (failure) {
        if (!(failure instanceof ApiError) || failure.status !== 401) throw failure
        invitation.value = await api<Invitation>('/rooms/' + room + '/invitation', undefined, 'GET', options)
      }
    } else {
      const secret = new URLSearchParams(location.hash.slice(1)).get(role)
      const statePath = displayRoom ? viewPath({ roomId: displayRoom, role: 'display' }) : '/host/home'
      const sessionPath = displayRoom ? '/rooms/' + displayRoom + '/display/session' : '/host/session'
      let enrollmentError: unknown
      if (secret) {
        try { await api(sessionPath, { secret, attemptId: startupAttempt() }, 'POST', options) }
        catch (failure) { enrollmentError = failure }
      }
      const view = await api<Snapshot>(statePath, undefined, 'GET', options).catch(failure => {
        throw enrollmentError ?? failure
      })
      if (secret) {
        try { history.replaceState(null, '', location.pathname + location.search) }
        catch { /* The session is established even if the link fragment cannot be removed. */ }
        startupAttemptId = undefined
      }
      activateConnection(view)
    }
    needsInitialization = false
  } catch (failure) {
    if (controller.signal.aborted) return
    initializationFailed.value = true
    diagnostic('session.initialization_failed', { status: failure instanceof ApiError ? failure.status : null, role })
    const rejected = failure instanceof ApiError && [401, 403, 404].includes(failure.status)
    ticketOpen.value = rejected && !room && !displayRoom && !new URLSearchParams(location.hash.slice(1)).has('host')
    needsInitialization = !rejected && !navigator.onLine
    error.value = !rejected ? 'Связь с сервером не установлена. Повторите подключение.'
      : displayRoom ? 'Получите новую ссылку общего экрана у ведущего.'
      : room ? 'Комната недоступна. Проверьте ссылку приглашения.' : 'Откройте ссылку ведущего из терминала.'
  } finally {
    initializeCheck = undefined
    busy.value = false
    if (controller.signal.aborted && pageActive && !document.hidden && needsInitialization) void initializeSession()
  }
}

watch(() => pageVisible.value && waitingStage.value && !startConfirmation.value && !settingsBox.value
  && !displayLinkOpen.value && !restoringSeat.value && uploadProgress.value === undefined && snapshot.value?.role !== 'display'
  ? snapshot.value?.packTopics?.length ?? 0 : 0, (count, _, onCleanup) => {
  if (count < 2) return
  const interval = window.setInterval(() => {
    topicIndex.value = (topicIndex.value + 1) % count
  }, 2000)
  onCleanup(() => window.clearInterval(interval))
}, { immediate: true })

onMounted(() => {
  window.addEventListener('pagehide', suspendConnection)
  window.addEventListener('pageshow', resumeConnection)
  window.addEventListener('offline', networkOffline)
  window.addEventListener('online', networkOnline)
  document.addEventListener('visibilitychange', syncVisibility)
  void initializeSession()
})

onUnmounted(() => {
  clearTimeout(recoveryCopyTimer)
  clearTimeout(inviteFeedbackTimer)
  activeUpload?.request?.abort()
  packCheck?.abort()
  window.removeEventListener('pagehide', suspendConnection)
  window.removeEventListener('pageshow', resumeConnection)
  window.removeEventListener('offline', networkOffline)
  window.removeEventListener('online', networkOnline)
  document.removeEventListener('visibilitychange', syncVisibility)
  suspendConnection()
})

let entryAttempt: { fingerprint: string; id: string } | undefined

async function join() {
  if (busy.value || !room || recoveryRequest.value) return
  joinError.value = ''
  busy.value = true
  error.value = ''
  try {
    const base = '/rooms/' + room
    const mode = joinMode.value
    const payload = mode === 'code' ? { code: recovery.value.replace(/–/g, '').trim() } : { name: name.value.trim() }
    const path = mode === 'code' ? '/recover' : mode === 'request' ? '/recover/name' : '/join'
    const fingerprint = JSON.stringify([room, mode, payload])
    if (entryAttempt?.fingerprint !== fingerprint) entryAttempt = { fingerprint, id: newId() }
    const attemptId = entryAttempt.id
    const response = await api<{requestId?:string}>(base + path, { ...payload, attemptId })
    entryAttempt = undefined
    if (response.requestId) {
      recoveryClaimId = attemptId
      recoveryRequest.value = response.requestId
      recoveryUntil = Date.now() + 120000
      recoveryAccepted = false
      scheduleRecoveryCheck()
      return
    }
    activateConnection(await api<Snapshot>(base + '/state?role=player'))
  } catch (failure) {
    const code = failure instanceof ApiError ? failure.code : ''
    if (failure instanceof ApiError && failure.status >= 400 && failure.status < 500
        && failure.status !== 408 && failure.status !== 429) entryAttempt = undefined
    const messages: Record<string, string> = {
      ROOM_FULL: 'Все места заняты.',
      INVALID_NAME: 'Введите имя от 1 до 24 символов.',
      RECOVERY_CODE_INVALID: 'Проверьте код и попробуйте ещё раз.',
      GAME_STARTED: 'Партия уже началась. Если у вас есть место, воспользуйтесь повторным входом.',
      RECOVERY_UNAVAILABLE: 'Место с таким именем не найдено или игрок ещё подключён.',
      RECOVERY_PENDING: 'Запрос по этому месту уже ждёт решения ведущего.',
      RECOVERY_EXPIRED: 'Время запроса истекло. Отправьте новый запрос ведущему.',
      RECOVERY_RATE_LIMIT: 'Слишком много попыток. Подождите и попробуйте снова.',
      REQUEST_TIMEOUT: 'Сервер долго не отвечает. Попробуйте войти ещё раз.',
    }
    joinError.value = code
    if (code === 'NAME_TAKEN') {
      joinConflictPackName.value = failure instanceof ApiError ? failure.packName ?? '' : ''
      await nextTick()
      nameConflictTitle.value?.focus()
    } else error.value = messages[code] ?? 'Не удалось войти в комнату.'
  } finally {
    busy.value = false
  }
}

function send(type: string, payload: object = {}, phaseId = snapshot.value?.game?.phaseId) {
  const socket = channel
  if (!phaseId || !connected.value || socket?.readyState !== WebSocket.OPEN) return false
  if (socket.bufferedAmount > 64 * 1024) {
    failChannel(socket, 'send_queue')
    return false
  }
  if (type === 'buzz.lockAck' || type === 'media.playback') {
    socket.send(JSON.stringify({ id: newId(), type, phaseId, payload }))
    return true
  }
  const fingerprint = JSON.stringify([type, changesScore(type) ? '' : phaseId, payload])
  const previous = [...pendingCommands].find(([, command]) => command.fingerprint === fingerprint)
  if (previous?.[1].timer !== undefined) return false
  if (!previous && pendingCommands.size >= maxCommands) {
    const expired = [...pendingCommands].find(([, command]) => command.timer === undefined)
    if (expired) pendingCommands.delete(expired[0])
    else {
      error.value = 'Дождитесь подтверждения отправленных действий.'
      return false
    }
  }
  const id = previous?.[0] ?? newId()
  const command: PendingCommand = { type, phaseId: previous?.[1].phaseId ?? phaseId, fingerprint }
  command.timer = window.setTimeout(() => {
    command.timer = undefined
    if (type === 'room.start') starting.value = false
    if (type === 'buzz.press' && buzzPhase.value === phaseId) buzzPhase.value = undefined
    diagnostic('socket.command_timeout', { type })
    updateCommandNotice()
  }, commandTimeout)
  pendingCommands.set(id, command)
  if (type === 'buzz.press') buzzPhase.value = phaseId
  if (previous) updateCommandNotice()
  error.value = ''
  socket.send(JSON.stringify({ id, type, phaseId: command.phaseId, payload }))
  return true
}
function transferPack(file: File, operation: NonNullable<typeof activeUpload>) {
  return new Promise<{ status: number; body: (Snapshot & {error?: {code?: string}}) | null }>((resolve, reject) => {
    const request = new XMLHttpRequest()
    let progressTimer: number | undefined
    let transferred = false
    function timeout(code: 'UPLOAD_TIMEOUT' | 'REQUEST_TIMEOUT') {
      diagnostic('pack.upload_timeout', { operationId: operation.id, code, percent: uploadProgress.value })
      reject(new ApiError(0, code))
      request.abort()
    }
    function waitForUploadProgress() {
      clearTimeout(progressTimer)
      progressTimer = window.setTimeout(() => timeout('UPLOAD_TIMEOUT'), 35000)
    }
    function finishTransfer() {
      if (transferred) return
      transferred = true
      clearTimeout(progressTimer)
      uploadProgress.value = Math.max(30, uploadProgress.value ?? 0)
      diagnostic('pack.uploaded', { operationId: operation.id, bytes: file.size })
    }
    request.open('POST', '/api/v1/rooms')
    operation.request = request
    operation.finishTransfer = finishTransfer
    request.responseType = 'json'
    // Let the server report its own receive/preparation deadline first.
    request.timeout = 19 * 60 * 1000
    request.setRequestHeader('X-SelfGame-Page', pageId)
    request.setRequestHeader('X-SelfGame-Import', operation.id)
    let reported = 0
    request.upload.onprogress = event => {
      if (transferred) return
      if (event.lengthComputable && event.total) {
        uploadProgress.value = Math.max(uploadProgress.value ?? 0, Math.min(29, Math.round(event.loaded / event.total * 30)))
        uploadBytes.value = uploadSize(event.loaded) + ' / ' + uploadSize(event.total)
        if (event.loaded - reported >= 32 * 1024 * 1024) {
          reported = event.loaded
          diagnostic('pack.uploading', { operationId: operation.id, bytes: event.loaded, total: file.size })
        }
        if (event.loaded >= event.total) { finishTransfer(); return }
      }
      waitForUploadProgress()
    }
    request.upload.onload = finishTransfer
    request.onload = () => resolve({ status: request.status, body: request.response })
    request.onerror = () => reject(new ApiError(0, 'UPLOAD_FAILED'))
    request.onabort = () => reject(new DOMException('Import cancelled', 'AbortError'))
    request.ontimeout = () => timeout(transferred ? 'REQUEST_TIMEOUT' : 'UPLOAD_TIMEOUT')
    request.onloadend = () => clearTimeout(progressTimer)
    waitForUploadProgress()
    try { request.send(file) }
    catch (failure) { clearTimeout(progressTimer); reject(failure) }
  })
}
function applyPreparedPack(view: Snapshot) {
  if (snapshot.value?.role !== 'host' || view.roomId !== snapshot.value.roomId) return
  if (view.revision > snapshot.value.revision) snapshot.value = view
  checkResult.value = undefined
  topicIndex.value = 0
  uploadFailure.value = ''
  uploadNotice.value = ''
}

function openPreparedPack(view: Snapshot) {
  applyPreparedPack(view)
  screen.value = 'game'
}

async function uploadPack(file?: File) {
  dragging.value = false
  if (!file || busy.value || activeUpload) return
  busy.value = true
  uploadName.value = file.name
  uploadProgress.value = 0
  uploadDetail.value = ''
  uploadTopics.value = undefined
  uploadBytes.value = uploadSize(0) + ' / ' + uploadSize(file.size)
  const operation = { id: newId() }
  activeUpload = operation
  diagnostic('pack.upload_started', { operationId: operation.id, bytes: file.size })
  uploadFailure.value = ''
  uploadNotice.value = ''
  error.value = ''
  try {
    const response = await transferPack(file, operation)
    if (response.status < 200 || response.status >= 300 || !response.body) {
      const code = response.body?.error?.code
      diagnostic('pack.upload_failed', { operationId: operation.id, status: response.status, code, percent: uploadProgress.value })
      if (code !== 'IMPORT_CANCELLED') showUploadFailure(code)
      return
    }
    uploadProgress.value = 100
    applyPreparedPack(response.body)
    diagnostic('pack.ready', { operationId: operation.id, revision: response.body.revision })
  } catch (failure) {
    diagnostic(failure instanceof DOMException && failure.name === 'AbortError' ? 'pack.upload_cancelled' : 'pack.upload_failed',
      { operationId: operation.id, percent: uploadProgress.value, code: failure instanceof ApiError ? failure.code : undefined })
    if (!(failure instanceof DOMException && failure.name === 'AbortError')) {
      showUploadFailure(failure instanceof ApiError ? failure.code : 'UPLOAD_FAILED')
    }
  } finally {
    activeUpload = undefined
    uploadCancelling.value = false
    if ((uploadProgress.value === 100 || uploadFailure.value) && !window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
      // Let even a very fast import paint its final status before the ticket leaves.
      await new Promise(resolve => window.setTimeout(resolve, 280))
    }
    if (uploadFailure.value) uploadNotice.value = uploadFailure.value
    busy.value = false
    uploadProgress.value = undefined
  }
}

function showUploadFailure(code?: string) {
  const messages: Record<string, string> = {
    IMPORT_BUSY: 'Пак уже загружается в другой вкладке. Дождитесь окончания загрузки.',
    GAME_ACTIVE: 'Партия уже идёт. Загрузите другой пак после завершения игры.',
    GAME_CHANGED: 'Состояние комнаты изменилось во время подготовки. Проверьте лобби и повторите загрузку.',
    ROOM_STORAGE_UNAVAILABLE: 'Сервер не подтвердил сохранение пака. Проверьте лобби перед повтором.',
    UPLOAD_TIMEOUT: 'Загрузка или подготовка пака заняла слишком много времени. Проверьте лобби перед повтором.',
    IMPORT_TIMEOUT: 'Подготовка пака заняла слишком много времени. Проверьте лобби перед повтором.',
    PREPARATION_TIMEOUT: 'Подготовка пака заняла слишком много времени. Проверьте лобби перед повтором.',
    REQUEST_TIMEOUT: 'Сервер не успел подтвердить загрузку. Проверьте лобби перед повтором.',
    UPLOAD_FAILED: 'Связь прервалась во время загрузки. Проверьте лобби перед повтором.',
    FILE_TOO_LARGE: 'Архив или одно из вложений превышает допустимый размер.',
    ARCHIVE_TOO_LARGE: 'Архив превышает допустимый размер.',
    MEDIA_TOO_LARGE: 'Вложение превышает допустимый размер.',
  }
  uploadFailure.value = (code && messages[code]) || (code === 'PACK_INCOMPLETE'
    ? 'Не удалось собрать все раунды. Проверьте название пака, количество готовых тем и повторы названий в конструкторе.'
    : 'Не удалось прочитать ZIP. Выберите другой архив или экспортируйте пак заново.')
}

type MediaProbeFailure = { reason: 'timeout' | 'cancelled' | 'load_error'; mediaCode?: number }

function probeMedia(asset: CheckAsset, source: string, signal: AbortSignal): Promise<MediaProbeFailure | undefined> {
  return new Promise(resolve => {
    if (signal.aborted) { resolve({ reason: 'cancelled' }); return }
    const picture = asset.mime.startsWith('image/')
    const element = picture ? new Image() : document.createElement(asset.mime.startsWith('audio/') ? 'audio' : 'video')
    const timer = window.setTimeout(() => finish({ reason: 'timeout' }), 10000)
    const cancel = () => finish({ reason: 'cancelled' })
    function finish(failure?: MediaProbeFailure) {
      window.clearTimeout(timer)
      signal.removeEventListener('abort', cancel)
      element.onerror = element.onload = null
      if (element instanceof HTMLMediaElement) {
        element.onloadeddata = null
        element.removeAttribute('src')
        element.load()
      } else element.removeAttribute('src')
      resolve(failure)
    }
    if (element instanceof HTMLMediaElement) {
      element.preload = 'auto'
      element.onloadeddata = () => finish()
    } else element.onload = () => finish()
    element.onerror = () => finish({
      reason: 'load_error',
      mediaCode: element instanceof HTMLMediaElement ? element.error?.code : undefined,
    })
    signal.addEventListener('abort', cancel, { once: true })
    element.src = source
  })
}

async function checkPack(deep: boolean) {
  const roomView = snapshot.value
  if (!roomView || checking.value) return
  const controller = new AbortController()
  packCheck = controller
  const operationId = newId()
  diagnostic('pack.check_started', { operationId, deep })
  const deadline = window.setTimeout(() => controller.abort(new ApiError(0, 'REQUEST_TIMEOUT')), 240000)
  checking.value = true
  checkResult.value = undefined
  error.value = ''
  try {
    const result = await api<{total: number; issues: CheckIssue[]; media?: CheckAsset[]}>
      ('/rooms/' + roomView.roomId + '/check' + (deep ? '?probe=true' : ''), {}, 'POST',
        { signal: controller.signal, timeoutMs: 140000, operationId })
    const assets = result.media ?? []
    checkProgress.value = { done: result.total - assets.length, total: result.total }
    for (const issue of result.issues) {
      diagnostic('pack.server_media_failed', { operationId, assetId: issue.id, mime: issue.mime, code: issue.code })
    }
    if (deep) diagnostic('pack.browser_media_check', { operationId, total: assets.length })
    let next = 0
    await Promise.all(Array.from({length: Math.min(4, assets.length)}, async () => {
      while (!controller.signal.aborted && next < assets.length) {
        const asset = assets[next++]
        const failure = await probeMedia(asset, mediaPath(roomView, asset.id) + '&preflight=true', controller.signal)
        if (failure && failure.reason !== 'cancelled') {
          diagnostic('pack.browser_media_failed', { operationId, assetId: asset.id, mime: asset.mime, ...failure })
          result.issues.push({ id: asset.id, cards: asset.cards, mime: asset.mime, code: 'BROWSER_MEDIA_UNREADABLE' })
        }
        if (checkProgress.value && !controller.signal.aborted) {
          const done = ++checkProgress.value.done
          if (done % 25 === 0) diagnostic('pack.browser_media_check', { operationId, done, total: result.total })
        }
      }
    }))
    if (controller.signal.aborted) throw controller.signal.reason
    checkResult.value = result
    diagnostic('pack.check_finished', { operationId, total: result.total, issues: result.issues.length })
    if (result.issues.length) error.value = `Проверка пака выявила проблемы с вложениями: ${result.issues.length}. Подробности — в настройках лобби.`
  } catch (failure) {
    diagnostic('pack.check_stopped', { operationId, done: checkProgress.value?.done, code: failure instanceof ApiError ? failure.code : undefined })
    if (!controller.signal.aborted || failure instanceof ApiError) error.value = 'Проверка пака не завершилась. Повторите попытку.'
  } finally {
    clearTimeout(deadline)
    packCheck = undefined
    checking.value = false
    checkProgress.value = undefined
  }
}

function togglePackCheck(deep = false) {
  if (packCheck) packCheck.abort()
  else void checkPack(deep)
}

async function copyInvite() {
  const field = document.querySelector<HTMLInputElement>('#invite')
  let success = false
  try {
    await navigator.clipboard.writeText(invite.value)
    success = true
  } catch {
    field?.focus()
    field?.select()
    try { success = document.execCommand('copy') } catch { /* Leave the selected link available. */ }
  }
  if (!success) return
  copied.value = true
  window.clearTimeout(inviteFeedbackTimer)
  inviteFeedbackTimer = window.setTimeout(() => { copied.value = false }, 2500)
}

</script>

<template>
  <div class="app-layout" :class="{ 'waiting-layout': waitingStage, 'phone-app': phoneLayout, 'player-remote-layout': playerRemote }"
    :style="{ '--legacy-viewport-height': legacyViewportHeight === undefined ? undefined : legacyViewportHeight + 'px' }">
  <header class="app-header" :class="{ 'player-header': playerLayout }"><strong class="brand"><img src="/icon-packs.png" alt="">Своя игра</strong><nav v-if="snapshot?.role === 'host' && !playStage" class="mode-control" aria-label="Раздел приложения">
    <button :aria-pressed="screen === 'game'" @click="screen = 'game'">Игра</button>
    <button :aria-pressed="screen === 'builder'" @click="builderOpened = true; screen = 'builder'">Конструктор</button>
  </nav><small v-if="playerLayout" class="header-context player-room-id">Комната <strong>{{ (room || snapshot?.roomId || '').slice(0,4).toUpperCase() }}</strong></small><small v-else-if="displayRoom || snapshot?.role === 'display'" class="header-context">Общий экран</small><small v-else-if="playStage && isHost" class="header-context">Ведущий · {{ snapshot?.hostName }}</small></header>
  <UiToast v-if="error" :placement="playerToastPlacement" :message="error" @close="error = ''"/>
  <UiToast v-if="reconnectExhausted || reconnecting" placement="top" require-action
    :message="reconnectExhausted ? 'Связь с сервером потеряна.' : waitingForNetwork ? 'Ожидаем подключения к сети.' : 'Восстанавливаем связь с сервером…'">
    <button v-if="reconnectExhausted || waitingForNetwork" type="button" class="toast-reconnect" @click="reconnectManually"><UiIcon name="reconnect"/> Повторить подключение</button>
  </UiToast>
  <UiToast v-if="commandNotice" :placement="playerToastPlacement" :message="commandNotice" require-action>
    <button type="button" @click="dismissCommandNotice">Проверено</button>
  </UiToast>
  <UiToast v-if="settingsSaveError" :message="settingsSaveError" @close="settingsSaveError = ''"/>
  <UiToast v-if="uploadNotice" :message="uploadNotice" @close="uploadNotice = ''"/>
  <main ref="mainSurface" :data-special="playStage ? snapshot?.game?.question?.specialKind ?? snapshot?.game?.specialIntro?.kind ?? (snapshot?.game?.event ? snapshot.game.phase : undefined) : undefined"
    :class="{ 'phone-layout': phoneLayout, 'waiting-surface': waitingStage, 'playing-surface': playStage, 'player-start-surface': playerSurface,
      'round-scene-surface': roundScene, 'player-lobby-surface': playerLobby, 'player-game-surface': playerGame,
      'player-board-surface': playerBoard, 'player-meta-surface': playerLobby || playerInRound,
      'seat-recovery-surface': !snapshot && room && joinMode !== 'name' && joinError !== 'NAME_TAKEN' }">
    <div v-if="playerSurface || waitingStage || roundScene" class="ambient-shapes" aria-hidden="true"></div>
    <input v-if="snapshot?.role === 'host'" ref="packInput" type="file" accept=".zip,application/zip" hidden @change="uploadPack(($event.target as HTMLInputElement).files?.[0]); ($event.target as HTMLInputElement).value = ''">
    <div v-if="builderOpened" v-show="screen === 'builder' && !!snapshot" class="builder-surface">
      <Builder :active="screen === 'builder' && !!snapshot" @play="openPreparedPack" />
    </div>
    <Transition name="pack-ticket" @before-leave="el => el.setAttribute('inert', '')">
      <section v-if="screen === 'game' && isHost && waitingStage && uploadProgress !== undefined"
        class="panel upload-ticket" :class="{ failed: uploadFailure, ready: uploadProgress === 100 }"
        @dragover.prevent @drop.prevent>
        <div class="panel-head">
          <h1>Готовим игру</h1>
          <small class="upload-filename" :title="uploadName"><UiIcon name="zip"/>{{ uploadName }}</small>
        </div>
        <div class="upload-progress" role="status">
          <div class="upload-stub" role="progressbar" aria-label="Подготовка пака" :aria-valuenow="uploadProgress">
            <UiIcon name="zip"/>
            <strong>{{ uploadProgress }}%</strong>
            <small>{{ uploadFailure ? 'Ошибка' : uploadProgress === 100 ? 'Пак готов' : importStage === 0 ? uploadBytes : importStage === 1 ? uploadTopicsLabel : importStage === 2 ? 'Сборка пака' : 'Почти готово' }}</small>
            <div class="upload-track"><i :style="{ transform: 'scaleX(' + uploadProgress / 100 + ')' }"/></div>
          </div>
          <ol aria-label="Этапы подготовки">
            <li v-for="(label, index) in importStages" :key="label" :class="{ active: index === importStage && uploadProgress < 100, good: index < importStage || uploadProgress === 100 }" :aria-current="index === importStage && uploadProgress < 100 ? 'step' : undefined">
              <span class="upload-stage-icon" aria-hidden="true">{{ index < importStage || uploadProgress === 100 ? '✓' : index === importStage ? (uploadFailure ? '!' : '●') : '' }}</span>
              <span><strong>{{ label }}</strong><small v-if="index === 1 && importStage === 1 && uploadDetail">{{ uploadDetail }}</small></span>
            </li>
          </ol>
        </div>
        <div class="upload-footer">
          <small>{{ uploadFailure ? 'Не удалось загрузить пак' : uploadProgress === 100 ? 'Открываем лобби…' : 'Этап ' + (importStage + 1) + ' из ' + importStages.length }}</small>
          <button :disabled="uploadCancelling || uploadProgress === 100 || !!uploadFailure" @click="cancelUpload">{{ uploadCancelling ? 'Отменяем…' : 'Отменить' }}</button>
        </div>
      </section>
    </Transition>
    <section v-if="restoringSeat && snapshot" class="panel player-return" role="status">
      <small class="player-kicker">{{ snapshot.packName || 'Своя игра' }} · {{ playStage ? 'Игра' : 'Лобби' }}</small>
      <h1>Возвращаем в игру</h1>
      <p>Восстанавливаем соединение с комнатой.</p>
      <div v-if="ownName" class="saved-seat"><span class="player-avatar" aria-hidden="true">{{ ownName.slice(0, 1).toUpperCase() }}</span><div><strong>{{ ownName }}</strong><small>Ваше сохранённое место</small></div></div>
      <div class="seat-activity" aria-hidden="true"></div>
    </section>
    <Round v-else-if="playStage && snapshot?.game"
      :snapshot="snapshot" :game="snapshot.game" :received-at="receivedAt" :connected="connected" :buzz-sent="buzzPhase === snapshot.game.phaseId"
      :player-round-screen="playerRoundScreen" :player-board="playerBoard" @command="send" @lobby="returnToLobby">
      <template #display-link><button type="button" class="inline-icon" :disabled="requestingDisplayLink" @click="showDisplayLink"><UiIcon name="share"/> Общий экран</button></template>
    </Round>
    <template v-else-if="screen === 'game' && isHost && uploadProgress !== undefined"></template>
    <section v-else-if="screen === 'game' && isHost && !snapshot?.packName" class="panel upload-panel"
      @dragover.prevent="dragging = true" @dragleave="dragging = false" @drop.prevent="uploadPack($event.dataTransfer?.files[0])">
      <div class="panel-head"><h1>Игровой пак</h1></div>
      <aside v-if="uploadFailure" class="upload-error">
        <UiIcon name="alert"/><div><strong>Не удалось загрузить «{{ uploadName }}»</strong><p>{{ uploadFailure }}</p></div>
        <button class="icon-button" aria-label="Скрыть ошибку загрузки" @click="uploadFailure = ''"><UiIcon name="close"/></button>
      </aside>
      <div class="upload-drop" :class="{ dragging }">
        <img src="/icon-packs.png" alt=""><h2>Загрузите пак для игры</h2>
        <p>Перетащите ZIP из конструктора или выберите его на устройстве.</p>
        <button class="primary" :disabled="busy" @click="packInput?.click()">{{ uploadFailure ? 'Выбрать другой архив…' : 'Выбрать архив…' }}</button>
      </div>
    </section>
    <div v-else-if="screen === 'game' && startConfirmation && snapshot?.game" class="round-wrap">
      <section class="panel announcement">
        <small>Сверка перед стартом</small>
        <h1>{{ snapshot.packName }}</h1>
        <div class="start-facts">
          <span>Раундов · {{ snapshot.game.rounds }}{{ snapshot.game.warmup ? ' + разминка' : '' }}</span><span class="start-players" :title="startPlayersLabel">{{ startPlayersLabel }}</span>
          <span>Финал · {{ snapshot.game.settings.finalEnabled === false ? 'Выкл.' : finalModes[snapshot.game.finalMode ?? 'classic'] }}</span><span>Коты · {{ snapshot.game.settings.cats }}</span><span>Аукционы · {{ snapshot.game.settings.auctions }}</span><span v-if="snapshot.game.settings.doubles">×2 · {{ snapshot.game.settings.doubles }}</span><span v-if="snapshot.game.settings.riskFree">Без риска · {{ snapshot.game.settings.riskFree }}</span>
        </div>
        <p class="firstTurn">Чтение {{ snapshot.game.settings.read }} с · Сигнал {{ snapshot.game.settings.buzz }} с · Ответ {{ snapshot.game.settings.unlimitedAnswer ? 'без ограничения' : snapshot.game.settings.answer + ' с' }}</p>
        <p v-if="plannedWarmup?.topic" class="firstTurn">
          Разминка · {{ plannedWarmup.topic.name }}<template v-if="plannedWarmup.replacement"> · В раунде {{ plannedWarmup.topic.round }} её заменит «{{ plannedWarmup.replacement.name }}»</template>
        </p>
        <p v-if="snapshot.game.settings.finalEnabled && snapshot.game.finalIssue" class="start-no-players">{{ snapshot.game.finalIssue }} Можно отключить финал в настройках лобби.</p>
        <p v-if="!startPlayers.length" class="start-no-players">{{ snapshot.game.settings.riskFree ? 'Для вопроса без риска подключите игрока или отключите событие в настройках лобби.' : 'Игра начнётся без игроков. Вопросы выбирает ведущий.' }}</p>
        <div class="start-actions">
          <button type="button" class="inline-icon" :disabled="requestingDisplayLink" @click="showDisplayLink"><UiIcon name="share"/> Общий экран</button>
          <button :disabled="starting" @click="startConfirmation = false; send('room.review',{open:false})">В лобби</button>
          <button class="primary" :disabled="!connected || starting || (!!snapshot.game.settings.finalEnabled && !!snapshot.game.finalIssue) || (!!snapshot.game.settings.riskFree && !startPlayers.length)" @click="startGame">Подтвердить и начать →</button>
        </div>
      </section>
    </div>
    <section v-else-if="playerLobby && snapshot" class="player-lobby">
      <PlayerStatus class="player-lobby-status player-identity" :snapshot="snapshot" :connected="connected" lobby/>
      <button v-if="groupedRecovery" type="button" class="recovery-block" title="Скопировать код"
        :aria-label="'Скопировать код восстановления места ' + groupedRecovery" @click="copyRecovery">
        <span>
          <small role="status">{{ recoveryFeedback || 'Код восстановления места' }}</small>
          <strong id="recovery-value"><span v-for="(group, index) in recoveryCodeGroups" :key="index">{{ group }}{{ index < recoveryCodeGroups.length - 1 ? '–' : '' }}</span></strong>
        </span><UiIcon name="copy"/>
      </button>
      <div class="panel player-lobby-card">
        <div class="player-lobby-head">
          <div class="player-lobby-title"><h1>{{ snapshot.packName || 'Лобби' }}</h1><small>Ведущий · {{ snapshot.hostName }}</small></div>
          <small role="status">{{ lobbyStatus }}{{ snapshot.game?.warmup ? ' · Впереди разминка' : '' }}</small>
        </div>
        <div v-if="visibleTheme" class="player-lobby-body">
          <div class="theme-highlight player-lobby-theme"><small>Из тем пака</small><strong :key="visibleTheme">{{ visibleTheme }}</strong></div>
        </div>
      </div>
    </section>
    <section v-else-if="snapshot && screen === 'game'" class="lobby-shell">
      <div class="panel lobby-panel">
      <div class="panel-head">
        <div>
          <small v-if="isHost">Лобби　/　Ведущий · {{ snapshot.hostName }} <button class="quiet-icon" title="Имя ведущего" aria-label="Изменить имя ведущего" @click="openRename"><UiIcon name="edit"/></button></small>
          <h1>{{ snapshot.packName || 'Лобби' }}</h1>
        </div>
        <div v-if="isHost" class="lobby-header-actions">
          <button class="inline-icon" :disabled="busy || checking" @click="packInput?.click()"><UiIcon name="upload"/> Загрузить пак</button>
          <button v-if="snapshot.game" class="lobby-close" type="button" :disabled="!connected || busy" @click="error = ''; closeTarget = { roomId: snapshot.roomId, phaseId: snapshot.game.phaseId }">Закрыть лобби</button>
        </div>
      </div>
      <aside v-if="isHost && uploadFailure" class="upload-error">
        <UiIcon name="alert"/><div><strong>Не удалось загрузить «{{ uploadName }}»</strong><p>{{ uploadFailure }}</p></div>
        <button class="icon-button" aria-label="Скрыть ошибку загрузки" @click="uploadFailure = ''"><UiIcon name="close"/></button>
      </aside>
      <div v-if="isHost" class="columns lobby-columns">
        <div class="invite">
          <div v-if="visibleTheme" class="theme-highlight"><small>Из тем пака</small><strong :key="visibleTheme">{{ visibleTheme }}</strong></div>
          <h2>Приглашение в игру</h2>
          <div class="copy"><div class="invite-copy-input"><input id="invite" readonly :value="invite" aria-label="Ссылка приглашения">
            <button type="button" title="Обновить ссылку" aria-label="Обновить ссылку" :disabled="networkBusy" @click="refreshNetwork"><UiIcon name="refresh"/></button></div>
            <button type="button" title="Скопировать ссылку" aria-label="Скопировать ссылку" :disabled="!invite || networkBusy" @click="copyInvite">
              <Transition name="invite-copy" mode="out-in"><span v-if="copied" key="copied" role="status">Скопировано</span><UiIcon v-else key="copy" name="copy"/></Transition>
            </button>
          </div>

          <button class="address-toggle" @click="editInvitation = !editInvitation">Адрес подключения</button>
          <div v-if="editInvitation"><label for="address">Адрес компьютера в локальной сети</label><input id="address" v-model.trim="inviteOrigin" @input="copied = false"></div>
          <dl v-if="snapshot.game" class="room-facts">
            <div v-if="snapshot.game.warmup"><dt>Перед первым раундом</dt><dd>Разминка · {{ snapshot.game.settings.warmup?.counts.reduce((a,b) => a+b,0) }} × 100</dd></div>
            <div><dt>Чтение / сигнал / ответ</dt><dd>{{ snapshot.game.settings.read }} с / {{ snapshot.game.settings.buzz }} с / {{ snapshot.game.settings.unlimitedAnswer ? 'без ограничения' : snapshot.game.settings.answer + ' с' }}</dd></div>
            <div v-if="snapshot.game.settings.doubles"><dt>Двойная цена</dt><dd>{{ snapshot.game.settings.doubles }}</dd></div><div v-if="snapshot.game.settings.riskFree"><dt>Вопросы без риска</dt><dd>{{ snapshot.game.settings.riskFree }}</dd></div>
            <div><dt>Коты / аукционы</dt><dd>{{ snapshot.game.settings.cats }} / {{ snapshot.game.settings.auctions }}</dd></div>
            <div><dt>Медиа / штраф</dt><dd>{{ snapshot.game.settings.autoplay ? 'Авто' : 'Вручную' }} / {{ snapshot.game.settings.penalty ? 'Вкл.' : 'Выкл.' }}</dd></div>
          </dl>
        </div>
        <div class="host-lobby-roster"><h2>Игроки <small>{{ snapshot.players.length }} / {{ playerLimit }}</small></h2><LobbyPlayers :players="snapshot.players" :capacity="playerLimit" host @remove="playerToRemove = $event" /></div>
      </div>
      <DisplayLobby v-if="snapshot.role === 'display'" :snapshot="snapshot" :status="lobbyStatus" :capacity="playerLimit"/>
      <dialog v-if="settingsBox && snapshot.role === 'host' && snapshot.game" ref="settingsDialog" class="settings-dialog lobby-settings-dialog"
        aria-labelledby="settings-title" @close="settingsBox = false" @pointerdown="trackBackdropPress" @click="closeOnBackdrop">
        <LobbySettings :game="snapshot.game" :players="snapshot.players"
          :pack-status="checking ? 'Идёт проверка…' : checkResult ? (checkResult.issues.length ? 'Есть замечания' : checkResult.total ? 'Вложения доступны' : 'Вложений нет') : undefined"
          @close="hideSettings" @save="saveSettings">
          <div class="pack-preflight">
            <template v-if="!checking">
              <button type="button" class="settings-entry" aria-label="Проверить файлы" @click="togglePackCheck()">
                <UiIcon name="shield"/><span><strong>Проверить файлы</strong><small>Сверить вложения пака на сервере</small></span><UiIcon name="chevron"/>
              </button>
              <button type="button" class="settings-entry" aria-label="Проверить воспроизведение" @click="togglePackCheck(true)">
                <UiIcon name="play"/><span><strong>Проверить воспроизведение</strong><small>Открыть медиа в этом браузере</small></span><UiIcon name="chevron"/>
              </button>
            </template>
            <div v-if="checking || checkResult" class="preflight-result">
              <progress aria-label="Проверено вложений" :value="checkProgress?.done ?? (checking ? undefined : checkResult?.total || 1)" :max="checkProgress?.total || checkResult?.total || 1"></progress>
              <p v-if="checking && !checkProgress" role="status">Проверяем файлы на сервере…</p>
              <p v-else-if="checkProgress" role="status">Проверяем вложения · {{ checkProgress.done }} из {{ checkProgress.total }}</p>
              <p v-else-if="!checkResult?.issues.length" class="good" role="status">{{ checkResult?.total ? '✓ Все вложения доступны · ' + checkResult.total : 'Вложений нет' }}</p>
              <ul v-else role="status"><li v-for="(issue, index) in checkResult.issues" :key="issue.id ?? index">
                <strong>{{ checkIssueTitle(issue) }}</strong><small v-if="issue.cards?.length">{{ issue.cards.join(' · ') }}</small>
              </li></ul>
            </div>
            <button v-if="checking" type="button" @click="togglePackCheck()">Отменить проверку</button>
          </div>
        </LobbySettings>
      </dialog>
      <UiToast v-if="isHost && networkHint && !networkHintDismissed && !invite" :message="networkHint" @close="networkHintDismissed = true"/>
      <div v-if="snapshot.role === 'host' && snapshot.game" class="lobby-foot">
        <button type="button" class="inline-icon" :disabled="requestingDisplayLink" @click="showDisplayLink"><UiIcon name="share"/> Общий экран</button>
        <small class="lobby-turn">Первый ход · {{ firstName || 'жеребьёвка при старте' }}</small>
        <button :disabled="!connected" class="icon-button" aria-label="Настройки лобби" title="Настройки лобби" @click="showSettings"><UiIcon name="settings"/></button>
        <button class="primary" :disabled="!connected || busy || checking || !!checkResult?.issues.length" @click="startConfirmation = true; send('room.review',{open:true})">Начать игру →</button>
      </div>
      </div>
    </section>
    <section v-else-if="!snapshot && joinError === 'NAME_TAKEN'" class="panel name-conflict-panel" aria-labelledby="name-conflict-title">
      <small>{{ joinConflictPackName ? joinConflictPackName + ' · ' : '' }}Лобби</small>
      <h1 id="name-conflict-title" ref="nameConflictTitle" tabindex="-1">Имя уже занято</h1>
      <p>За этим именем закреплено место. Для возврата используйте личный код или запросите подтверждение у ведущего.</p>
      <dl class="name-conflict-detail"><dt>Введённое имя</dt><dd>{{ name.trim() }}</dd></dl>
      <div class="name-conflict-actions">
        <button type="button" class="change-name" @click="exitNameConflict('name')">Сменить имя</button>
        <button type="button" class="primary" @click="exitNameConflict('code')">Вернуть своё место</button>
      </div>
    </section>
    <section v-else-if="room && invitation && joinMode === 'name' && !joinUnavailable" class="panel player-entry invitation-ticket">
      <div class="ticket-top"><small class="player-kicker">Приглашение в игру</small><div><span><UiIcon name="link"/></span><h1>{{ invitationTitle }}</h1></div><p>Ведущий · {{ invitation.hostName }}</p></div>
      <form class="player-join-form" @submit.prevent="join">
        <label for="name">Ваше имя</label>
        <input id="name" ref="loginNameField" v-model="name" required maxlength="24" autocomplete="nickname" placeholder="Например, Павел" aria-describedby="join-name-help">
        <small id="join-name-help">Под этим именем вас увидят другие игроки.</small>
        <button class="primary" :disabled="busy">Войти в лобби <UiIcon name="arrow"/></button>
        <button type="button" class="seat-link" :disabled="busy" @click="exitNameConflict('code')">Вернуть своё место</button>
      </form>
    </section>
    <section v-else-if="room && joinMode === 'name' && joinUnavailable" class="panel player-return">
      <small class="player-kicker">{{ invitationTitle }} · {{ joinUnavailable === 'started' ? 'Игра началась' : 'Лобби' }}</small>
      <h1>{{ joinUnavailable === 'full' ? 'Комната заполнена' : 'Вход недоступен' }}</h1>
      <p role="status">{{ joinUnavailable === 'full' ? 'Все места заняты. Если вы уже играли в этой комнате, вернитесь на своё место.' : 'Партия уже началась. Если у вас есть место, воспользуйтесь повторным входом.' }}</p>
      <button type="button" class="primary" @click="exitNameConflict('code')">Вернуть своё место</button>
      <button type="button" class="seat-link" :disabled="checkingInvitation" @click="refreshInvitation">{{ checkingInvitation ? 'Проверяем…' : 'Проверить доступность' }}</button>
    </section>
    <section v-else-if="room && joinMode !== 'name'" class="panel player-return seat-recovery">
      <small>{{ invitationTitle }} · {{ joinUnavailable === 'started' ? 'Игра началась' : 'Лобби' }}</small>
      <h1>{{ recoveryRequest ? 'Запрос у ведущего' : 'Повторный вход' }}</h1>
      <template v-if="recoveryRequest">
        <p role="status">{{ joinMode === 'request' ? 'Назовите ведущему своё игровое имя. После сверки он сможет вернуть вам место и очки.' : 'Ожидайте подтверждения возврата. Ваш счёт и право хода сохраняются.' }}</p>
        <div v-if="joinMode === 'request'" class="saved-seat"><div><small>Имя в запросе</small><strong>{{ name }}</strong></div></div>
      </template>
      <template v-else>
        <div class="segmented seat-methods" role="group" aria-label="Способ возврата">
          <button type="button" :aria-pressed="joinMode === 'code'" :disabled="busy" @click="joinMode = 'code'; error = ''">По коду</button>
          <button type="button" :aria-pressed="joinMode === 'request'" :disabled="busy" @click="joinMode = 'request'; error = ''">Без кода</button>
        </div>
        <form @submit.prevent="join">
          <template v-if="joinMode === 'code'">
            <label for="seat-code">Код восстановления места</label>
            <input id="seat-code" ref="recoveryCodeField" v-model="recovery" required maxlength="48" autocomplete="off" autocapitalize="characters" spellcheck="false" placeholder="Введите код из лобби" aria-describedby="seat-help">
          </template>
          <template v-else>
            <label for="name">Игровое имя</label>
            <input id="name" v-model="name" required maxlength="24" autocomplete="nickname" placeholder="Как вы представились в лобби" aria-describedby="seat-help">
          </template>
          <p id="seat-help">{{ joinMode === 'code' ? 'Введите личный код из лобби. При необходимости ведущий подтвердит возврат вашего места.' : 'Введите имя, которое помните. Ведущий уточнит у вас место перед возвратом.' }}</p>
          <div class="seat-actions"><button class="primary" :disabled="busy">{{ joinMode === 'code' ? 'Проверить код' : 'Запросить возврат' }}</button></div>
        </form>
      </template>
      <button v-if="!joinUnavailable && !recoveryRequest" type="button" class="seat-link" :disabled="busy" @click="exitNameConflict('name')">Вход нового игрока</button>
    </section>
    <section v-else-if="!snapshot && room" class="panel player-return">
      <h1>Вход в игру</h1>
      <p v-if="busy && !error" role="status">Открываем комнату…</p>
      <button v-if="initializationFailed" type="button" class="primary" :disabled="busy" @click="initializeSession">Повторить подключение</button>
      <button v-else-if="!busy" type="button" class="primary" :disabled="checkingInvitation" @click="refreshInvitation">
        {{ checkingInvitation ? 'Проверяем…' : 'Проверить доступность' }}
      </button>
    </section>
    <section v-else-if="!snapshot && ticketOpen" class="panel invitation-ticket">
      <div class="ticket-top"><div><span><UiIcon name="link"/></span><h1>Приглашение в игру</h1></div><p>Вставьте ссылку, которую прислал ведущий.</p></div>
      <form @submit.prevent="enterInvitation"><label for="ticket-url">Ссылка приглашения</label>
        <input id="ticket-url" v-model="invitationText" type="text" inputmode="url" autocapitalize="off" autocomplete="off" spellcheck="false" placeholder="http://…/join/…" @input="invitationError = ''">
        <UiToast v-if="invitationError" :message="invitationError" @close="invitationError = ''"/>
        <button class="primary" :disabled="!invitationText.trim()">Перейти в лобби <UiIcon name="arrow"/></button>
      </form>
    </section>
    <section v-else-if="!snapshot" class="panel entry join-panel">
      <div class="panel-head"><div><small>Своя игра</small><h1>{{ displayRoom ? 'Общий экран' : 'Ведущий' }}</h1></div></div>
      <div class="join-body">
        <p v-if="busy && !error" role="status">Открываем лобби…</p>
        <button v-if="initializationFailed" type="button" class="primary" :disabled="busy" @click="initializeSession">Повторить подключение</button>
      </div>
    </section>
    <UiDialog v-if="closeTarget" title="Закрыть лобби?" :block-dismiss="closingLobby" @close="closeTarget = undefined">
      <p>Игроки и общий экран будут отключены. Вы вернётесь к выбору игрового пака.</p>
      <template #actions><button :disabled="closingLobby" @click="closeTarget = undefined">Отмена</button><button class="danger" :disabled="closingLobby" @click="closeLobby">Закрыть лобби</button></template>
    </UiDialog>
    <UiDialog v-if="displayLinkOpen" title="Общий экран" @close="displayLinkOpen = false">
      <label>Ссылка для отдельного экрана<input id="display-link" readonly :value="displayLink" @focus="($event.target as HTMLInputElement).select()"></label>
      <template #actions><button @click="displayLinkOpen = false">Закрыть</button><button class="primary" @click="copyDisplayLink">Копировать</button></template>
    </UiDialog>
    <UiDialog v-if="renameOpen" title="Имя ведущего" @close="renameOpen = false">
      <form id="host-rename" class="host-rename-form" @submit.prevent="renameHost">
        <label for="host-display-name">Имя в лобби</label>
        <input id="host-display-name" v-model.trim="hostNameDraft" autofocus autocomplete="nickname" maxlength="24" required aria-describedby="host-display-name-help">
        <small id="host-display-name-help">Игроки увидят это имя в комнате.</small>
      </form>
      <template #actions><button @click="renameOpen = false">Отмена</button><button class="primary" form="host-rename">Сохранить имя</button></template>
    </UiDialog>
    <UiDialog v-if="isHost && connected && pendingRecovery" :key="pendingRecovery.id" title="Возврат места" class="host-summary-dialog"
      controlled-dismiss :block-dismiss="decidingRecovery" @dismiss="resolveRecovery(false)">
      <div class="dialog-summary inline"><strong>{{ pendingRecovery.name }}</strong><small>Место {{ pendingRecovery.seat + 1 }}<template v-if="snapshot?.game"> · {{ snapshot.game.scores[pendingRecovery.player] ?? 0 }} очков</template></small></div>
      <p>Игрок запрашивает доступ с другого устройства. Очки и право хода сохранятся. Управление перейдёт на новое устройство.</p>
      <p v-if="decidingRecovery" role="status">Отправляем решение…</p>
      <UiToast v-if="recoveryDecisionError" :message="recoveryDecisionError" @close="recoveryDecisionError = ''"/>
      <template #actions><button :disabled="decidingRecovery" @click="resolveRecovery(false)">Отклонить</button><button class="primary" :disabled="decidingRecovery" @click="resolveRecovery(true)">Передать место</button></template>
    </UiDialog>
    <UiDialog v-if="playerToRemove" title="Удалить игрока?" class="host-summary-dialog" @close="playerToRemove = undefined">
      <p>Удалить участника из лобби и освободить его место?</p>
      <div class="dialog-summary"><strong>{{ playerToRemove.name }}</strong><small class="summary-error">Место {{ playerToRemove.seat + 1 }} · {{ playerToRemove.connected ? 'В лобби' : 'Нет связи' }}</small></div>
      <template #actions><button @click="playerToRemove = undefined">Отмена</button><button class="danger" @click="removeSeat">Удалить игрока</button></template>
    </UiDialog>
    <div v-if="scoreChange && snapshot?.role === 'player' && playStage" :key="scoreNoticeKey" class="score-notice" :class="{loss:scoreChange < 0}" role="status" @animationend="scoreChange = 0">
      {{ scoreChange > 0 ? 'Начислено' : 'Списано' }} <b>{{ scoreChange > 0 ? '+' : '−' }}{{ Math.abs(scoreChange) }}</b>
    </div>
  </main>
  <footer v-if="isHost" class="diagnostic-footer diagnostic-footer-fixed"><button type="button" @click="downloadDiagnostics" aria-label="Скачать журнал диагностики"><UiIcon name="download"/><span>Скачать журнал диагностики</span></button></footer>
  </div>
</template>
