<script setup lang="ts">
import { computed } from 'vue'
import type { GameView, Snapshot } from './api'
import { scoreLabel } from './gameLabels'
import UiIcon from './UiIcon.vue'

const props = defineProps<{
  intro: NonNullable<GameView['specialIntro']>
  snapshot: Snapshot
  remaining: number | null
  seconds: number
  penalty: boolean
}>()
const titles = { double: 'Двойная цена', risk: 'Вопрос без риска', cat: 'Кот в мешке', auction: 'Аукцион' }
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
  <section class="panel announcement round-opening special-intro" :class="intro.kind" role="status">
    <div class="announcement-shapes" aria-hidden="true"><i/><i/><i/></div>
    <div class="intro-mark" aria-hidden="true"><template v-if="intro.kind === 'double'">×2</template>
      <UiIcon v-else :name="intro.kind === 'risk' ? 'shield' : intro.kind"/>
    </div>
    <div class="intro-topic">{{ intro.topic }}<template v-if="intro.kind !== 'auction'"> · {{ scoreLabel(intro.points) }}</template></div>
    <h1>{{ titles[intro.kind] }}</h1>
    <div class="intro-detail">{{ detail }}</div>
    <div v-if="intro.kind === 'auction'" class="intro-prices"><span>Стартовая цена</span><strong>{{ scoreLabel(intro.points) }}</strong></div>
    <div v-else class="intro-prices">
      <b>Верно +{{ intro.points }}</b>
      <b :class="{ loss: penalty && intro.kind !== 'risk' }">{{ intro.kind === 'risk' ? 'Ошибка или пас' : 'Ошибка' }} {{ penalty && intro.kind !== 'risk' ? '−' + intro.points : '0' }}</b>
    </div>
    <div class="intro-time" aria-hidden="true">{{ intro.kind === 'auction' ? 'До начала торгов' : intro.kind === 'cat' ? 'До выбора игрока' : 'До открытия вопроса' }} · {{ Math.ceil(time / 1000) }} с
      <div><i :style="{ transform: 'scaleX(' + Math.min(1, time / (seconds * 1000)) + ')' }"/></div>
    </div>
  </section>
</template>

<style scoped>
.special-intro{align-self:center;justify-self:center;width:min(900px,100%);margin:clamp(8px,4vh,44px) auto;padding:clamp(20px,5vh,52px) 16px;overflow-wrap:anywhere}
.special-intro .announcement-shapes i{background:var(--glow)}
.intro-mark{margin:0 auto 14px;display:grid;place-items:center;width:60px;aspect-ratio:1;border-radius:16px;background:#11131d66;color:var(--tone);border:1px solid color-mix(in srgb,var(--tone) 45%,transparent);font-size:30px;font-weight:750}
.intro-mark svg{width:36px;height:36px}
.intro-topic,.intro-time{color:var(--tone);font-size:14px;font-weight:600}
.special-intro h1{font-size:clamp(26px,5vw,54px);margin:8px auto;line-height:1.14;animation:none}
.intro-detail{font-size:clamp(16px,2vw,22px)}
.intro-prices,.intro-time{width:min(350px,100%);margin:18px auto 0}
.intro-prices{display:flex;flex-wrap:wrap;justify-content:space-between;gap:6px;padding:12px 14px;border-radius:9px;background:#0b0c12a8;font-size:clamp(13px,2vw,16px)}
.intro-prices b:first-child{color:#a2e4bb}.loss{color:#ffb3bd}
.intro-time>div{margin-top:9px;background:#ffffff20;border-radius:4px;overflow:hidden}
.intro-time i{display:block;transform-origin:left;background:var(--tone);height:4px}
@media(prefers-reduced-motion:no-preference){.intro-time i{transition:transform .1s linear}}
@media(max-height:650px){.intro-mark{width:46px;font-size:23px;margin-bottom:6px}.intro-prices,.intro-time{margin-top:10px}.special-intro{margin:6px auto;padding:14px}}
</style>
