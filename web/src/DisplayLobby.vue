<script setup lang="ts">
import type { Snapshot } from './api'
import UiIcon from './UiIcon.vue'
import LobbyPlayers from './LobbyPlayers.vue'

defineProps<{ snapshot: Snapshot; status: string; capacity: number }>()
const events = [
  { key: 'cats', icon: 'cat', label: 'Кот в мешке', detail: 'Вопрос передают другому игроку' },
  { key: 'auctions', icon: 'auction', label: 'Аукционы', detail: 'Отвечает игрок с наибольшей ставкой' },
] as const
</script>

<template>
  <div class="columns display-lobby">
    <section class="waiting-card">
      <div class="banner"><h2 role="status">{{ status }}</h2><p>Ведущий · {{ snapshot.hostName }}</p></div>
      <dl v-if="snapshot.game" class="facts">
        <div class="round-count">
          <dt><span class="icon"><UiIcon name="rounds"/></span>Раунды</dt>
          <dd class="total">{{ snapshot.game.rounds }}</dd>
          <dd class="detail">{{ snapshot.game.roundQuestions ?? 20 }} вопросов в каждом{{ snapshot.game.warmup ? ' + разминка' : '' }}</dd>
        </div>
        <div v-for="event in events" :key="event.key">
          <dt><span class="icon"><UiIcon :name="event.icon"/></span>{{ event.label }}</dt>
          <dd class="total">{{ snapshot.game.settings[event.key] }}</dd>
          <dd class="detail">{{ event.detail }}</dd>
        </div>
        <div v-if="snapshot.game.settings.doubles" class="round-count"><dt><span class="icon"><UiIcon name="star"/></span>Двойная цена ×2</dt><dd class="total">{{ snapshot.game.settings.doubles }}</dd><dd class="detail">Дополнительно к ×2 из пака</dd></div>
        <div v-if="snapshot.game.settings.riskFree" class="round-count">
          <dt><span class="icon"><UiIcon name="shield"/></span>Вопросы без риска</dt>
          <dd class="total">{{ snapshot.game.settings.riskFree }}</dd>
          <dd class="detail">Отвечает владелец хода без штрафа</dd>
        </div>
      </dl>
    </section>
    <section class="host-lobby-roster">
      <h2>Игроки <small>{{ snapshot.players.length }} / {{ capacity }}</small></h2>
      <LobbyPlayers v-if="snapshot.players.length" :players="snapshot.players" :capacity="capacity"/>
      <div v-else class="empty-roster">
        <span class="icon"><UiIcon name="players"/></span><strong>Пока нет игроков</strong>
        <small>Здесь появятся участники, когда войдут в лобби</small>
      </div>
    </section>
  </div>
</template>

<style scoped>
.display-lobby { grid-template-columns: minmax(0,1fr) minmax(0,1.1fr); }
.waiting-card { display: grid; align-content: start; gap: 17px; padding: 16px; background: linear-gradient(165deg,#1b1d29,#141419 62%); border: 1px solid #30303b; border-radius: 11px; }
.banner { padding: 5px 3px 1px; }
.banner h2 { display: flex; align-items: center; gap: 9px; margin: 0; font-size: 23px; letter-spacing: -.035em; line-height: 1.18; }
.banner h2::before { content: ''; flex: none; width: 7px; height: 7px; border-radius: 50%; background: #a1adff; box-shadow: 0 0 0 4px #8190ff23; }
.banner p { margin: 4px 0 0 16px; font-size: 13px; color: #b9bac9; }
.facts { display: grid; grid-template-columns: repeat(2,minmax(0,1fr)); gap: 9px; margin: 0; }
.facts > div { display: grid; grid-template-columns: minmax(0,1fr) auto; align-content: start; align-items: start; gap: 7px 5px; min-height: 132px; padding: 11px 12px 12px; background: #20212e; border: 1px solid #38394e; border-radius: 9px; }
.facts dt { display: grid; justify-items: start; gap: 7px; font-size: 14px; font-weight: 670; }
.facts dd { margin: 0; }
.facts .total { color: #c5cdff; font-size: 22px; font-weight: 720; line-height: 1.2; }
.facts .detail { grid-column: 1 / -1; color: #b9bac9; font-size: 13px; line-height: 1.3; }
.icon { width: 31px; height: 31px; display: grid; place-items: center; background: #262a43; border: 1px solid #3d4160; border-radius: 9px; color: #c5cdff; }
.icon .ui-icon { width: 16px; height: 16px; }
.facts .round-count { position: relative; grid-column: 1 / -1; align-content: center; gap: 1px 10px; min-height: 63px; padding: 12px 15px 12px 59px; background: #252945; border-color: #42496f; }
.round-count .icon { position: absolute; left: 14px; top: 50%; transform: translateY(-50%); }
.round-count .total { grid-row: span 2; align-self: center; }
.round-count .detail { grid-column: 1; }
.host-lobby-roster { display: flex; flex-direction: column; }
.empty-roster { flex: 1; min-height: 307px; display: grid; place-content: center; justify-items: center; gap: 5px; padding: 20px; text-align: center; border: 1px dashed #3b3b49; border-radius: 9px; background: #151519; }
.empty-roster .icon { width: 43px; height: 43px; margin-bottom: 6px; }
.empty-roster .ui-icon { width: 21px; height: 21px; }
@media (max-width: 700px) {
  .display-lobby { grid-template-columns: minmax(0,1fr); }
  .empty-roster { min-height: 190px; }
}
</style>
