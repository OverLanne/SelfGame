<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import Builder from './Builder.vue'
import Round from './Round.vue'
import LobbySettings from './LobbySettings.vue'
import { newId } from './draft'
import { api, ApiError, type Snapshot } from './api'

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
const checking = ref(false)
const checkResult = ref<{ total: number; issues: { id?: string; code: string; cards?: string[] }[] }>()
let lastLock: string | null = null
const inviteOrigin = ref(location.origin)
const invite = computed(() => snapshot.value ? inviteOrigin.value + '/join/' + snapshot.value.roomId : '')
let channel: WebSocket | undefined
let retry: number | undefined
let stopped = false

function connect(view: Snapshot) {
  receivedAt.value = performance.now()
  snapshot.value = view
  const url = new URL('/api/v1/rooms/' + view.roomId + '/live', location.origin)
  url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:'
  url.searchParams.set('role', view.role)
  channel = new WebSocket(url)
  channel.onmessage = event => {
    const message = JSON.parse(event.data)
    if (message.kind === 'error' && message.code !== 'SIGNAL_CLOSED' && message.code !== 'STALE_PHASE') {
      error.value = message.code === 'INVALID_BID' ? 'Ставка недоступна. Проверьте ставку и свой предел.' : 'Действие не принято. Проверьте текущее состояние игры.'
    }
    if (message.kind === 'snapshot') {
      connected.value = true
      receivedAt.value = performance.now()
      snapshot.value = message.payload
      const incoming = message.payload as Snapshot
      const lock = incoming.game?.signalWindow
      if (incoming.role === 'player' && lock && lock !== lastLock) {
        lastLock = lock
        send('buzz.lockAck', {}, lock)
      }
    }
  }
  channel.onclose = () => {
    connected.value = false
    if (!stopped) retry = window.setTimeout(() => connect(snapshot.value!), 1500)
  }
}

onMounted(async () => {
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
    if (!(room && failure instanceof ApiError && failure.status === 401)) {
      error.value = room ? 'Комната недоступна. Проверьте ссылку приглашения.' : 'Откройте ссылку ведущего из терминала.'
    }
  } finally {
    busy.value = false
  }
})

onUnmounted(() => {
  stopped = true
  window.clearTimeout(retry)
  channel?.close()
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

async function checkPack() {
  if (!snapshot.value || checking.value) return
  checking.value = true
  error.value = ''
  try { checkResult.value = await api('/rooms/' + snapshot.value.roomId + '/check', {}) }
  catch { error.value = 'Проверка пака не завершилась. Повторите попытку.' }
  finally { checking.value = false }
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
  <header class="app-header"><strong>Своя игра</strong><nav v-if="snapshot?.role === 'host'" class="mode-control" aria-label="Раздел приложения">
    <button :aria-pressed="screen === 'game'" @click="screen = 'game'">Игра</button>
    <button :aria-pressed="screen === 'builder'" @click="builderOpened = true; screen = 'builder'">Конструктор</button>
  </nav></header>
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
            <li v-for="player in snapshot.players" :key="player.id">{{ player.name }}<small v-if="snapshot.playerId === player.id">Вы</small></li>
            <li v-for="place in 8 - snapshot.players.length" :key="place" class="empty">Место {{ snapshot.players.length + place }}</li>
          </ul>
        </div>
      </div>
      <LobbySettings v-if="settingsBox && snapshot.role === 'host' && snapshot.game" :game="snapshot.game" :players="snapshot.players"
        @close="settingsBox = false" @save="send('room.settings', $event); settingsBox = false" />
      <div v-if="settingsBox && snapshot.role === 'host'" class="lobby-settings">
        <h2>Быстрая проверка пака</h2>
        <button :disabled="checking" @click="checkPack">{{ checking ? 'Проверяем…' : 'Проверить' }}</button>
        <p v-if="checkResult" role="status">{{ checkResult.issues.length ? 'Недоступные фото · ' + checkResult.issues.length : checkResult.total ? 'Проверено фото · ' + checkResult.total : 'Вложений нет' }}</p>
        <ul v-if="checkResult?.issues.length"><li v-for="issue in checkResult.issues" :key="issue.id ?? issue.code">{{ issue.cards?.join(', ') ?? 'Проверка прервана' }}</li></ul>
      </div>
      <p v-if="error" role="alert" class="error">{{ error }}</p>
      <div v-if="snapshot.role === 'host' && snapshot.game" class="lobby-foot">
        <button :disabled="busy || checking" @click="packInput?.click()">Заменить пак</button>
        <button :disabled="!connected" aria-label="Настройки лобби" title="Настройки лобби" @click="settingsBox = !settingsBox">⚙</button>
        <button class="primary" :disabled="!connected || !snapshot.players.length || busy || checking || !!checkResult?.issues.length" @click="send('room.start')">Начать игру →</button>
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
</template>
