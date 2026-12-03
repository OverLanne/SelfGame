<script setup lang="ts">
defineProps<{ connected: boolean }>()
</script>
<template>
  <span class="connection-dot" :class="{ offline: !connected }" role="img"
    :aria-label="connected ? 'На связи' : 'Нет связи'" :title="connected ? 'На связи' : 'Нет связи'">{{ connected ? '' : '!' }}</span>
</template>
<style scoped>
.connection-dot{display:inline-grid;place-items:center;vertical-align:middle;flex:none;margin-inline-end:5px;width:8px;height:8px;border-radius:50%;background:#7ed39c}
.connection-dot.offline{width:15px;height:15px;background:#e66772;color:#181016;font:800 12px/1 system-ui}
</style>
