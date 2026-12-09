<script setup lang="ts">
import { computed } from 'vue'
import type { Player } from './api'
import PlayerIdentity from './PlayerIdentity.vue'
import UiIcon from './UiIcon.vue'

const props = defineProps<{ players: Player[]; capacity?: number; mine?: string | null; host?: boolean }>()
const emit = defineEmits<{ remove: [player: Player] }>()
const seats = computed(() => props.capacity === undefined ? props.players :
  Array.from({ length: props.capacity }, (_, slot) => props.players.find((player, index) => (player.seat ?? index) === slot)))
</script>
<template>
  <ul class="players lobby-players">
    <li v-for="(player,index) in seats" :key="index" :class="{ empty: !player, 'self-seat': player && player.id === mine }">
      <template v-if="player">
        <PlayerIdentity class="seat-info" :player="player" :status="player.id === mine ? 'Вы' : host ? 'В игре' : 'В лобби'"/>
        <button v-if="host" class="quiet-icon seat-action" :class="{ 'remove-offline': !player.connected }" :aria-label="(player.connected ? 'Управлять местом ' : 'Убрать игрока ') + player.name" :title="player.connected ? 'Управление местом' : 'Убрать игрока'" @click="emit('remove', player)"><UiIcon :name="player.connected ? 'more' : 'close'"/></button>
      </template>
      <span v-else>Место {{ index + 1 }}</span>
    </li>
  </ul>
</template>
