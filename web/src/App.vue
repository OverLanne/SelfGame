<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import Builder from './Builder.vue'
import Round from './Round.vue'
import LobbySettings from './LobbySettings.vue'
import LobbyPlayers from './LobbyPlayers.vue'
import UiIcon from './UiIcon.vue'
import UiDialog from './UiDialog.vue'
import { newId } from './draft'
import { closeOnBackdrop, trackBackdropPress } from './dialogBackdrop'
import { diagnostic, downloadDiagnostics, pageId } from './diagnostics'
import { api, ApiError, DEFAULT_PLAYER_LIMIT, mediaPath, type Player, type Snapshot } from './api'

const screen = ref<'game' | 'builder'>('game')
const builderOpened = ref(false)
const room = /^\/join\/([a-f0-9]+)\/?$/.exec(location.pathname)?.[1]
const displayRoom = /^\/display\/([a-f0-9]+)\/?$/.exec(location.pathname)?.[1]
const displayLinkOpen = ref(false)
const displayLink = ref('')
async function showDisplayLink() {
  if (!snapshot.value) return
  try {
    const ticket = await api<{path:string}>('/rooms/' + snapshot.value.roomId + '/display', {})
    displayLink.value = new URL(ticket.path, inviteOrigin.value).href
    displayLinkOpen.value = true
  } catch { error.value = 'Не удалось получить ссылку общего экрана.' }
}
async function returnToLobby() {
  if (!snapshot.value) return
  try { await api('/rooms/' + snapshot.value.roomId + '/reset', {}) }
  catch { error.value = 'Не удалось вернуться в лобби.' }
}
async function copyDisplayLink() {
  try { await navigator.clipboard.writeText(displayLink.value) }
  catch { document.querySelector<HTMLInputElement>('#display-link')?.select() }
}
const snapshot = ref<Snapshot>()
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
let activeUpload: { id: string; request?: XMLHttpRequest } | undefined
watch(() => snapshot.value?.importProgress, value => {
  if (!value || uploadProgress.value === undefined) return
  uploadProgress.value = Math.max(uploadProgress.value, value[0])
  if (value[1]) uploadDetail.value = value[1]
  if (value[2]) uploadTopics.value = value[2]
})
function uploadSize(bytes: number) {
  return new Intl.NumberFormat('ru-RU', { maximumFractionDigits: 1 }).format(bytes / 1_048_576) + ' МБ'
}
async function cancelUpload() {
  const operation = activeUpload
  if (!operation || uploadCancelling.value || uploadProgress.value === 100) return
  if ((uploadProgress.value ?? 0) < 30) { operation.request?.abort(); return }
  uploadCancelling.value = true
  try {
    await api('/rooms/import/' + operation.id, undefined, 'DELETE')
    if (activeUpload === operation) operation.request?.abort()
  } catch {
    if (activeUpload === operation) error.value = 'Не удалось отменить подготовку. Возможно, пак уже загружен.'
  } finally { uploadCancelling.value = false }
}
const uploadFailure = ref<'incomplete' | 'invalid' | null>(null)
const uploadName = ref('')
const dragging = ref(false)
const hostNameDraft = ref('')
const renameOpen = ref(false)
const playerToRemove = ref<Player>()
const editInvitation = ref(false)
const joinMode = ref<'name' | 'code' | 'request'>('name')
const recovery = ref('')
const recoveryRequest = ref('')
const dismissedRecovery = ref('')
let recoveryTimer: number | undefined
const pendingRecovery = computed(() => snapshot.value?.recoveryRequests?.find(request => request.id !== dismissedRecovery.value))
async function finishRecovery() {
  if (!room || !recoveryRequest.value) return
  try {
    const result = await api<{requestId?:string}>('/rooms/' + room + '/recover/' + recoveryRequest.value, {})
    if (result.requestId) {
      if (pageActive) recoveryTimer = window.setTimeout(finishRecovery, 1800)
      return
    }
    recoveryRequest.value = ''
    connect(await api<Snapshot>('/rooms/' + room + '/state?role=player'))
  } catch (failure) {
    recoveryRequest.value = ''
    error.value = failure instanceof ApiError && failure.code === 'RECOVERY_DECLINED'
      ? 'Ведущий отклонил запрос.' : 'Возврат места не завершился. Попробуйте ещё раз.'
  }
}
async function resolveRecovery(approve: boolean) {
  if (!snapshot.value || !pendingRecovery.value) return
  const request = pendingRecovery.value.id
  try {
    await api('/rooms/' + snapshot.value.roomId + '/recover/' + request + '/decision', { approve })
    dismissedRecovery.value = request
  } catch { error.value = 'Не удалось обработать запрос возврата.' }
}

const joinError = ref('')
const joinConflictPackName = ref('')
const nameConflictTitle = ref<HTMLElement>()
const loginNameField = ref<HTMLInputElement>()
const recoveryCodeField = ref<HTMLInputElement>()
async function exitNameConflict(mode: 'name' | 'code') {
  joinError.value = ''
  error.value = ''
  joinMode.value = mode
  await nextTick()
  if (mode === 'name') {
    loginNameField.value?.focus()
    loginNameField.value?.select()
  } else recoveryCodeField.value?.focus()
}
const recoveryCopied = ref(false)
const topicIndex = ref(0)
const visibleTheme = computed(() => snapshot.value?.packTopics?.[topicIndex.value % (snapshot.value.packTopics?.length || 1)])
let themeTimer: number | undefined
const isHost = computed(() => snapshot.value?.role === 'host')
const playStage = computed(() => screen.value === 'game' && !!snapshot.value?.game && snapshot.value.game.phase !== 'lobby')
const waitingStage = computed(() => screen.value === 'game' && !playStage.value)
const ownName = computed(() => snapshot.value?.players.find(player => player.id === snapshot.value?.playerId)?.name)
const groupedRecovery = computed(() => snapshot.value?.recoveryCode?.match(/.{1,8}/g)?.join('–'))
const firstName = computed(() => snapshot.value?.players.find(player => player.id === snapshot.value?.game?.settings.first)?.name)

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
  try {
    await navigator.clipboard.writeText(snapshot.value.recoveryCode)
    recoveryCopied.value = true
  } catch {
    const code = document.querySelector('#recovery-value')
    if (code) {
      const range = document.createRange()
      range.selectNodeContents(code)
      getSelection()?.removeAllRanges()
      getSelection()?.addRange(range)
    }
  }
}

const connected = ref(false)
const copied = ref(false)
const receivedAt = ref(0)
const packInput = ref<HTMLInputElement>()
const settingsBox = ref(false)
const settingsDialog = ref<HTMLDialogElement>()
const startConfirmation = ref(false)
const starting = ref(false)
const startPlayerIndex = ref(0)
const startPlayers = computed(() => snapshot.value?.players.filter(player => player.connected) ?? [])
const startPlayersLabel = computed(() => startPlayers.value[startPlayerIndex.value - 1]?.name ?? 'Игроков · ' + startPlayers.value.length)
watch(startConfirmation, (open, _, onCleanup) => {
  startPlayerIndex.value = 0
  if (!open) return
  const interval = window.setInterval(() => {
    startPlayerIndex.value = (startPlayerIndex.value + 1) % (startPlayers.value.length + 1)
  }, 500)
  onCleanup(() => window.clearInterval(interval))
})
async function showSettings() {
  settingsBox.value = true
  await nextTick()
  settingsDialog.value?.showModal()
}
function hideSettings() {
  settingsDialog.value?.close()
  settingsBox.value = false
}
function startGame() {
  starting.value = true
  send('room.start')
}
const checking = ref(false)
type CheckIssue = { id?: string; code: string; cards?: string[]; mime?: string | null }
type CheckAsset = { id: string; mime: string; cards: string[] }
const checkResult = ref<{ total: number; issues: CheckIssue[] }>()
const checkProgress = ref<{ done: number; total: number }>()
function checkIssueTitle(issue: CheckIssue) {
  if (issue.mime?.startsWith('video/')) return 'Видео недоступно'
  if (issue.mime?.startsWith('audio/')) return 'Аудио недоступно'
  if (issue.mime?.startsWith('image/')) return 'Изображение недоступно'
  return issue.id ? 'Вложение недоступно' : 'Проверка прервана'
}
let lastLock: string | null = null
const inviteOrigin = ref(location.origin)
const invite = computed(() => snapshot.value ? inviteOrigin.value + '/join/' + snapshot.value.roomId : '')
const reconnectDelays = [1500, 3000, 6000, 12000]
const reconnectExhausted = ref(false)
let reconnectAttempt = 0
let channel: WebSocket | undefined
let retry: number | undefined
let pageActive = true

function cancelRetry() {
  if (retry !== undefined) diagnostic('socket.retry_cancelled', { hidden: document.hidden })
  window.clearTimeout(retry)
  retry = undefined
}

function scheduleReconnect() {
  if (!pageActive || document.hidden || retry !== undefined || channel || !snapshot.value) return
  const delay = reconnectDelays[reconnectAttempt]
  if (delay === undefined) {
    if (!reconnectExhausted.value) diagnostic('socket.retry_exhausted', { attempts: reconnectAttempt })
    reconnectExhausted.value = true
    return
  }
  diagnostic('socket.retry_scheduled', { attempt: reconnectAttempt + 1, delayMs: delay })
  retry = window.setTimeout(() => {
    retry = undefined
    if (!pageActive || document.hidden || !snapshot.value) return
    reconnectAttempt++
    connect(snapshot.value)
  }, delay)
}

function connect(view: Snapshot) {
  if (channel) return
  snapshot.value = view
  if (!pageActive) return
  cancelRetry()
  receivedAt.value = performance.now()
  const url = new URL('/api/v1/rooms/' + view.roomId + '/live', location.origin)
  url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:'
  url.searchParams.set('role', view.role)
  url.searchParams.set('diag', pageId)
  diagnostic('socket.connect', { attempt: reconnectAttempt, role: view.role })
  const socket = new WebSocket(url)
  channel = socket
  socket.onopen = () => {
    if (channel === socket) diagnostic('socket.open')
  }
  socket.onerror = () => {
    if (channel === socket) diagnostic('socket.error')
  }
  socket.onmessage = event => {
    if (channel !== socket) return
    const message = JSON.parse(event.data)
    if (message.kind === 'error') starting.value = false
    if (message.kind === 'error' && message.code !== 'SIGNAL_CLOSED' && message.code !== 'STALE_PHASE') {
      error.value = message.code === 'INVALID_BID' ? 'Ставка недоступна. Проверьте ставку и свой предел.' : 'Действие не принято. Проверьте текущее состояние игры.'
    }
    if (message.kind === 'snapshot') {
      if (!connected.value) diagnostic('socket.synchronized', { revision: message.revision })
      reconnectAttempt = 0
      reconnectExhausted.value = false
      connected.value = true
      receivedAt.value = performance.now()
      snapshot.value = message.payload
      if (message.payload.game?.phase !== 'lobby') {
        startConfirmation.value = false
        starting.value = false
      }
      const incoming = message.payload as Snapshot
      const lock = incoming.game?.signalWindow
      if (incoming.role === 'player' && lock && lock !== lastLock) {
        lastLock = lock
        send('buzz.lockAck', {}, lock)
      }
    }
  }
  socket.onclose = event => {
    if (channel !== socket) return
    diagnostic('socket.closed', { code: event.code, clean: event.wasClean, hidden: document.hidden })
    channel = undefined
    connected.value = false
    starting.value = false
    scheduleReconnect()
  }
}

function reconnectManually() {
  if (!snapshot.value || channel) return
  diagnostic('socket.manual_retry')
  reconnectAttempt = 0
  reconnectExhausted.value = false
  connect(snapshot.value)
}

function suspendConnection() {
  window.clearTimeout(recoveryTimer)
  pageActive = false
  cancelRetry()
  const socket = channel
  channel = undefined
  connected.value = false
  starting.value = false
  if (socket) {
    diagnostic('socket.suspended')
    socket.close()
  }
}

function resumeConnection() {
  pageActive = true
  if (recoveryRequest.value) void finishRecovery()
  scheduleReconnect()
}

function syncVisibility() {
  if (document.hidden) cancelRetry()
  else scheduleReconnect()
}

onMounted(async () => {
  window.addEventListener('pagehide', suspendConnection)
  window.addEventListener('pageshow', resumeConnection)
  document.addEventListener('visibilitychange', syncVisibility)
  themeTimer = window.setInterval(() => {
    if (!document.hidden && waitingStage.value) topicIndex.value++
  }, 2000)
  try {
    if (displayRoom) {
      const secret = new URLSearchParams(location.hash.slice(1)).get('display')
      if (secret) {
        history.replaceState(null, '', location.pathname)
        await api('/rooms/' + displayRoom + '/display/session', { secret })
      }
      connect(await api<Snapshot>('/rooms/' + displayRoom + '/state?role=display'))
    } else if (room) {
      connect(await api<Snapshot>('/rooms/' + room + '/state?role=player'))
    } else {
      const secret = new URLSearchParams(location.hash.slice(1)).get('host')
      if (secret) {
        history.replaceState(null, '', location.pathname + location.search)
        await api('/host/session', { secret })
      }
      connect(await api<Snapshot>('/host/home'))
    }
  } catch (failure) {
    diagnostic('session.initialization_failed', { status: failure instanceof ApiError ? failure.status : null, role: room ? 'player' : 'host' })
    if (!(room && failure instanceof ApiError && failure.status === 401)) {
      error.value = displayRoom ? 'Получите новую ссылку общего экрана у ведущего.' : room ? 'Комната недоступна. Проверьте ссылку приглашения.' : 'Откройте ссылку ведущего из терминала.'
    }
  } finally {
    busy.value = false
  }
})

onUnmounted(() => {
  window.clearInterval(themeTimer)
  window.removeEventListener('pagehide', suspendConnection)
  window.removeEventListener('pageshow', resumeConnection)
  document.removeEventListener('visibilitychange', syncVisibility)
  suspendConnection()
})

async function join() {
  joinError.value = ''
  busy.value = true
  error.value = ''
  try {
    const base = '/rooms/' + room
    const response = joinMode.value === 'code'
      ? await api<{requestId?:string}>(base + '/recover', { code: recovery.value.replaceAll('–', '') })
      : await api<{requestId?:string}>(base + (joinMode.value === 'request' ? '/recover/name' : '/join'), { name: name.value })
    if (response.requestId) {
      recoveryRequest.value = response.requestId
      recoveryTimer = window.setTimeout(finishRecovery, 1800)
      return
    }
    connect(await api<Snapshot>('/rooms/' + room + '/state?role=player'))
  } catch (failure) {
    const code = failure instanceof ApiError ? failure.code : ''
    const messages: Record<string, string> = {
      ROOM_FULL: 'Все места заняты.',
      INVALID_NAME: 'Введите имя от 1 до 24 символов.',
      RECOVERY_CODE_INVALID: 'Проверьте код и попробуйте ещё раз.',
      GAME_STARTED: 'Партия уже началась. Если у вас есть место, воспользуйтесь повторным входом.',
      RECOVERY_UNAVAILABLE: 'Место с таким именем не найдено или игрок ещё подключён.',
      RECOVERY_PENDING: 'Запрос по этому месту уже ждёт решения ведущего.',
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
  if (!phaseId || channel?.readyState !== WebSocket.OPEN) return
  if (type !== 'buzz.lockAck') error.value = ''
  channel.send(JSON.stringify({ id: newId(), type, phaseId, payload }))
}
function transferPack(file: File, operation: NonNullable<typeof activeUpload>) {
  return new Promise<{ status: number; body: Snapshot & {error?: {code?: string}} }>((resolve, reject) => {
    const request = new XMLHttpRequest()
    request.open('POST', '/api/v1/rooms')
    operation.request = request
    request.responseType = 'json'
    request.setRequestHeader('X-SelfGame-Page', pageId)
    request.setRequestHeader('X-SelfGame-Import', operation.id)
    request.upload.onprogress = event => {
      if (event.lengthComputable && event.total) {
        uploadProgress.value = Math.max(uploadProgress.value ?? 0, Math.min(29, Math.round(event.loaded / event.total * 30)))
        uploadBytes.value = uploadSize(event.loaded) + ' / ' + uploadSize(event.total)
      }
    }
    request.upload.onload = () => { uploadProgress.value = Math.max(30, uploadProgress.value ?? 0) }
    request.onload = () => resolve({ status: request.status, body: request.response })
    request.onerror = () => reject(new Error('Upload failed'))
    request.onabort = () => reject(new DOMException('Import cancelled', 'AbortError'))
    request.send(file)
  })
}
async function uploadPack(file?: File) {
  dragging.value = false
  if (!file || busy.value) return
  busy.value = true
  uploadName.value = file.name
  uploadProgress.value = 0
  uploadDetail.value = ''
  uploadTopics.value = undefined
  uploadBytes.value = uploadSize(0) + ' / ' + uploadSize(file.size)
  const operation = { id: newId() }
  activeUpload = operation
  uploadFailure.value = null
  error.value = ''
  try {
    const response = await transferPack(file, operation)
    if (response.status < 200 || response.status >= 300) {
      const code = response.body?.error?.code
      if (code !== 'IMPORT_CANCELLED') uploadFailure.value = code === 'PACK_INCOMPLETE' ? 'incomplete' : 'invalid'
      return
    }
    checkResult.value = undefined
    topicIndex.value = 0
    uploadProgress.value = 100
    if (!snapshot.value || response.body.revision >= snapshot.value.revision) snapshot.value = response.body
    await new Promise(resolve => window.setTimeout(resolve, 220))
  } catch (failure) {
    if (!(failure instanceof DOMException && failure.name === 'AbortError')) uploadFailure.value = 'invalid'
  } finally {
    activeUpload = undefined
    busy.value = false
    uploadProgress.value = undefined
  }
}

function probeMedia(asset: CheckAsset, source: string): Promise<boolean> {
  return new Promise(resolve => {
    const picture = asset.mime.startsWith('image/')
    const element = picture ? new Image() : document.createElement(asset.mime.startsWith('audio/') ? 'audio' : 'video')
    const timer = window.setTimeout(() => finish(false), 10000)
    function finish(ok: boolean) {
      window.clearTimeout(timer)
      element.onerror = element.onload = null
      if (element instanceof HTMLMediaElement) {
        element.onloadeddata = null
        element.removeAttribute('src')
        element.load()
      } else element.removeAttribute('src')
      resolve(ok)
    }
    if (element instanceof HTMLMediaElement) {
      element.preload = 'auto'
      element.onloadeddata = () => finish(true)
    } else element.onload = () => finish(true)
    element.onerror = () => finish(false)
    element.src = source
  })
}

async function checkPack() {
  const roomView = snapshot.value
  if (!roomView || checking.value) return
  checking.value = true
  checkResult.value = undefined
  error.value = ''
  try {
    const result = await api<{total: number; issues: CheckIssue[]; media: CheckAsset[]}>
      ('/rooms/' + roomView.roomId + '/check?probe=true', {})
    checkProgress.value = { done: result.total - result.media.length, total: result.total }
    const queue = [...result.media]
    await Promise.all(Array.from({length: Math.min(4, queue.length)}, async () => {
      for (let asset = queue.shift(); asset; asset = queue.shift()) {
        if (!await probeMedia(asset, mediaPath(roomView, asset.id) + '&preflight=true')) {
          result.issues.push({ id: asset.id, cards: asset.cards, mime: asset.mime, code: 'BROWSER_MEDIA_UNREADABLE' })
        }
        if (checkProgress.value) checkProgress.value.done++
      }
    }))
    checkResult.value = result
  } catch { error.value = 'Проверка пака не завершилась. Повторите попытку.' }
  finally { checking.value = false; checkProgress.value = undefined }
}

async function copyInvite() {
  const field = document.querySelector<HTMLInputElement>('#invite')
  try {
    await navigator.clipboard.writeText(invite.value)
    copied.value = true
  } catch {
    field?.select()
  }
}
</script>

<template>
  <header class="app-header"><strong class="brand"><img src="/icon-packs.png" alt="">Своя игра</strong><nav v-if="snapshot?.role === 'host' && !playStage" class="mode-control" aria-label="Раздел приложения">
    <button :aria-pressed="screen === 'game'" @click="screen = 'game'">Игра</button>
    <button :aria-pressed="screen === 'builder'" @click="builderOpened = true; screen = 'builder'">Конструктор</button>
  </nav><small v-if="room || snapshot?.role === 'player'" class="header-context">Комната　<strong>{{ (room || snapshot?.roomId || '').slice(0,4).toUpperCase() }}</strong></small><small v-else-if="displayRoom || snapshot?.role === 'display'" class="header-context">Общий экран</small><small v-else-if="playStage && isHost" class="header-context">Ведущий · {{ snapshot?.hostName }}</small></header>
  <aside v-if="reconnectExhausted" class="connection-notice">
    <p role="status">Соединение с сервером потеряно. После перезапуска сервера понадобится новая ссылка.</p>
    <button type="button" @click="reconnectManually">Повторить подключение</button>
  </aside>
  <main :class="{ 'waiting-surface': waitingStage, 'playing-surface': playStage, 'round-scene-surface': playStage && ['round','themes','roundComplete'].includes(snapshot?.game?.phase ?? '') }">
    <div v-if="waitingStage || playStage && ['round','themes','roundComplete'].includes(snapshot?.game?.phase ?? '')" class="ambient-shapes" aria-hidden="true"></div>
    <input v-if="snapshot?.role === 'host'" ref="packInput" type="file" accept=".zip,application/zip" hidden @change="uploadPack(($event.target as HTMLInputElement).files?.[0]); ($event.target as HTMLInputElement).value = ''">
    <Builder v-if="builderOpened" v-show="screen === 'builder'" />
    <Round v-if="screen === 'game' && snapshot?.game && snapshot.game.phase !== 'lobby'"
      :snapshot="snapshot" :game="snapshot.game" :received-at="receivedAt"  :connected="connected" :error="error" @command="send" @lobby="returnToLobby" />
    <section v-else-if="screen === 'game' && isHost && (uploadProgress !== undefined || !snapshot?.packName)" class="panel upload-panel"
      @dragover.prevent="dragging = true" @dragleave="dragging = false" @drop.prevent="uploadPack($event.dataTransfer?.files[0])">
      <div class="panel-head"><h1>{{ uploadProgress === undefined ? 'Игровой пак' : 'Готовим игру' }}</h1><small v-if="uploadProgress !== undefined" class="upload-filename">{{ uploadName }}</small></div>
      <div v-if="uploadProgress === undefined" class="upload-drop" :class="{ dragging }">
        <img src="/icon-packs.png" alt=""><h2>Загрузите пак для игры</h2>
        <p>Перетащите ZIP из конструктора или выберите его на устройстве.</p>
        <button class="primary" :disabled="busy" @click="packInput?.click()">Выбрать архив…</button>
      </div>
      <template v-else>
        <div class="upload-progress" role="status">
          <div class="upload-ring" :style="{ '--upload-progress': uploadProgress + '%' }"><div><strong>{{ uploadProgress }}%</strong><small>{{ importStage === 0 ? uploadBytes : importStage === 1 ? uploadTopicsLabel : '' }}</small></div></div>
          <ol aria-label="Этапы подготовки">
            <li v-for="(label, index) in importStages" :key="label" :class="{ active: index === importStage && uploadProgress < 100, good: index < importStage || uploadProgress === 100 }" :aria-current="index === importStage && uploadProgress < 100 ? 'step' : undefined">
              <span class="upload-stage-icon" aria-hidden="true">{{ index < importStage || uploadProgress === 100 ? '✓' : index === importStage ? '●' : '○' }}</span>
              <span><strong>{{ label }}</strong><small v-if="index === 1 && importStage === 1 && uploadDetail">{{ uploadDetail }}</small></span>
            </li>
          </ol>
        </div>
        <div class="upload-footer"><small>{{ error || 'Загрузка и подготовка пака' }}</small><button :disabled="uploadCancelling || uploadProgress === 100" @click="cancelUpload">{{ uploadCancelling ? 'Отменяем…' : 'Отменить' }}</button></div>
      </template>
    </section>
    <div v-else-if="screen === 'game' && startConfirmation && snapshot?.game" class="round-wrap">
      <section class="panel announcement">
        <small>Сверка перед стартом</small>
        <h1>{{ snapshot.packName }}</h1>
        <div class="start-facts">
          <span>Раундов · {{ snapshot.game.rounds }}</span><span class="start-players" :title="startPlayersLabel">{{ startPlayersLabel }}</span>
          <span>Коты · {{ snapshot.game.settings.cats }}</span><span>Аукционы · {{ snapshot.game.settings.auctions }}</span>
        </div>
        <p class="firstTurn">Чтение {{ snapshot.game.settings.read }} с · Сигнал {{ snapshot.game.settings.buzz }} с · Ответ {{ snapshot.game.settings.answer }} с</p>
        <p v-if="error" role="alert" class="error">{{ error }}</p>
        <div class="start-actions">
          <button :disabled="starting" @click="startConfirmation = false; send('room.review',{open:false})">В лобби</button>
          <button class="primary" :disabled="!connected || starting || !snapshot.players.some(player => player.connected)" @click="startGame">Подтвердить и начать →</button>
        </div>
      </section>
    </div>
    <section v-else-if="snapshot && screen === 'game'" class="lobby-shell" :class="{ 'player-lobby': !isHost }">
      <button v-if="!isHost && groupedRecovery" class="recovery-block" @click="copyRecovery">
        <span>{{ recoveryCopied ? 'Код скопирован' : 'Код восстановления места' }}</span><strong id="recovery-value">{{ groupedRecovery }}</strong>
      </button>
      <div class="panel lobby-panel">
      <div class="panel-head">
        <div>
          <small v-if="isHost">Лобби　/　Ведущий · {{ snapshot.hostName }} <button class="quiet-icon" title="Имя ведущего" aria-label="Изменить имя ведущего" @click="openRename"><UiIcon name="edit"/></button></small>
          <small v-else>Вы в игре · {{ ownName }}</small>
          <h1>{{ snapshot.packName || 'Лобби' }}</h1>
        </div>
        <button v-if="isHost" class="inline-icon" :disabled="busy || checking" @click="packInput?.click()"><UiIcon name="upload"/> Загрузить пак</button>
        <span v-else class="status">Лобби <i :class="{ ready: connected }"></i>{{ connected ? (snapshot.game?.startReview ? 'Ведущий проверяет пак' : 'Ожидаем старта') : 'Подключаемся…' }}</span>
      </div>
      <div v-if="isHost" class="columns lobby-columns">
        <div class="invite">
          <div v-if="visibleTheme" class="theme-highlight"><small>Из тем пака</small><strong :key="visibleTheme">{{ visibleTheme }}</strong></div>
          <h2>Приглашение в игру</h2>
          <div class="copy"><input id="invite" readonly :value="invite" aria-label="Ссылка приглашения"><button @click="copyInvite">{{ copied ? 'Скопировано' : 'Копировать' }}</button></div>
          <button class="address-toggle" @click="editInvitation = !editInvitation">Адрес подключения</button>
          <div v-if="editInvitation"><label for="address">Адрес компьютера в локальной сети</label><input id="address" v-model.trim="inviteOrigin" @input="copied = false"></div>
          <dl v-if="snapshot.game" class="room-facts">
            <div><dt>Чтение / сигнал / ответ</dt><dd>{{ snapshot.game.settings.read }} / {{ snapshot.game.settings.buzz }} / {{ snapshot.game.settings.answer }} с</dd></div>
            <div><dt>Коты / аукционы</dt><dd>{{ snapshot.game.settings.cats }} / {{ snapshot.game.settings.auctions }}</dd></div>
            <div><dt>Медиа / штраф</dt><dd>{{ snapshot.game.settings.autoplay ? 'Авто' : 'Вручную' }} / {{ snapshot.game.settings.penalty ? 'Вкл.' : 'Выкл.' }}</dd></div>
          </dl>
        </div>
        <div class="host-lobby-roster"><h2>Игроки <small>{{ snapshot.players.length }} / {{ playerLimit }}</small></h2><LobbyPlayers :players="snapshot.players" :capacity="playerLimit" host @remove="playerToRemove = $event" /></div>
      </div>
      <template v-else>
        <div v-if="visibleTheme" class="theme-highlight player-lobby-theme"><small>Из тем пака</small><strong :key="visibleTheme">{{ visibleTheme }}</strong></div>
        <details class="player-list-disclosure"><summary>Игроки <small>{{ snapshot.players.length }} / {{ playerLimit }}</small></summary><LobbyPlayers :players="snapshot.players" :capacity="playerLimit" :mine="snapshot.playerId" /></details>
      </template>
      <dialog v-if="settingsBox && snapshot.role === 'host' && snapshot.game" ref="settingsDialog" class="settings-dialog"
        aria-labelledby="settings-title" @close="settingsBox = false" @pointerdown="trackBackdropPress" @click="closeOnBackdrop">
        <LobbySettings :game="snapshot.game" :players="snapshot.players"
          @close="hideSettings" @save="send('room.settings', $event); hideSettings()">
          <div class="pack-preflight">
            <div><h3>Быстрая проверка пака</h3><p>Загрузка и воспроизведение фото, видео и аудио.</p></div>
            <button type="button" :disabled="checking" @click="checkPack">{{ checking ? 'Проверяем…' : checkResult ? 'Повторить' : 'Проверить' }}</button>
            <div v-if="checkProgress || checkResult" class="preflight-result">
              <progress aria-label="Проверено вложений" :value="checkProgress?.done ?? (checkResult?.total || 1)" :max="checkProgress?.total || checkResult?.total || 1"></progress>
              <p v-if="checkProgress" role="status">Проверяем вложения · {{ checkProgress.done }} из {{ checkProgress.total }}</p>
              <p v-else-if="!checkResult?.issues.length" class="good" role="status">{{ checkResult?.total ? '✓ Все вложения доступны · ' + checkResult.total : 'Вложений нет' }}</p>
              <ul v-else role="status"><li v-for="(issue, index) in checkResult.issues" :key="issue.id ?? index">
                <strong>{{ checkIssueTitle(issue) }}</strong><small v-if="issue.cards?.length">{{ issue.cards.join(' · ') }}</small>
              </li></ul>
            </div>
            <p v-if="error" role="alert" class="error">{{ error }}</p>
          </div>
        </LobbySettings>
      </dialog>
      <p v-if="error" role="alert" class="error">{{ error }}</p>
      <div v-if="snapshot.role === 'host' && snapshot.game" class="lobby-foot">
        <button type="button" class="inline-icon" @click="showDisplayLink"><UiIcon name="share"/> Общий экран</button>
        <small class="lobby-turn">Первый ход · {{ firstName || 'жеребьёвка при старте' }}</small>
        <button :disabled="!connected" class="icon-button" aria-label="Настройки лобби" title="Настройки лобби" @click="showSettings"><UiIcon name="settings"/></button>
        <button class="primary" :disabled="!connected || !snapshot.players.some(player => player.connected) || busy || checking || !!checkResult?.issues.length" @click="startConfirmation = true; send('room.review',{open:true})">Начать игру →</button>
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
    <section v-else-if="!snapshot" class="panel entry join-panel">
      <div class="panel-head"><div><small>Своя игра</small><h1>{{ room ? (joinMode !== 'name' ? 'Повторный вход' : joinError === 'ROOM_FULL' || joinError === 'GAME_STARTED' ? 'Вход недоступен' : 'Вход в игру') : displayRoom ? 'Общий экран' : 'Ведущий' }}</h1></div></div>
      <div class="join-body">
        <p v-if="error" role="alert" class="error">{{ error }}</p>
        <p v-if="recoveryRequest" role="status">Ожидаем подтверждения ведущего…</p>
        <form v-else-if="room" @submit.prevent="join">
          <div v-if="joinMode !== 'name'" class="segmented">
            <button type="button" :aria-pressed="joinMode === 'code'" @click="joinMode = 'code'; error = ''">По коду</button>
            <button type="button" :aria-pressed="joinMode === 'request'" @click="joinMode = 'request'; error = ''">Без кода</button>
          </div>
          <template v-if="joinMode === 'code'"><label for="seat-code">Код восстановления</label><input id="seat-code" ref="recoveryCodeField" v-model="recovery" required maxlength="48" autocapitalize="characters" spellcheck="false"></template>
          <template v-else><label for="name">Имя игрока</label><input id="name" ref="loginNameField" v-model="name" required maxlength="24" autocomplete="nickname"></template>
          <small v-if="joinMode === 'request'">Введите имя, которое использовали в игре. Ведущий подтвердит возврат вашего места.</small>
          <button class="primary" :disabled="busy">{{ joinMode === 'name' ? 'Войти в игру' : joinMode === 'code' ? 'Вернуть место' : 'Запросить возврат' }}</button>
          <button type="button" @click="joinMode = joinMode === 'name' ? 'code' : 'name'; error = ''; joinError = ''">{{ joinMode === 'name' ? 'Повторный вход' : 'Вход нового игрока' }}</button>
        </form>
        <p v-else-if="busy" role="status">Открываем лобби…</p>
      </div>
    </section>
    <aside v-if="uploadFailure === 'incomplete'" class="upload-toast" role="alert">
      <span class="upload-toast-icon" aria-hidden="true">!</span><div><strong>Не все данные пака заполнены</strong><p>Откройте пак в конструкторе и заполните оставшиеся карточки.</p></div>
      <button aria-label="Закрыть сообщение" @click="uploadFailure = null">×</button>
    </aside>
    <UiDialog v-if="uploadFailure === 'invalid'" title="Ошибка импорта" class="host-summary-dialog" @close="uploadFailure = null">
      <p>Архив не удалось прочитать. Выберите другой ZIP или экспортируйте пак заново.</p>
      <div class="dialog-summary"><strong>{{ uploadName }}</strong><small class="summary-error">Ошибка чтения ZIP</small></div>
      <template #actions><button @click="uploadFailure = null">Закрыть</button><button class="primary" @click="uploadFailure = null; packInput?.click()">Выбрать другой файл</button></template>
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
      <p v-if="error" role="alert" class="error">{{ error }}</p>
      <template #actions><button @click="renameOpen = false">Отмена</button><button class="primary" form="host-rename">Сохранить имя</button></template>
    </UiDialog>
    <UiDialog v-if="isHost && pendingRecovery" title="Возврат места" class="host-summary-dialog" @close="resolveRecovery(false)">
      <div class="dialog-summary inline"><strong>{{ pendingRecovery.name }}</strong><small>Место {{ pendingRecovery.seat + 1 }}<template v-if="snapshot?.game"> · {{ snapshot.game.scores[pendingRecovery.player] ?? 0 }} очков</template></small></div>
      <p>Игрок запрашивает доступ с другого устройства. Очки и право хода сохранятся. Управление перейдёт на новое устройство.</p>
      <template #actions><button @click="resolveRecovery(false)">Отмена</button><button class="primary" @click="resolveRecovery(true)">Передать место</button></template>
    </UiDialog>
    <UiDialog v-if="playerToRemove" title="Удалить игрока?" class="host-summary-dialog" @close="playerToRemove = undefined">
      <p>Удалить участника из лобби и освободить его место?</p>
      <div class="dialog-summary"><strong>{{ playerToRemove.name }}</strong><small class="summary-error">Место {{ playerToRemove.seat + 1 }} · {{ playerToRemove.connected ? 'В лобби' : 'Нет связи' }}</small></div>
      <template #actions><button @click="playerToRemove = undefined">Отмена</button><button class="danger" @click="removeSeat">Удалить игрока</button></template>
    </UiDialog>
  </main>
  <footer class="diagnostic-footer"><button type="button" @click="downloadDiagnostics">Скачать журнал диагностики</button></footer>
</template>
