<script setup lang="ts">
import { ref } from 'vue'
import type { GameView, Player } from './api'
const props = defineProps<{ game: GameView; players: Player[] }>()
const emit = defineEmits<{ save: [settings: GameView['settings']]; close: [] }>()
const form = ref({ ...props.game.settings })
</script>

<template>
  <form class="lobby-settings" @submit.prevent="emit('save', form)">
    <h2 id="settings-title">Настройки лобби</h2>
    <div class="settings-columns lobby-settings-grid">
      <fieldset class="setting-card">
        <h3>Первый ход</h3><label>Кто выбирает первый вопрос
          <select v-model="form.first"><option :value="null">Жеребьёвка при старте</option>
            <option v-for="player in players" :key="player.id" :value="player.id">{{ player.name }}</option>
          </select>
        </label>
      </fieldset>
      <fieldset class="setting-card">
        <h3>Таймеры</h3><div class="setting-timers">
          <label>Чтение<input v-model.number="form.read" aria-label="Чтение, с" type="number" min="1" max="120" required></label>
          <label>Приём сигнала<input v-model.number="form.buzz" aria-label="Приём сигнала, с" type="number" min="1" max="120" required></label>
          <label>Устный ответ<input v-model.number="form.answer" aria-label="Устный ответ, с" type="number" min="1" max="120" required></label>
        </div>
      </fieldset>
      <fieldset class="setting-card">
        <h3>Правила ответа</h3>
        <label class="toggle-row">Автостарт аудио и видео<input v-model="form.autoplay" type="checkbox" role="switch"></label>
        <label class="toggle-row">Штраф за неверный ответ<input v-model="form.penalty" type="checkbox" role="switch"></label>
      </fieldset>
      <fieldset class="setting-card">
        <h3>События на всю игру</h3><div class="setting-events">
          <label>Кот в мешке<input v-model.number="form.cats" type="number" min="0" :max="game.rounds * 20 - form.auctions" required></label>
          <label>Аукцион<input v-model.number="form.auctions" type="number" min="0" :max="game.rounds * 20 - form.cats" required></label>
        </div>
      </fieldset>
    </div>
    <slot />
    <div class="host-actions"><button type="button" @click="emit('close')">Отмена</button><button class="primary">Сохранить</button></div>
  </form>
</template>
