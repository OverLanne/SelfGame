<script setup lang="ts">
defineProps<{ name: keyof typeof paths }>()
const paths = {
  back: 'M19 12H5m6-6-6 6 6 6',
  download: 'M12 3v12m-5-5 5 5 5-5M5 16v4h14v-4',
  upload: 'M12 16V4m-5 5 5-5 5 5M5 16v4h14v-4',
  plus: 'M12 5v14M5 12h14',
  grid: 'M4 5h16v14H4zm0 5h16M10 5v14',
  eye: 'M2 12s4-6 10-6 10 6 10 6-4 6-10 6-10-6-10-6zm10-2a2 2 0 1 0 0 4 2 2 0 0 0 0-4z',
  eyeOff: 'M3 3l18 18M10 6a10 10 0 0 1 2 0c6 0 10 6 10 6a18 18 0 0 1-5 5M6 7a19 19 0 0 0-4 5s4 6 10 6a12 12 0 0 0 3-.4',
  share: 'M3 8V5h18v14h-8M3 12a7 7 0 0 1 7 7M3 16a3 3 0 0 1 3 3m-3 0h.1',
  skip: 'm5 5 10 7-10 7zM19 5v14',
  pause: 'M8 5v14M16 5v14',
  settings: 'M10 3h4l1 3 3 1 3 3-2 2 1 3-2 3-3-1-2 3h-3l-2-3-3 1-2-3 1-3-2-2 3-3 3-1zM15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0z',
  list: 'M8 6h12M8 12h12M8 18h12M4 6h.1M4 12h.1M4 18h.1',
  edit: 'm4 17 12-12 3 3L7 20H4zm10-10 3 3',
  arrow: 'M4 12h15m-6-6 6 6-6 6',
  check: 'm5 12 4 4L19 6',
  close: 'm6 6 12 12M18 6 6 18',
  play: 'm8 5 12 7-12 7z',
  expand: 'M9 4H4v5m11-5h5v5M4 15v5h5m11-5v5h-5',
  shrink: 'M4 9h5V4m11 5h-5V4M9 20v-5H4m11 5v-5h5',
  more: 'M5 12h.1m6.9 0h.1m6.9 0h.1',
  copy: 'M10 8h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-8a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2zm5-2V5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h1',
  chevron: 'm6 9 6 6 6-6',
  lock: 'M7 10h10a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2zm1 0V7a4 4 0 0 1 8 0v3',
  signal: 'm13 2-8 12h6l-1 8 9-13h-6z',
  clock: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zm0 4v5l3 2',
  mic: 'M9 5a3 3 0 0 1 6 0v7a3 3 0 0 1-6 0zm-4 5v2a7 7 0 0 0 14 0v-2m-7 9v3m-4 0h8',
}
</script>
<template><svg class="ui-icon" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path :d="paths[name]"/></svg></template>
