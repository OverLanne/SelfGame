<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import UiIcon from './UiIcon.vue'
import type { ArchiveJob } from './archiveTransfer'

const props = defineProps<{ job: ArchiveJob; retryable: boolean }>()
const minimized = defineModel<boolean>('minimized', { required: true })
const emit = defineEmits<{ close: []; cancel: []; retry: [] }>()
const dialog = ref<HTMLDialogElement>()
const panel = ref<HTMLElement>()
const stub = ref<HTMLElement>()
const bubble = ref<HTMLButtonElement>()
const hideButton = ref<HTMLButtonElement>()
const confirming = ref(false)
const moving = ref(false)
const notifying = ref(false)
let toastTimer: number | undefined
const exporting = computed(() => props.job.kind === 'export')
const running = computed(() => props.job.state === 'running')
const failed = computed(() => props.job.state === 'error')
const finished = computed(() => ['done', 'download'].includes(props.job.state))
const locked = computed(() => exporting.value && props.job.stage === 0 && running.value)
// Once the complete stream is closing, cancelling cannot reliably undo the disk write.
const closingFile = computed(() => running.value && exporting.value && props.job.stage === 2 &&
  props.job.total > 0 && props.job.bytes === props.job.total)
const title = computed(() => exporting.value ? 'Сохранение архива' : 'Открытие архива')
const steps = computed(() => exporting.value
  ? ['Сохранение правок', 'Сборка архива', props.job.state === 'download' ? 'Скачивание' : 'Запись файла']
  : ['Загрузка ZIP', 'Проверка файлов', 'Импорт пака'])
const percent = computed(() => {
  const job = props.job
  if (job.state === 'done') return 100
  if (job.state !== 'running' || !job.total || job.stage !== (exporting.value ? 2 : 0)) return null
  return Math.min(99, Math.floor(100 * job.bytes / job.total))
})
const format = new Intl.NumberFormat('ru-RU', { maximumFractionDigits: 1 })
const size = computed(() => {
  const { total, bytes } = props.job
  if (!total) return ''
  const unit = total >= 1048576 ? 1048576 : total >= 1024 ? 1024 : 1
  const label = unit === 1048576 ? 'МБ' : unit === 1024 ? 'КБ' : 'Б'
  const read = percent.value !== null && running.value ? format.format(bytes / unit) + ' из ' : ''
  return read + format.format(total / unit) + ' ' + label
})
const status = computed(() => {
  const { stage, state } = props.job
  if (state === 'error') return exporting.value ? 'Не удалось сохранить архив' : 'Не удалось открыть архив'
  if (state === 'cancelled') return exporting.value ? 'Сохранение отменено' : 'Открытие отменено'
  if (state === 'download') return 'Скачивание передано браузеру'
  if (state === 'done') return exporting.value ? 'Архив сохранён' : 'Пак добавлен в библиотеку'
  if (closingFile.value) return 'Завершаем запись'
  return (exporting.value ? ['Сохраняем правки', 'Собираем ZIP с вложениями', 'Записываем файл']
    : ['Загружаем архив', 'Проверяем содержимое ZIP', 'Добавляем пак'])[stage]
})
const notice = computed(() => running.value
  ? exporting.value ? 'Сохраняем архив в фоне' : 'Открываем архив в фоне'
  : status.value)
const caption = computed(() => failed.value ? props.job.error : running.value
  ? 'Можно продолжать работу в конструкторе' : props.job.name)

function notify() {
  clearTimeout(toastTimer)
  notifying.value = true
  toastTimer = window.setTimeout(() => {
    notifying.value = false
    if (props.job.state === 'cancelled') emit('close')
  }, running.value ? 3600 : 6000)
}
function dismiss() {
  if (moving.value || locked.value) return
  if (confirming.value) confirming.value = false
  else if (running.value || failed.value) minimized.value = true
  else emit('close')
}
watch(closingFile, closing => { if (closing) confirming.value = false })
watch(() => props.job.state, () => {
  confirming.value = false
  if (minimized.value && !moving.value) notify()
})

let animations: Animation[] = []
let disposed = false
async function transition(hide: boolean) {
  const modal = dialog.value!
  const card = panel.value!
  const tab = stub.value!
  const circle = bubble.value!
  notifying.value = false
  clearTimeout(toastTimer)
  if (!modal.open) modal.showModal()
  const reduce = matchMedia('(prefers-reduced-motion: reduce)').matches
  if (!reduce && props.job.state !== 'cancelled') {
    moving.value = true
    const from = tab.getBoundingClientRect()
    const to = circle.getBoundingClientRect()
    const dx = to.left + to.width / 2 - from.left - from.width / 2
    const dy = to.top + to.height / 2 - from.top - from.height / 2
    // Animate a fixed copy so the ticket layout and text stay still during the tear.
    const ghost = tab.cloneNode(true) as HTMLElement
    ghost.setAttribute('aria-hidden', 'true')
    Object.assign(ghost.style, {
      position: 'fixed', left: from.left + 'px', top: from.top + 'px',
      width: from.width + 'px', height: from.height + 'px', border: '1px solid #525973',
      overflow: 'hidden', pointerEvents: 'none',
    })
    modal.append(ghost)
    tab.style.visibility = 'hidden'
    const timing: KeyframeAnimationOptions = { duration: 680, fill: 'both', direction: hide ? 'normal' : 'reverse' }
    const keyframes = Array.from({ length: 31 }, (_, i) => {
      const t = i / 30
      const ease = (n: number) => { const a = Math.max(0, Math.min(1, n)); return a * a * (3 - 2 * a) }
      const a = ease((t - .12) / .76)
      const lift = Math.sin(Math.PI * ease((t - .04) / .36))
      const arc = Math.sin(Math.PI * a)
      const x = dx * a - 25 * lift
      const y = dy * a - Math.min(60, from.top / 2) * arc
      const angle = -10 * Math.sin(Math.PI * ease(t / .36)) + 6 * arc
      return {
        transform: 'translate(' + x + 'px,' + y + 'px) rotate(' + angle + 'deg) scale(' + (1 - .54 * a) + ')',
        borderRadius: (12 + 64 * a) + 'px', opacity: 1 - ease((t - .72) / .2),
      }
    })
    animations = [
      ghost.animate(keyframes, timing),
      card.animate([{ opacity: 1, transform: 'none' }, { opacity: 0, transform: 'translateY(-15px) scale(.94)', offset: .36 }, { opacity: 0 }], timing),
      modal.animate([{ backgroundColor: '#08080bc0', backdropFilter: 'blur(5px)' }, { backgroundColor: 'transparent', backdropFilter: 'blur(0px)', offset: .8 }, { backgroundColor: 'transparent', backdropFilter: 'blur(0px)' }], timing),
      circle.animate([{ opacity: 0 }, { opacity: 0, transform: 'scale(.8)', offset: .72 }, { opacity: 1, transform: 'scale(1)' }], timing),
    ]
    await Promise.allSettled(animations.map(animation => animation.finished))
    ghost.remove()
    tab.style.visibility = ''
    animations.forEach(animation => animation.cancel())
    animations = []
    moving.value = false
  }
  if (disposed) return
  if (hide) {
    modal.close()
    notify()
    await nextTick()
    if (!disposed && props.job.state !== 'cancelled') circle.focus({ preventScroll: true })
  } else hideButton.value?.focus({ preventScroll: true })
}
watch(minimized, hide => {
  if (!moving.value) void transition(hide)
})
onMounted(() => {
  if (minimized.value) notify()
  else dialog.value?.showModal()
})
onBeforeUnmount(() => {
  disposed = true
  clearTimeout(toastTimer)
  animations.forEach(animation => animation.cancel())
  dialog.value?.close()
})
</script>

<template>
  <Teleport to="body">
    <div class="archive-layer" :class="{ finished, failed }">
      <button ref="bubble" type="button" class="archive-circle" :class="{ visible: minimized && !moving && job.state !== 'cancelled' }"
        :disabled="!minimized || moving" :aria-label="title + ' · ' + (percent === null ? status : percent + '%')" :title="job.name"
        @click="minimized = false">
        <svg viewBox="0 0 54 54" class="meter" :class="{ spinning: running && percent === null }" aria-hidden="true">
          <circle cx="27" cy="27" r="24"/><circle cx="27" cy="27" r="24" pathLength="100" :stroke-dasharray="(percent ?? (running ? 25 : 100)) + ' 100'"/>
        </svg>
        <UiIcon v-if="finished || failed" :name="failed ? 'alert' : 'check'"/>
        <span v-else>{{ percent === null ? 'ZIP' : percent + '%' }}</span>
      </button>
      <aside v-if="notifying" class="archive-toast" role="status">
        <UiIcon :name="failed ? 'alert' : finished ? 'check' : 'archive'"/>
        <div><b>{{ notice }}</b><small>{{ caption }}</small></div>
        <button aria-label="Закрыть уведомление" @click="notifying = false"><UiIcon name="close"/></button>
      </aside>
      <dialog ref="dialog" class="archive-modal" :aria-label="title" @cancel.prevent="dismiss"
        @click.self="dismiss">
        <div ref="panel" class="archive-panel">
          <header><h2>{{ title }}</h2>
            <button v-if="running || failed" ref="hideButton" type="button" :disabled="locked || moving || confirming" @click="dismiss"><UiIcon name="minimize"/>Скрыть</button>
            <button v-else aria-label="Закрыть" @click="dismiss"><UiIcon name="close"/></button>
          </header>
          <section>
            <ol>
              <li v-for="(step, i) in steps" :key="i" :class="{ passed: finished || i < job.stage, current: !finished && i === job.stage }">
                <span><UiIcon v-if="finished || i < job.stage" name="check"/><template v-else>{{ i + 1 }}</template></span>{{ step }}
              </li>
            </ol>
            <div class="archive-ticket">
              <div ref="stub" class="archive-stub">
                <i v-if="running && percent === null" class="spinner spinning"/>
                <UiIcon v-else :name="failed ? 'alert' : finished ? 'check' : 'archive'"/>
                <b>{{ percent === null ? 'ZIP' : percent + '%' }}</b>
              </div>
              <div class="archive-details">
                <strong :title="job.name">{{ job.name }}</strong>
                <small>{{ job.summary || 'Архив пака' }}</small>
                <div class="reading"><span role="status">{{ status }}</span><small v-if="running && size">{{ size }}</small></div>
                <div v-if="!failed" class="track" role="progressbar" :aria-label="status" :aria-valuenow="percent ?? undefined">
                  <i :class="{ waiting: running && percent === null }" :style="{ width: finished ? '100%' : percent === null ? '36%' : percent + '%' }"/>
                </div>
              </div>
            </div>
            <p v-if="failed" role="alert">{{ job.error }}</p>
          </section>
          <footer v-if="confirming">
            <b>{{ exporting ? 'Отменить сохранение?' : 'Отменить открытие?' }}</b>
            <button @click="confirming = false">Продолжить</button>
            <button class="danger" @click="emit('cancel')">Да, отменить</button>
          </footer>
          <footer v-else>
            <small>{{ finished ? (job.state === 'download' ? 'Проверьте загрузки браузера' : 'Готово' + (size ? ' · ' + size : '')) : 'Этап ' + (job.stage + 1) + ' из 3' }}</small>
            <button v-if="running" :disabled="moving || locked || closingFile" @click="confirming = true">Отменить</button>
            <template v-else>
              <button :class="{ primary: finished }" @click="emit('close')">{{ finished ? 'Готово' : 'Закрыть' }}</button>
              <button v-if="failed && retryable" class="primary" @click="emit('retry')">Повторить</button>
            </template>
          </footer>
        </div>
      </dialog>
    </div>
  </Teleport>
</template>

<style scoped>
.archive-layer { --ink:#b9c2ff; --fill:#596aff; --paper:#22263d; --line:#525973; --dock:max(66px,calc(56px + env(safe-area-inset-bottom))) }
.finished { --ink:#a1e2be; --fill:#80d9a9; --paper:#1d342d; --line:#43715f }
.failed { --ink:#ffc0c6; --fill:#f28b98; --paper:#40232a; --line:#74434c }
.archive-modal { position:fixed; inset:0; margin:0; width:100%; height:100%; max-width:none; max-height:none; background:#08080bc0; backdrop-filter:blur(5px); border:none; padding:12px; color:#f1f1f4 }
.archive-modal[open] { display:grid; place-items:center }
.archive-modal::backdrop { background:transparent }
.archive-panel { width:min(568px,100%); min-width:0; max-height:calc(100dvh - 24px); overflow:auto; background:#161619; border:1px solid #34343e; border-radius:16px; box-shadow:0 24px 65px #0009 }
header,footer,.reading,.archive-toast,header button { display:flex; align-items:center; gap:10px }
header,footer { padding:14px 20px; justify-content:space-between; flex-wrap:wrap }
h2 { font-size:17px; letter-spacing:-.35px; margin:0 }
header button,.archive-toast button { font-size:13px; padding:7px 11px; min-height:34px; gap:6px }
footer { border-top:1px solid #303036; justify-content:flex-end }
footer>:first-child { margin-right:auto }
footer button { margin:0; font-size:14px }
section { padding:23px 21px 20px }
ol { display:flex; gap:6px; margin:0 0 24px; padding:0 }
li { position:relative; display:grid; flex:1; gap:9px; justify-items:center; align-content:start; text-align:center; color:#999aa8; font-size:13px }
li span { display:grid; place-items:center; width:28px; height:28px; background:#2a2a31; font-weight:600; border-radius:50% }
li:not(:last-child)::after { content:""; position:absolute; left:calc(50% + 21px); width:calc(100% - 36px); top:14px; height:1px; background:#3b3b46 }
li.passed::after { background:#42725a }
.passed { color:#a1dbbc }
.passed span { background:#223f33 }
.current { font-weight:650; color:white }
.current span { background:var(--accent) }
.failed .current span { background:var(--paper); color:var(--ink) }
.archive-ticket { display:flex; border-radius:12px; overflow:hidden; background:#1b1c26; border:1px solid #36394f }
.archive-stub { display:grid; align-content:center; justify-items:center; width:112px; flex:none; position:relative; background:var(--paper); color:var(--ink); border-right:1px dashed var(--line); gap:6px; font-size:26px; letter-spacing:-.7px }
.archive-stub .ui-icon { width:24px; height:24px }
.archive-stub::before,.archive-stub::after { content:""; position:absolute; right:-8px; top:-8px; background:#161619; border:1px solid #36394f; width:14px; height:14px; border-radius:50% }
.archive-stub::after { top:auto; bottom:-8px }
.archive-details { padding:18px 20px; flex:1; min-width:0 }
.archive-details strong,.archive-details>small { display:block; overflow:hidden; text-overflow:ellipsis; white-space:nowrap }
.archive-details strong { font-size:17px }
small { color:#adaeb9; font-size:13px }
.reading { margin:20px 0 10px; font-size:13px; justify-content:space-between; flex-wrap:wrap; gap:5px }
.reading span::before { content:""; display:inline-block; width:7px; height:7px; border-radius:50%; margin:0 7px 1px 0; background:var(--ink) }
.track { height:7px; background:#30303a; border-radius:6px; overflow:hidden }
.track i { display:block; background:var(--fill); height:100%; border-radius:6px; transition:width .12s linear }
.waiting { animation:travel 1.5s ease-in-out infinite alternate }
.spinner { width:25px; height:25px; border-radius:50%; border:2px solid #484e75; border-top-color:var(--ink); border-right-color:var(--ink) }
.spinning { animation:spin 1.1s linear infinite }
@keyframes travel { to { transform:translateX(178%) } }
@keyframes spin { to { rotate:360deg } }
p { margin-top:12px; color:var(--ink); font-size:14px }
.archive-circle,.archive-toast { position:fixed; bottom:var(--dock); box-shadow:0 6px 30px #0009; z-index:80 }
.archive-circle { right:22px; width:62px; height:62px; padding:0; color:#f1f2ff; background:var(--paper); border:1px solid var(--line); border-radius:50%; display:grid; place-items:center; opacity:0; pointer-events:none; font-size:15px; font-weight:710; letter-spacing:-.35px; font-variant-numeric:tabular-nums }
.archive-circle.visible { opacity:1; pointer-events:auto }
.archive-circle .ui-icon { color:var(--ink); width:23px; height:23px }
.meter { width:54px; height:54px; position:absolute; transform:rotate(-90deg); fill:none; stroke-width:3.5; stroke:#ffffff20 }
.meter circle+circle { stroke:var(--ink); stroke-linecap:round }
.archive-toast { left:50%; transform:translateX(-50%); width:max-content; max-width:min(440px,calc(100vw - 200px)); background:#1b1c26; border:1px solid #3f4258; border-radius:12px; padding:11px 14px; font-size:14px; animation:appear .2s ease-out }
.archive-toast>svg { width:23px; height:23px; color:var(--ink) }
.archive-toast div { min-width:0 }
.archive-toast small { display:block; overflow-wrap:anywhere }
.archive-toast button { display:grid; place-items:center; padding:4px; border:none; background:none; color:#b7b8c6 }
@keyframes appear { from { opacity:0; translate:0 12px } }
@media(max-width:620px){
  header,footer { padding:13px }
  section { padding:16px 10px }
  .archive-details { padding:14px 10px }
  .archive-details strong,h2 { font-size:14px }
  .archive-stub { width:72px; font-size:19px }
  li { font-size:11px; overflow-wrap:anywhere; min-width:0 }
  .reading { margin-top:12px }
  .archive-toast { left:12px; transform:none; max-width:calc(100vw - 98px); padding:10px; gap:6px }
  .archive-toast>svg { display:none }
  .archive-circle { right:12px }
}
@media(prefers-reduced-motion:reduce){
  .waiting,.spinning,.archive-toast { animation:none }
  .track i { transition:none }
}
</style>
