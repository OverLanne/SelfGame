<script setup lang="ts">
import { computed } from 'vue'
import type { GameView, Snapshot } from './api'
import { scoreLabel } from './gameLabels'
import DeckGlyph from './DeckGlyph.vue'

const props = defineProps<{
  intro: NonNullable<GameView['specialIntro']>
  snapshot: Snapshot
  remaining: number | null
  seconds: number
  penalty: boolean
}>()
const titles = { double: 'Двойная цена', risk: 'Вопрос без риска', cat: 'Кот в мешке', auction: 'Аукцион' }
// The server sends the award. Keep the board price visible above the rule.
const nominal = computed(() => ['double', 'risk'].includes(props.intro.kind)
  ? props.intro.points / 2 : props.intro.points)
const detail = computed(() => {
  const { kind, recipient } = props.intro
  if (kind === 'double') return 'Цена вопроса удвоена'
  if (kind === 'auction') return 'Отвечает тот, кто предложит больше очков'
  if (kind === 'cat') {
    const chooser = props.snapshot.game?.chooser
    if (chooser && chooser === props.snapshot.playerId) return 'Вы выбираете, кому передать вопрос'
    const name = props.snapshot.players.find(p => p.id === chooser)?.name ?? 'Ведущий'
    return name + ' выбирает, кому передать вопрос'
  }
  if (recipient === props.snapshot.playerId) return 'Ваш личный вопрос'
  return 'Отвечает ' + (props.snapshot.players.find(p => p.id === recipient)?.name ?? 'игрок')
})
const time = computed(() => Math.max(0, props.remaining ?? props.seconds * 1000))
</script>

<template>
  <section class="special-intro interlude" role="status">
    <DeckGlyph :kind="intro.kind" aria-hidden="true"/>
    <b>{{ intro.topic }} · {{ scoreLabel(nominal) }}</b>
    <h1>{{ titles[intro.kind] }}</h1>
    <span>{{ detail }}</span>
    <em v-if="intro.kind === 'auction'">Стартовая цена · {{ intro.points }}</em>
    <em v-else-if="intro.kind === 'cat'">Передача другому игроку</em>
    <em v-else-if="intro.kind === 'double'">Новая цена · {{ scoreLabel(intro.points) }}</em>
    <em v-else>Верно +{{ intro.points }}　/　Ошибка 0</em>
    <i aria-hidden="true" :style="{ transform: 'scaleX(' + Math.min(1, time / (seconds * 1000)) + ')' }"/>
  </section>
</template>

<style scoped>
.special-intro svg { width:clamp(44px,7cqw,78px) }
.special-intro h1 { font-size:clamp(29px,5cqw,54px); line-height:1.15; letter-spacing:-.032em; color:white; margin:0 }
.special-intro em { font-weight:600; font-style:normal; font-size:.9em; padding:.45em 1em; border-radius:.5em; background:#10101899 }
.special-intro i { width:36%; height:max(3px,.45cqw); border-radius:10px; background:currentColor; transform-origin:left }
</style>
