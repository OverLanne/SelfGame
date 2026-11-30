<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import Builder from './Builder.vue'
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
const inviteOrigin = ref(location.origin)
const invite = computed(() => snapshot.value ? inviteOrigin.value + '/join/' + snapshot.value.roomId : '')
let channel: WebSocket | undefined
let retry: number | undefined
let stopped = false

function connect(view: Snapshot) {
  snapshot.value = view
  const url = new URL('/api/v1/rooms/' + view.roomId + '/live', location.origin)
  url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:'
  url.searchParams.set('role', view.role)
  channel = new WebSocket(url)
  channel.onmessage = event => {
    const message = JSON.parse(event.data)
    if (message.kind === 'snapshot') {
      connected.value = true
      snapshot.value = message.payload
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
    <Builder v-if="builderOpened" v-show="screen === 'builder'" />
    <section v-if="snapshot && screen === 'game'" class="panel">
      <div class="panel-head">
        <div><small>Ведущий · {{ snapshot.hostName }}</small><h1>Лобби</h1></div>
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
