<script setup lang="ts">
import { computed } from 'vue'
import type { Player } from './api'
import UiIcon from './UiIcon.vue'

const props = defineProps<{ player: Player; status?: string }>()
const connection = computed(() => props.player.connected ? 'online' : props.player.reconnecting ? 'retry' : 'offline')
</script>

<template>
  <span class="roster-player-identity">
    <span class="identity-avatar player-avatar" aria-hidden="true">
      {{ player.name.slice(0, 1).toUpperCase() }}
      <i :data-connection="connection"/>
    </span>
    <span class="identity-copy">
      <strong>{{ player.name }}</strong>
      <small v-if="connection === 'retry'" class="identity-status"><UiIcon name="reconnect"/>Переподключается</small>
      <small v-else-if="connection === 'offline'" class="identity-status"><b aria-hidden="true">!</b>Нет связи</small>
      <small v-else :class="{ 'identity-online': !status }">{{ status || 'В сети' }}</small>
      <slot/>
    </span>
  </span>
</template>

<style scoped>
.roster-player-identity { display:flex; gap:8px; align-items:center; min-width:0; }
.identity-avatar { position:relative; flex:none; }
.identity-avatar i { position:absolute; inset:auto -2px -2px auto; width:12px; height:12px; border:2px solid #19191c; border-radius:50%; background:#7ed39c; }
.identity-avatar i[data-connection="retry"] { background:#f3a65b; }
.identity-avatar i[data-connection="offline"] { background:#e66772; }
.identity-copy { display:grid; gap:2px; min-width:0; line-height:1.2; }
.identity-copy strong { overflow-wrap:anywhere; }
.identity-copy small { font-size:11px; color:#c0c0c8; }
.identity-status { display:flex; align-items:baseline; gap:4px; }
.identity-status :is(svg,b) { flex:none; width:10px; height:10px; align-self:center; }
.identity-status svg { color:#edba88; }
.identity-status b { display:grid; place-items:center; color:#ffabb2; font-size:10px; line-height:1; }
</style>
