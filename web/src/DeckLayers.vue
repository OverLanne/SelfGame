<template>
  <span class="deck-layers" aria-hidden="true">
    <i v-for="depth in [4,3,2,1]" :key="depth" :style="{ '--depth':depth }"/>
  </span>
</template>

<style scoped>
.deck-layers { position:absolute; inset:0; pointer-events:none; z-index:-1 }
.match .deck-layers { top:-4cqw }
.deck-layers i {
  position:absolute;
  inset:calc((4 - var(--depth)) * var(--stack-step, 2.174%)) calc(var(--depth) * 2%) 12%;
  border:1px solid color-mix(in srgb,#393a47,var(--tone) 26%);
  border-radius:1.6cqw;
  background:color-mix(in srgb,#1a1a22,var(--glow) calc(75% - var(--depth) * 10%));
  box-shadow:0 .6cqw 1.6cqw #0002;
}
</style>
