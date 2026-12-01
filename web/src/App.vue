<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref } from 'vue'
import Builder from './Builder.vue'
import Round from './Round.vue'
import LobbySettings from './LobbySettings.vue'
import { newId } from './draft'
import { diagnostic, downloadDiagnostics, pageId } from './diagnostics'
import { api, ApiError, mediaPath, type Snapshot } from './api'

const screen = ref<'game' | 'builder'>('game')
const builderOpened = ref(false)
const room = /^\/join\/([a-f0-9]+)\/?$/.exec(location.pathname)?.[1]
const snapshot = ref<Snapshot>()
const name = ref('')
const error = ref('')
const busy = ref(true)
const connected = ref(false)
const copied = ref(false)
const receivedAt = ref(0)
const packInput = ref<HTMLInputElement>()
const settingsBox = ref(false)
const settingsDialog = ref<HTMLDialogElement>()
const startConfirmation = ref(false)
const starting = ref(false)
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
type CheckIssue = { id?: string; code: string; cards?: string[] }
type CheckAsset = { id: string; mime: string; cards: string[] }
const checkResult = ref<{ total: number; issues: CheckIssue[] }>()
const checkProgress = ref<{ done: number; total: number }>()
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
  try {
    if (room) {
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
      error.value = room ? 'Комната недоступна. Проверьте ссылку приглашения.' : 'Откройте ссылку ведущего из терминала.'
    }
  } finally {
    busy.value = false
  }
})

onUnmounted(() => {
  window.removeEventListener('pagehide', suspendConnection)
  window.removeEventListener('pageshow', resumeConnection)
  document.removeEventListener('visibilitychange', syncVisibility)
  suspendConnection()
})

async function join() {
  busy.value = true
  error.value = ''
  try {
    await api('/rooms/' + room + '/join', { name: name.value })
    connect(await api<Snapshot>('/rooms/' + room + '/state?role=player'))
  } catch (failure) {
    const code = failure instanceof ApiError ? failure.code : ''
    const messages: Record<string, string> = {
      NAME_TAKEN: 'Это имя уже занято. Введите другое.',
      ROOM_FULL: 'Все места заняты.',
      INVALID_NAME: 'Введите имя от 1 до 24 символов.',
    }
    error.value = messages[code] ?? 'Не удалось войти в комнату.'
  } finally {
    busy.value = false
  }
}

function send(type: string, payload: object = {}, phaseId = snapshot.value?.game?.phaseId) {
  if (!phaseId || channel?.readyState !== WebSocket.OPEN) return
  if (type !== 'buzz.lockAck') error.value = ''
  channel.send(JSON.stringify({ id: newId(), type, phaseId, payload }))
}
async function uploadPack(file?: File) {
  if (!file || busy.value) return
  busy.value = true
  error.value = ''
  try {
    const response = await fetch('/api/v1/rooms', { method: 'POST', body: file })
    const data = await response.json()
    if (!response.ok) {
      error.value = data.error?.code === 'PACK_INCOMPLETE'
        ? 'Не все данные пака заполнены. Откройте пак в конструкторе.'
        : 'Не удалось открыть архив. Выберите ZIP пака из конструктора.'
      return
    }
    checkResult.value = undefined
    error.value = ''
    if (!snapshot.value || data.revision >= snapshot.value.revision) snapshot.value = data
  } catch { error.value = 'Ошибка загрузки архива.' }
  finally { busy.value = false }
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
          result.issues.push({ id: asset.id, cards: asset.cards, code: 'BROWSER_MEDIA_UNREADABLE' })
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
  <header class="app-header"><strong class="brand"><img src="/icon-packs.png" alt="">Своя игра</strong><nav v-if="snapshot?.role === 'host'" class="mode-control" aria-label="Раздел приложения">
    <button :aria-pressed="screen === 'game'" @click="screen = 'game'">Игра</button>
    <button :aria-pressed="screen === 'builder'" @click="builderOpened = true; screen = 'builder'">Конструктор</button>
  </nav></header>
  <aside v-if="reconnectExhausted" class="connection-notice">
    <p role="status">Соединение с сервером потеряно. После перезапуска сервера понадобится новая ссылка.</p>
    <button type="button" @click="reconnectManually">Повторить подключение</button>
  </aside>
  <main>
    <input v-if="snapshot?.role === 'host'" ref="packInput" type="file" accept=".zip,application/zip" hidden @change="uploadPack(($event.target as HTMLInputElement).files?.[0]); ($event.target as HTMLInputElement).value = ''">
    <Builder v-if="builderOpened" v-show="screen === 'builder'" />
    <Round v-if="screen === 'game' && snapshot?.game && snapshot.game.phase !== 'lobby'"
      :snapshot="snapshot" :game="snapshot.game" :received-at="receivedAt"  :connected="connected" :error="error" @command="send" />
    <section v-else-if="screen === 'game' && snapshot?.role === 'host' && !snapshot.packName" class="panel upload"
      @dragover.prevent @drop.prevent="uploadPack($event.dataTransfer?.files[0])">
      <h1>Загрузите пак для игры</h1><p>Перетащите ZIP из конструктора или выберите файл.</p>
      <button class="primary" :disabled="busy" @click="packInput?.click()">{{ busy ? 'Проверяем пак…' : 'Выбрать ZIP…' }}</button>
      <p v-if="error" role="alert" class="error">{{ error }}</p>
    </section>
    <div v-else-if="screen === 'game' && startConfirmation && snapshot?.game" class="round-wrap">
      <section class="panel announcement">
        <small>Сверка перед стартом</small>
        <h1>{{ snapshot.packName }}</h1>
        <div class="start-facts">
          <span>Раундов · {{ snapshot.game.rounds }}</span><span>Игроков · {{ snapshot.players.filter(player => player.connected).length }}</span>
          <span>Коты · {{ snapshot.game.settings.cats }}</span><span>Аукционы · {{ snapshot.game.settings.auctions }}</span>
        </div>
        <p class="firstTurn">Чтение {{ snapshot.game.settings.read }} с · Сигнал {{ snapshot.game.settings.buzz }} с · Ответ {{ snapshot.game.settings.answer }} с</p>
        <p v-if="error" role="alert" class="error">{{ error }}</p>
        <div class="start-actions">
          <button :disabled="starting" @click="startConfirmation = false">В лобби</button>
          <button class="primary" :disabled="!connected || starting || !snapshot.players.some(player => player.connected)" @click="startGame">Подтвердить и начать →</button>
        </div>
      </section>
    </div>
    <section v-else-if="snapshot && screen === 'game'" class="panel">
      <div class="panel-head">
        <div><small>Ведущий · {{ snapshot.hostName }}</small><h1>{{ snapshot.packName || 'Лобби' }}</h1></div>
        <span class="status"><i :class="{ ready: connected }"></i>{{ connected ? 'Ожидаем старта' : 'Подключаемся…' }}</span>
      </div>
      <div class="columns">
        <div v-if="snapshot.role === 'host'" class="invite">
          <h2>Приглашение в игру</h2>
          <label for="address">Адрес компьютера в локальной сети</label>
          <input id="address" v-model.trim="inviteOrigin" @input="copied = false">
          <div class="copy"><input id="invite" readonly :value="invite" aria-label="Ссылка приглашения"><button @click="copyInvite">{{ copied ? 'Скопировано' : 'Копировать' }}</button></div>
        </div>
        <div>
          <h2>Игроки <small>{{ snapshot.players.length }} / 8</small></h2>
          <ul class="players">
            <li v-for="player in snapshot.players" :key="player.id"><span>{{ player.name }}</span><small v-if="snapshot.playerId === player.id">Вы</small><small v-else-if="!player.connected">Нет связи</small></li>
            <li v-for="place in 8 - snapshot.players.length" :key="place" class="empty">Место {{ snapshot.players.length + place }}</li>
          </ul>
        </div>
      </div>
      <dialog v-if="settingsBox && snapshot.role === 'host' && snapshot.game" ref="settingsDialog" class="settings-dialog"
        aria-labelledby="settings-title" @close="settingsBox = false">
        <LobbySettings :game="snapshot.game" :players="snapshot.players"
          @close="hideSettings" @save="send('room.settings', $event); hideSettings()">
          <div class="pack-preflight">
            <h3>Быстрая проверка пака</h3>
            <button type="button" :disabled="checking" @click="checkPack">{{ checkProgress ? checkProgress.done + ' / ' + checkProgress.total : checking ? 'Проверяем…' : 'Проверить' }}</button>
            <p v-if="checkResult" role="status">{{ checkResult.issues.length ? 'Недоступные вложения · ' + checkResult.issues.length : checkResult.total ? 'Проверено вложений · ' + checkResult.total : 'Вложений нет' }}</p>
            <ul v-if="checkResult?.issues.length"><li v-for="issue in checkResult.issues" :key="issue.id ?? issue.code">{{ issue.cards?.join(', ') ?? 'Проверка прервана' }}{{ issue.code === 'BROWSER_MEDIA_UNREADABLE' ? ' — браузер не смог открыть файл' : '' }}</li></ul>
            <p v-if="error" role="alert" class="error">{{ error }}</p>
          </div>
        </LobbySettings>
      </dialog>
      <p v-if="error" role="alert" class="error">{{ error }}</p>
      <div v-if="snapshot.role === 'host' && snapshot.game" class="lobby-foot">
        <button :disabled="busy || checking" @click="packInput?.click()">Заменить пак</button>
        <button :disabled="!connected" aria-label="Настройки лобби" title="Настройки лобби" @click="showSettings">⚙</button>
        <button class="primary" :disabled="!connected || !snapshot.players.some(player => player.connected) || busy || checking || !!checkResult?.issues.length" @click="startConfirmation = true">Начать игру →</button>
      </div>
    </section>
    <section v-else-if="!snapshot" class="panel entry">
      <h1>{{ room ? 'Вход в игру' : 'Ведущий' }}</h1>
      <p v-if="error" role="alert" class="error">{{ error }}</p>
      <form v-if="room" @submit.prevent="join">
        <label for="name">Имя игрока</label>
        <input id="name" v-model="name" required maxlength="24" autocomplete="nickname">
        <button class="primary" :disabled="busy">Войти в игру</button>
      </form>
      <p v-else-if="busy" role="status">Открываем лобби…</p>
    </section>
  </main>
  <footer class="diagnostic-footer"><button type="button" @click="downloadDiagnostics">Скачать журнал диагностики</button></footer>
</template>
