<script setup lang="ts">
defineProps<{ kind: string; published?: boolean }>()
</script>
<template>
  <svg viewBox="0 0 48 48" fill="none" stroke="currentColor" stroke-width="2.65" stroke-linecap="round" stroke-linejoin="round">
          <path v-if="published" d="M6 24l12 12L42 10"/>
          <template v-else-if="kind==='auction'">
            <g transform="rotate(-42 21 19)"><rect x="11" y="12" width="20" height="14" rx="2"/><rect x="7" y="10" width="5" height="18" rx="1.5"/><rect x="30" y="10" width="5" height="18" rx="1.5"/><path d="M18 26v18a3 3 0 0 0 6 0V26"/></g>
            <path d="M4 43h24M7 43v-2q0-3 3-3h12q3 0 3 3v2"/>
          </template>
          <path v-else-if="kind==='cat'" d="M10 23Q8 18 11 14V5l8 5q5-2 10 0l8-5v9q3 4 1 9M17 16v1m14-1v1m-8 2h2M6 22q18 5 36 0l-3 7q7 13-4 14H13Q2 42 9 29zM9 29q15 4 30 0M23 31l-4 6m6-6 4 6"/>
          <path v-else-if="kind==='double'" transform="translate(-6 -6) scale(1.25)" d="M12 20l9 10m0-10-9 10M27 20c0-6 10-6 10 0 0 4-10 8-10 12h10"/>
          <path v-else-if="kind==='risk'" d="M24 4q9 6 17 6v11q0 14-17 23Q7 35 7 21V10q8 0 17-6ZM16 23l6 6 11-12"/>
          <template v-else><rect x="9" y="4" width="30" height="40" rx="5"/><path d="M18 18a6 6 0 1 1 9 5.2Q24 25 24 28M24 34v.2"/></template>
        </svg>
</template>
