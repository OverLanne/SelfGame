<script setup lang="ts">
import { computed } from 'vue'
import type { GameView, Snapshot } from './api'
import { clockLabel, scoreLabel } from './gameLabels'

const props = defineProps<{ game: GameView; snapshot: Snapshot; remaining: number | null; mode: string }>()
const verdict = computed(() => props.mode === 'right' || props.mode === 'wrong' ? props.game.verdict : null)
const id = computed(() => verdict.value?.player ?? props.game.speaker ?? '')
const player = computed(() => props.snapshot.players.find(p => p.id === id.value)?.name ?? '—')
const initial = computed(() => Array.from(player.value)[0])
const clock = computed(() => clockLabel(props.remaining ?? 0))
const progress = computed(() => Math.min(100, (props.remaining ?? 0) / (10 * Math.max(1,
  props.mode === 'reading' ? props.game.settings.read : props.game.settings.answer))) + '%')
</script>

<template>
  <aside class="answer-rail" :class="mode" :style="{ '--remaining': progress }">
    <Transition name="rail-swap">
    <div v-if="mode==='reading'" class="read-dial">
      <div class="clock-ring"><strong>{{ clock }}</strong></div><b>Чтение вопроса</b>
    </div>
    <div v-else-if="mode==='answer'" class="answer-ticket">
      <div class="who"><i>{{ initial }}</i><div><small>Отвечает</small><b>{{ player }}</b><span>{{ scoreLabel(game.scores[id] ?? 0) }}</span></div></div>
      <div v-if="game.settings.unlimitedAnswer" class="unlimited"><svg viewBox="0 0 84 40" aria-hidden="true"><path d="M42 20C33 8 28 4 20 4a16 16 0 0 0 0 32c8 0 13-4 22-16S56 4 64 4a16 16 0 0 1 0 32c-8 0-13-4-22-16Z"/></svg>Без лимита</div>
      <div v-else class="countdown"><strong>{{ clock }}</strong><div class="meter"/></div>
      <div class="coupon"><div><small>{{ game.auctionResult?.winner ? 'Ставка' : 'Цена вопроса' }}</small><b>{{ game.question?.points }}</b></div><div class="barcode"/></div>
    </div>
    <div v-else-if="verdict" class="outcome" role="status">
      <i v-if="verdict.correct">{{ initial }}</i>
      <template v-if="verdict.correct">
        <b>{{ player }} · Верный ответ</b>
        <strong>{{ verdict.delta>0 ? '+' : '' }}{{ scoreLabel(verdict.delta) }}</strong>
      </template>
      <template v-else><b>Неверно</b><small>{{ player }} · {{ scoreLabel(verdict.delta) }}</small></template>
      <div class="seal"><svg viewBox="0 0 32 32" aria-hidden="true">
        <path pathLength="1" :d="verdict.correct ? 'M5 16l7 7L27 8' : 'M8 8L24 24M24 8L8 24'"/>
      </svg></div>
    </div>
    </Transition>
  </aside>
</template>

<style scoped>
.answer-rail{position:relative;min-width:0;margin-left:2cqw;display:grid;overflow:hidden;border-radius:1.6cqw;--ink:var(--tone,#d4d7fa);background:linear-gradient(150deg,var(--glow,#2f3246),#191921 65%);border:1px solid color-mix(in srgb,var(--ink) 27%,#191921);text-align:center;font-variant-numeric:tabular-nums}
.read-dial{min-width:0;display:grid;align-content:center;justify-items:center;gap:3cqw;font-size:clamp(13px,1.8cqw,23px);padding:12px}
.read-dial .clock-ring{width:15.5cqw;padding:.8cqw;background:conic-gradient(var(--ink) var(--remaining),#ffffff1a 0)}
.read-dial .clock-ring strong{font-size:4.1cqw;letter-spacing:-.15cqw}
.answer-ticket{display:grid;grid-template-rows:minmax(15cqw,auto) 15cqw 1fr;min-width:0}
.who,.coupon>div:first-child{display:flex;align-items:center;gap:1.3cqw}
.who{justify-content:center;text-align:left;padding:1.4cqw;overflow-wrap:anywhere}
.who i,.outcome i{display:grid;place-items:center;flex:none;border-radius:50%;width:7cqw;height:7cqw;font:700 3.3cqw system-ui;background:var(--glow,#303048);color:var(--ink);border:1px solid}
.who b{display:block;font-size:clamp(17px,3.3cqw,38px);line-height:1.1}
.who span,.answer-ticket small{font-size:clamp(12px,1.7cqw,22px);color:#d8d8e1}
.coupon,.countdown,.unlimited{display:grid;align-content:center;gap:1.4cqw;padding:0 2.7cqw;color:var(--ink)}
.countdown strong{font-size:6cqw;letter-spacing:-.2cqw;line-height:1.1}
.countdown{padding-bottom:2cqw;gap:1.6cqw}
.meter{height:max(3px,.56cqw);border-radius:1cqw;background:linear-gradient(to right,var(--ink) var(--remaining),#ffffff22 var(--remaining))}
.coupon{position:relative;background:#ffffff07;border-top:1px dashed #acaec1}
.coupon:before{content:'';position:absolute;inset:-1cqw 0 auto;height:2cqw;background:radial-gradient(circle at 0,#131318 .96cqw,transparent 1cqw),radial-gradient(circle at 100%,#131318 .96cqw,transparent 1cqw)}
.coupon>div:first-child{justify-content:space-between;flex-wrap:wrap}
.coupon b{font-size:clamp(16px,2.9cqw,38px)}
.barcode{background:repeating-linear-gradient(90deg,currentColor 0 .16cqw,transparent .16cqw .5cqw,currentColor .5cqw .95cqw,transparent .95cqw 1.2cqw,currentColor 1.2cqw 1.4cqw,transparent 1.4cqw 1.9cqw);height:2.5cqw;opacity:.55}
.unlimited{justify-items:center;font-size:clamp(13px,2.1cqw,26px);font-weight:600}
.unlimited svg{width:8.4cqw;fill:none;stroke:currentColor;stroke-width:5}
.right{background:radial-gradient(ellipse at 50% 5%,#245441,#152422);color:#b1f6d5}
.wrong{background:radial-gradient(ellipse at 50% 20%,#532733,#23181f);color:#ffb8bf}
.outcome{display:flex;flex-direction:column;align-items:center;justify-content:center;gap:2cqw;line-height:1.4;overflow-wrap:anywhere;font-size:3.6cqw;padding:2cqw}
.outcome strong{font-size:5cqw}
.outcome i{position:relative;width:11cqw;height:11cqw;background:#265c4d;color:#bbf9d5;border:0;font-size:5cqw}
.seal{display:grid;place-items:center;border-radius:50%;width:16cqw;height:16cqw;background:#acface;color:#184037}
.right .seal{position:absolute;top:50%;left:50%;transform:translate(-50%,-50%) translate(3.5cqw,-4.52cqw) scale(.25)}
.wrong .outcome{font-size:2.15cqw}
.wrong .seal{order:-1;background:#ffadb4;color:#571c2b}
.seal svg{width:74%;fill:none;stroke:currentColor;stroke-linecap:round;stroke-linejoin:round;stroke-width:3}
@media(prefers-reduced-motion:no-preference){
  .rail-swap-enter-active {transition:opacity .12s ease .09s}
  .rail-swap-leave-active {position:absolute;inset:0;transition:opacity .085s ease}
  .rail-swap-enter-from,.rail-swap-leave-to {opacity:0}
  .right .seal{animation:appear-seal .22s ease backwards,dock .53s .934s ease both}
  .right .outcome>:not(.seal){animation:portrait .47s 1.14s ease backwards}
  .right .outcome>i:not(.seal){animation:portrait .53s .934s ease backwards}
  .seal{animation:appear-seal .28s ease backwards}
  .seal path{stroke-dasharray:1;animation:draw .288s ease backwards}
  .right .seal path{animation-duration:.409s}
  .wrong svg{animation:shake .525s .225s ease}
}
@keyframes appear-seal{from{opacity:0;scale:.6}70%{scale:1.07}}
@keyframes dock{from{transform:translate(-50%,-50%)}}
@keyframes portrait{from{opacity:0;transform:translateY(10px) scale(.86)}}
@keyframes draw{from{stroke-dashoffset:1}}
@keyframes shake{20%,60%{transform:translateX(-8%) rotate(-10deg)}40%,80%{transform:translateX(8%) rotate(10deg)}}
/* Moving the rail must not resize the card when its width approaches zero. */
@container (min-width:541px) {
  .answer-rail { contain:size; grid-template:minmax(0,1fr) / minmax(0,1fr); opacity:clamp(0,(var(--rail-span) - 5) / 12,1) }
  .answer-ticket,.read-dial,.wrong .outcome { justify-self:center; width:calc(29cqw - 2px);
    scale:clamp(0,(var(--rail-span) - 2) / 29,1) }
  .right .outcome {position:relative;justify-self:center;width:calc(67cqw - 2px)}
  .display-deck:not(.right) .answer-rail.right .outcome {scale:clamp(0,(var(--rail-span) - 2) / 67,1);opacity:clamp(0,(var(--rail-span) - 24) / 42,1)}
}
@container (max-width:540px){
  .answer-rail{margin:10px 0 0;min-height:100px}
  .answer-ticket{grid-template-columns:1.3fr 1fr 1fr;grid-template-rows:auto}
  .coupon{border:0;border-left:1px dashed #acaec1}
  .coupon:before{display:none}
  .read-dial{display:flex;align-items:center;justify-content:center;gap:20px}
  .read-dial .clock-ring{width:62px}
  .read-dial .clock-ring strong{font-size:16px}
  .outcome{font-size:4cqw}
}
</style>
