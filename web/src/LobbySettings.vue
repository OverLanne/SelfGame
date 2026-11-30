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
    <div class="settings-columns">
      <fieldset>
        <legend>Первый ход</legend>
        <label>Кто выбирает первым
          <select v-model="form.first"><option :value="null">Жеребьёвка</option>
            <option v-for="player in players" :key="player.id" :value="player.id">{{ player.name }}</option>
          </select>
        </label>
        <label><input v-model="form.penalty" type="checkbox"> Штраф за неверный ответ</label>
        <label><input v-model="form.autoplay" type="checkbox"> Автовоспроизведение</label>
      </fieldset>
      <fieldset>
        <legend>Таймеры и события</legend>
        <label>Чтение, с<input v-model.number="form.read" type="number" min="1" max="120" required></label>
        <label>Приём сигналов, с<input v-model.number="form.buzz" type="number" min="1" max="120" required></label>
        <label>Ответ, с<input v-model.number="form.answer" type="number" min="1" max="120" required></label>
        <label>Коты<input v-model.number="form.cats" type="number" min="0" :max="game.rounds * 20 - form.auctions" required></label>
        <label>Аукционы<input v-model.number="form.auctions" type="number" min="0" :max="game.rounds * 20 - form.cats" required></label>
      </fieldset>
    </div>
    <slot />
    <div class="host-actions"><button type="button" @click="emit('close')">Отмена</button><button class="primary">Сохранить</button></div>
  </form>
</template>
