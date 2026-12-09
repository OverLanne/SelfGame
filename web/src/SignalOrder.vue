<script setup lang="ts">
import { useId } from 'vue'
import type { GameView } from './api'

defineProps<{
  order: GameView['signalOrder']
  missing?: GameView['signalMissing']
  playerName: (id: string) => string
}>()
const titleId = useId()
</script>

<template>
  <section class="signal-order">
    <div class="section-heading"><h3 :id="titleId">Порядок сигналов</h3><small>По времени получения</small></div>
    <table :aria-labelledby="titleId"><tbody>
      <tr v-for="([id, delay], index) in order" :key="id">
        <td>{{ String(index + 1).padStart(2, '0') }}</td><th scope="row">{{ playerName(id) }}</th><td>{{ index === 0 ? 'Первый сигнал' : '+' + (delay / 1000).toLocaleString('ru-RU', { minimumFractionDigits: 3, maximumFractionDigits: 3 }) + ' с' }}</td>
      </tr>
    </tbody></table>
    <small v-if="missing?.length">Без сигнала · {{ missing.map(playerName).join(', ') }}</small>
    <small v-else-if="missing === null">Принимаем сигналы, отправленные до блокировки…</small>
  </section>
</template>
