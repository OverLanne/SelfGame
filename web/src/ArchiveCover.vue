<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { closeOnBackdrop, trackBackdropPress } from './dialogBackdrop'
import { flyFolder } from './flyFolder'
import type { MediaQuality } from './archiveTransfer'

const props = defineProps<{ title: string; summary: string; picker: boolean; busy: boolean; game?: boolean }>()
const emit = defineEmits<{ close: []; save: [filename: string, quality: MediaQuality] }>()
const dialog = ref<HTMLDialogElement>()
const form = ref<HTMLFormElement>()
const base = (value: string) => value.trim().replace(/(\.zip)+$/i, '').trim() || 'pack'
const name = ref(base(props.title))
const quality = ref<MediaQuality>('compact')
onMounted(() => dialog.value?.showModal())
const leaving = ref(false)
async function dismiss() {
  const modal = dialog.value
  if (leaving.value || !modal) return
  leaving.value = true
  if (!matchMedia('(prefers-reduced-motion: reduce)').matches) {
    await modal.animate([{ opacity: 1 }, { opacity: 0, transform: 'translateY(18px) scale(.96)' }],
      { duration: 210, easing: 'ease-in', fill: 'forwards' }).finished.catch(() => {})
  }
  modal.close()
}
defineExpose({
  dismiss,
  fly: (panel: HTMLElement, stub: HTMLElement) => flyFolder(form.value!, panel, stub),
})
</script>

<template>
  <Teleport to="body">
    <dialog ref="dialog" class="archive-cover" aria-labelledby="archive-title" @close="emit('close')"
      @cancel.prevent="!busy && dismiss()" @pointerdown="trackBackdropPress"
      @click="!busy && closeOnBackdrop($event, dismiss)">
      <form ref="form" @submit.prevent="!busy && !leaving && emit('save', base(name) + '.zip', game ? quality : 'original')">
        <div class="hero">
          <img class="art" src="./ArchiveFolder.svg" alt="">
          <h2 id="archive-title">{{ picker ? 'Сохранить архив' : 'Скачать архив' }}</h2>
          <div class="sub">{{ summary }}</div>
          <button type="button" class="close" aria-label="Закрыть" :disabled="busy" @click="dismiss"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6 6 18"/></svg></button>
        </div>
        <div class="paper">
          <label for="archive-name">Имя файла</label>
          <div class="filename-row">
            <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M14 3H6a1 1 0 0 0-1 1v16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V9ZM14 3v6h6M9 13h6M9 17h4"/></svg>
            <input id="archive-name" v-model="name" autocomplete="off" spellcheck="false" aria-describedby="archive-ext" @blur="name = base(name)">
            <span id="archive-ext">.zip</span>
          </div>
          <label v-if="game" class="archive-quality">Качество медиа
            <select v-model="quality" :disabled="busy">
              <option value="compact">Компактное</option>
              <option value="original">Исходное</option>
            </select>
            <small v-if="quality === 'compact'">Готовые компактные копии добавляются в ZIP. Остальные файлы сохраняются в исходном качестве.</small>
          </label>
          <div class="hint">
            <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M3 7V5a1 1 0 0 1 1-1h6l2 3h8a1 1 0 0 1 1 1v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Zm0 3h18"/></svg>
            {{ picker ? 'Место сохранения выбирается в системном диалоге.' : 'Папку можно выбрать, если в браузере включён запрос места сохранения.' }}
          </div>
        </div>
        <footer>
          <button type="button" :disabled="busy" @click="dismiss">Отмена</button>
          <button class="download" :disabled="busy"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3v12m-5-5 5 5 5-5M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4"/></svg>{{ picker ? 'Сохранить' : 'Скачать ZIP' }}</button>
        </footer>
      </form>
    </dialog>
  </Teleport>
</template>

<style scoped>
.archive-quality { display:grid; gap:5px; margin-top:12px }
.archive-quality select { width:100% }
.archive-quality small { font-size:12px }
.archive-cover { max-width:none; width:min(568px,calc(100% - 32px)); max-height:calc(100dvh - 24px); border:1px solid #35353e; padding:0; border-radius:16px; background:#161619; box-shadow:0 24px 70px #000a }
.archive-cover::backdrop { background:#08080bc0; backdrop-filter:blur(5px) }
form { --pad:21px; --in:20px; --bt:113px; color:#f3f3f7; font:15px/1.45 system-ui,sans-serif }
button { display:inline-flex; justify-content:center; align-items:center; gap:8px; min-height:42px; padding:0 15px; white-space:nowrap; border-radius:9px; background:#1b1b20; font-weight:500 }
button:hover { background:#25252e; border-color:#686a83 }
button:focus-visible { outline:2px solid #97a2ff; outline-offset:3px }
svg { width:19px; height:19px; fill:none; stroke:currentColor; stroke-width:1.8; stroke-linecap:round; stroke-linejoin:round; flex:none }
.hero { position:relative; height:136px; overflow:hidden; border-bottom:1px solid #303036; background:radial-gradient(ellipse at 82% 68%,#3841846b,transparent 55%),linear-gradient(116deg,#181920 8%,#1d2034 100%) }
.hero::before { content:""; position:absolute; inset:0; background:repeating-radial-gradient(circle at calc(100% - 115px) 53%,transparent 0 26px,#b5baff15 27px,transparent 28px 42px) }
.art { position:absolute; width:136px; height:112px; right:45px; top:13px }
h2 { position:absolute; top:37px; left:var(--pad); margin:0; font-size:23px; letter-spacing:-.65px }
.sub { position:absolute; top:76px; left:var(--pad); color:#c1c5da; font-size:13px }
.close { position:absolute; right:16px; top:15px; width:33px; min-height:33px; padding:0; color:#dcdce4; background:#15152570; border-color:#ffffff24 }
.paper { margin:var(--pad) var(--pad) 20px; min-height:148px; background:#1b1c26; border:1px solid #36394f; border-radius:12px; padding:15px var(--in) 10px }
label { display:block; font-size:13px; color:#bfc4dc; font-weight:550; line-height:19px; margin:0 0 7px }
.filename-row { display:flex; align-items:center; gap:10px; height:44px; padding:0 13px; background:#10111a; border-radius:8px; box-shadow:inset 0 0 0 1px #4b506f; color:#afbaff }
.filename-row:focus-within { box-shadow:inset 0 0 0 1px #909cff,0 0 0 3px #6574ff22 }
.filename-row svg { width:18px }
.filename-row input { min-width:0; flex:1; outline:0; border:0; background:transparent; padding:0; color:#f4f5ff; font-size:16px; font-weight:550; text-overflow:ellipsis }
.filename-row span { font-size:14px; font-weight:600; padding-left:13px; border-left:1px solid #424660; color:#bac4ff }
.hint { margin-top:13px; display:flex; gap:8px; font-size:13px; color:#b1b5c9 }
.hint svg { width:16px; height:16px; color:#a7afd1; margin-top:2px }
footer { display:grid; grid-template-columns:calc(var(--bt) - 10px) 1fr; gap:10px; margin:0 var(--pad); padding-bottom:21px }
.download { background:#3545e8; border-color:#5766fa; color:white; font-weight:600; padding:0 }
.download:hover { background:#4252f1; border-color:#828aff }
@media(max-width:550px) {
  form { --pad:14px; --in:13px; --bt:102px }
  h2 { font-size:20px }
  .art { width:99px; right:33px; top:27px }
  .sub { width:163px; top:70px }
  .paper { min-height:162px }
  .hint { font-size:12px }
  .filename-row { gap:6px; padding-inline:10px }
  .filename-row input { font-size:15px }
  .filename-row span { padding-left:8px }
}
@media(max-width:365px) {
  form { --bt:91px; --in:10px }
  .sub { width:147px }
  .paper { min-height:174px }
  .art { width:75px; right:17px }
  .filename-row svg { display:none }
  .download { font-size:14px }
}
</style>
