import { nextTick, ref, watch } from 'vue'
import type { GameView } from './api'

// Short reading rounds still need a visible clock before signals open.
export function readTiming(seconds:number) {
  const factor = Math.min(1,seconds/3)
  return { '--read-delay':1450*factor+'ms', '--read-duration':1104*factor+'ms' }
}

function scene(game: GameView) {
  if (game.paused || game.round == null) return ''
  if (game.phase === 'field') return 'field'
  if (game.specialIntro) return 'intro'
  if (game.event) return 'event'
  if (game.question) return game.publicAnswer ? 'solution' : 'prompt'
  return game.phase === 'preparing' ? 'prepare' : ''
}

const rows = () => Array.from(document.querySelectorAll<HTMLElement>('main .game-row, main .warmup-deck')).filter(el=>el.offsetWidth > 0)
const face = () => document.querySelector<HTMLElement>(
  'main .deck-paper, main .interlude, main .match, main .special-event, main .player-event-card')
const clamp = (x: number) => Math.min(1, Math.max(0, x))
const ease = (x: number) => clamp(x) ** 2 * (3 - 2 * clamp(x))
const mix = (a: number, b: number, t: number) => a + (b - a) * t
const pulse = (x: number) => Math.sin(Math.PI * clamp(x))
const box = (el: Element) => el.getBoundingClientRect()

// Freeze the rendered face before Vue replaces it. The shadow tree is inert,
// has no event handlers and never includes the private answer or media player.
const paint = [
  'display','position','inset','z-index','isolation','box-sizing','width','height','margin','padding',
  'background','border','border-radius','box-shadow','overflow','opacity','color','font','line-height',
  'letter-spacing','text-align','text-wrap','white-space','overflow-wrap','font-weight','list-style',
  'align-items','align-self','align-content','justify-items','justify-self','justify-content',
  'gap','grid-area','grid-template-columns','grid-template-rows','flex','flex-direction','flex-wrap',
  'transform','transform-origin','mask-image','fill','stroke','stroke-width','stroke-dasharray',
]
function snapshot(el: HTMLElement, column?: number | 'returning') {
  const tile = document.createElement('div')
  const root = tile.attachShadow({mode:'closed'})
  const copy = el.cloneNode(true) as HTMLElement
  const source = [el,...Array.from(el.querySelectorAll('*'))]
  const nodes = [copy,...Array.from(copy.querySelectorAll('*'))]
  const rules: string[] = []
  nodes.forEach((node,i) => {
    if (!(node instanceof HTMLElement || node instanceof SVGElement)) return
    const style = getComputedStyle(source[i]!)
    for (const key of paint) node.style.setProperty(key, style.getPropertyValue(key))
    if (node.matches('.glyph,.event-mark')) {
      node.id = 'ink'+i
      for (const pseudo of ['::before','::after']) {
        const s = getComputedStyle(source[i]!,pseudo)
        if (s.content === 'none') continue
        rules.push('#'+node.id+pseudo+'{content:"";'+paint.map(k=>k+':'+s.getPropertyValue(k)).join(';')+'}')
      }
    }
  })
  if (el.matches('.game-row')) Object.assign(copy.style,{background:'none',borderColor:'transparent',boxShadow:'none'})
  // The old board still marks the previous question during the next selection.
  // Only on the return flight does .just-played identify the current card.
  let marked: HTMLElement | null | undefined
  if (column === 'returning') marked = copy.querySelector<HTMLElement>('.spent.just-played')
  else if (column != null) marked = el.matches('.warmup-deck')
    ? copy.querySelector<HTMLElement>(`button[data-column="${column}"]`)
    : copy.querySelectorAll('button')[column]
  if (marked) {
    marked.textContent=marked.textContent
    Object.assign(marked.style,{background:'#414fbc',color:'white',borderColor:'#919eff'})
  }
  copy.querySelectorAll('input,textarea,select,video,audio,iframe').forEach(n=>n.remove())
  Object.assign(copy.style,{position:'relative',margin:'0',inset:'auto',transform:'none'})
  const style = document.createElement('style')
  style.textContent = rules.join('')
  root.append(style,copy)
  return tile
}

function boardRow(el: HTMLElement, column?: number | 'returning') {
  return { el, rect:box(el), title:el.querySelector('h3,strong')?.textContent, picture:snapshot(el,column) }
}

export function useDeckMotion(game: () => GameView) {
  // Publish only after the expanded winner panel has folded away.
  const closing = ref(false)
  const reduced = matchMedia('(prefers-reduced-motion: reduce)')
  watch(() => scene(game()), async (to,from,cleanup) => {
    if (!to || !from || document.hidden || reduced.matches) return
    const layer = document.createElement('div')
    layer.className = 'deck-flight'
    layer.inert = true
    layer.setAttribute('aria-hidden','true')
    let cancelled = false
    const animations: Animation[] = []
    let originX = 0, originY = 0
    function alignFlight() {
      // Scroll anchoring can move the document as the board changes height.
      // Follow that offset without remeasuring or interrupting the animation.
      layer.style.translate = (originX - scrollX)+'px '+(originY - scrollY)+'px'
    }
    function releaseFlight() {
      window.removeEventListener('resize', cancel)
      window.removeEventListener('scroll', alignFlight)
      layer.remove()
      layer.replaceChildren()
    }
    function detach() {
      reduced.removeEventListener('change', cancel)
      document.removeEventListener('visibilitychange', cancel)
    }
    function cancel() {
      detach()
      cancelled = true
      closing.value = false
      releaseFlight()
      animations.splice(0).forEach(a=>a.cancel())
    }
    cleanup(cancel)
    reduced.addEventListener('change', cancel)
    document.addEventListener('visibilitychange', cancel)
    if (to === 'solution' && game().verdict?.correct && document.querySelector('.display-deck.right')) {
      closing.value = true
      await new Promise(resolve => setTimeout(resolve,665))
      if (cancelled) return
      closing.value = false
    }
    const panelSelector = 'main .round-columns > :is(.game-board,.host-question,.special-event)'
    const panel = document.querySelector<HTMLElement>(panelSelector)
    const oldPanel = panel && box(panel)
    const previous = face()
    const old = previous && {rect:box(previous), picture:snapshot(previous)}
    const position = game().boardPosition
    const board = from === 'field' ? rows().map((row,index) =>
      boardRow(row, row.matches('.warmup-deck') || index === position?.row ? position?.column : undefined)) : []
    const palette = (el: HTMLElement) => ['--tone','--glow'].forEach(key=>
      layer.style.setProperty(key,getComputedStyle(el).getPropertyValue(key)))
    if (previous) palette(previous)
    await nextTick()
    if (cancelled) return
    const target = face()
    if (target) palette(target)
    const returning = to === 'field'
    const list = returning ? rows().map(row => boardRow(row, 'returning')) : board
    const rect = returning ? old?.rect : target && box(target)
    if (!rect || !rect.width || (!old && !list.length)) return detach()
    const left = Math.min(rect.left,old?.rect.left ?? rect.left,...list.map(r=>r.rect.left))
    const right = Math.max(rect.right,old?.rect.right ?? rect.right,...list.map(r=>r.rect.right))
    const topEdge = Math.min(rect.top,old?.rect.top ?? rect.top,...list.map(r=>r.rect.top))
    const bottom = Math.max(rect.bottom,old?.rect.bottom ?? rect.bottom,...list.map(r=>r.rect.bottom))
    layer.style.clipPath = 'inset('+[topEdge-24,innerWidth-right-14,innerHeight-bottom-16,left-14].map(v=>v+'px').join(' ')+')'
    document.body.append(layer)
    originX = scrollX
    originY = scrollY
    window.addEventListener('resize', cancel)
    window.addEventListener('scroll', alignFlight)
    const sheet = (name: string, depth: number, el: HTMLElement = document.createElement('div')) => {
      el.className = name
      el.style.zIndex = String(depth)
      layer.append(el)
      return el
    }
    // Sample the mock's easing curves once. All moving sheets keep their
    // intrinsic size, so the compositor can run the flight without layout.
    let duration = 0
    function flight(el:HTMLElement, ms:number, draw:(t:number)=>Keyframe, delay=0) {
      const steps = Math.max(2, Math.ceil(ms/32))
      const frames = Array.from({length:steps+1},(_,i)=>draw(i/steps))
      // A delayed outgoing cover must not paint over the fan before handoff.
      if (delay) el.style.opacity='0'
      const animation = el.animate(frames,{duration:ms,delay,fill:delay ? 'forwards' : 'both'})
      duration = Math.max(duration,ms+delay)
      animations.push(animation)
    }
    function size(el:HTMLElement, r:DOMRect) {
      el.style.width=r.width+'px'
      el.style.height=r.height+'px'
    }
    const translate = (x:number,y:number) => 'translate('+x+'px,'+y+'px)'
    const fadeIn = (el:HTMLElement,ms:number,delay:number) => {
      animations.push(el.animate([{opacity:0},{opacity:1}],{duration:ms,delay,fill:'backwards'}))
    }
    // Hybrid 03. Discard from the lower left, split the packet into two
    // directions, then settle the next live face underneath.
    function exchange(out:HTMLElement,start:DOMRect,end:DOMRect,incoming:HTMLElement,ms:number,delay=0) {
      sheet('flight-face '+out.className,24,out)
      out.style.transformOrigin='bottom left'
      const backs=['#292a41','#383958','#202130'].map((color,i)=>{
        const back=sheet('flight-back',22-i)
        back.style.backgroundColor=color
        return back
      })
      const limit = Math.max(end.width,start.width)
      layer.style.setProperty('--unit',limit/100+'px')
      animations.push(incoming.animate([{transform:'scale(.91)',filter:'brightness(.62)'},{transform:'scale(1)',filter:'brightness(1)'}],
        {duration:ms*.68,delay:delay+ms*.32,easing:'ease-in-out',fill:'backwards'}))
      size(out,start)
      flight(out,ms,t=>{
        const discard=ease(t/.66)
        return {
          transform:translate(start.x-1.15*limit*discard,start.y-.23*start.height*discard)+' rotate('+(-15*discard)+'deg)',
          opacity:1-ease((discard-.65)/.35),
        }
      },delay)
      backs.forEach((back,i)=>{
        size(back,end)
        flight(back,ms,t=>{
          const fan=pulse(t), side=i===0?-1:1, release=ease((t-.32-i*.06)/.56)
          const x=(i-1)*15*fan+side*125*release
          const y=-6*fan+side*13*release
          const angle=(i-1)*15*fan+side*14*release
          const move=ease(t*2), scale=1-.24*fan
          const dx=mix(start.x+(start.width-end.width)/2,end.x,move)+limit*x/100
          const dy=mix(start.y+(start.height-end.height)/2,end.y,move)+end.height*y/100
          return {
            transform:translate(dx,dy)+' rotate('+angle+'deg) scale('+scale*mix(start.width/end.width,1,move)+','+scale*mix(start.height/end.height,1,move)+')',
            opacity:ease(t*14)*(1-ease((release-.64)/.36)),
          }
        },delay)
      })
    }

    if (list.length) {
      const fanTime = returning ? 1240 : Math.min(1080,(game().remainingMs ?? 3000)*(to==='intro' ? .39 : .54))
      if (returning) {
        // Bring the whole heading back as the last sheet lands.
        // The floating cards paint above it until the deal is complete.
        const header = document.querySelector<HTMLElement>('main .player-field-head')
        if (header) fadeIn(header,260,fanTime-260)
        document.querySelectorAll<HTMLElement>('main .warmup-heading, main .warmup-field > small')
          .forEach(el=>fadeIn(el,240,890))
        // A short board is centered on desktop. Its status strip
        // may sit directly behind the outgoing card until the last deal.
        const status = document.querySelector<HTMLElement>('.player-board > .player-round-meta')
        if (status && old && box(status).top < old.rect.bottom && box(status).bottom > old.rect.top) {
          fadeIn(status,220,970)
        }
      }
      const spent = document.querySelector<HTMLElement>('main .spent.just-played')
      // Warm-up columns are absolute indices grouped by difficulty.
      const column = position?.column ?? 0
      const warmup = list[0]?.el.matches('.warmup-deck')
      const button = (el: HTMLElement) => warmup
        ? el.querySelector<HTMLButtonElement>(`button[data-column="${column}"]`)
        : el.querySelectorAll('button')[column]
      const chosen = returning ? Math.max(0,list.findIndex(r=>r.el.contains(spent)))
        : warmup ? list.findIndex(r=>button(r.el)) : position?.row ?? 0
      const selected = returning ? spent : list[chosen] && button(list[chosen].el)
      const stake = selected?.textContent?.trim()
      // Keep the surrounding panel under the deck until the last sheet
      // has cleared its original bounds. Grid rows retain their final positions.
      const nextPanel = document.querySelector<HTMLElement>(panelSelector)
      if (oldPanel && nextPanel) {
        const next = box(nextPanel)
        // Keep the display panel large enough for the live scene throughout the deal.
        const size = nextPanel.closest('.display-round') ? 'minHeight' : 'height'
        const before = oldPanel.height+'px', after = next.height+'px'
        const grow = oldPanel.height < next.height
        // Tall boards need room for the rotated last row before it lands.
        // The three short warm-up columns cover more vertical distance.
        const expandEarly = grow && (returning || warmup)
        const frames = expandEarly ? [
          {[size]:before},
          {[size]:mix(oldPanel.height,next.height,.52)+20+'px',offset:.18},
          {[size]:after,offset:.5},{[size]:after},
        ] : [
          {[size]:before},{[size]:before,offset:grow ? 0 : warmup ? .66 : .32},
          {[size]:after,offset:grow ? .62 : 1},{[size]:after},
        ]
        animations.push(nextPanel.animate(frames,{duration:fanTime,easing:expandEarly ? 'linear' : 'ease-in-out'}))
        const title = nextPanel.querySelector('h2')
        if (title && !title.closest('.warmup-heading,.player-field-head')) fadeIn(title,230,returning?520:240)
      } else if (nextPanel && returning) {
        fadeIn(nextPanel,520,340)
      }
      const count = Math.max(1,list.length-1)
      const unit = rect.width/100
      const stackDepth = document.querySelector('.display-round') ? 4*unit : 12
      layer.style.setProperty('--unit',unit+'px')
      list.forEach(({el,rect:r,title,picture},i)=>{
        const front = i===chosen
        const depth = front ? 0 : count-i+Number(i>chosen)
        // Price cells, paper and caption share one lifetime and stacking
        // context. The next scene can never inherit a detached text layer.
        const packet = sheet('flight-packet',list.length-depth)
        const tile = document.createElement('div')
        tile.className='flight-row'
        const cover = document.createElement('div')
        cover.className='flight-cover'
        const caption=document.createElement('div')
        caption.className='flight-caption'
        caption.textContent=title ?? ''
        caption.style.width=rect.width+'px'
        if (front && stake) {
          const price = document.createElement('em')
          price.textContent=stake+' очков'
          caption.append(price)
        }
        // A separate text layer avoids enlarging a rasterised row to compensate
        // for the card's changing aspect ratio.
        picture.className='flight-prices'
        size(picture,r)
        tile.append(cover)
        packet.append(tile,picture)
        if (front) packet.append(caption)
        if (returning) {
          // Keep landed rows above the remaining cards until the deal ends.
          fadeIn(el,70,fanTime-70)
        } else if (to==='intro') {
          // Remove the entire packet on the same frame the opaque lid takes over.
          packet.style.opacity='0'
          animations.push(packet.animate([{opacity:1},{opacity:1}],{duration:fanTime}))
        } else {
          // Clear the backs before dissolving the front into preparation.
          // Fading all sheets together multiplies their opacity.
          flight(packet,fanTime,t=>({opacity:1-ease(front ? (t-.68)/.25 : (t-.52)/.16)}))
        }
        if (front && to==='intro' && target) {
          const lid = cover.cloneNode(true) as HTMLElement
          lid.append(...Array.from(caption.childNodes,node=>node.cloneNode(true)))
          exchange(lid,rect,rect,target,fanTime*680/1080,fanTime)
        }
        size(tile,rect)

        if (front && returning && old) {
          // The solution is printed on the first sheet and moves with it.
          tile.append(old.picture)
          old.picture.className='dealt-solution'
          flight(old.picture,fanTime*.28,t=>({opacity:1-ease(t)}))
        }
        const phase = (t:number) => returning ? 1-ease((t-.42*depth/count)/.58) : ease((t-.136*i/count)/.78)
        const height = (p:number) => returning
          ? mix(r.height,rect.height,ease((p-.36)/.64))
          : mix(r.height,rect.height,p)-3*pulse(p)*unit
        const pose = (t:number) => {
          const p = phase(t)
          const arc = pulse(p), side = returning ? i%2?1:-1 : (i-count/2)*Math.min(1,4/count)
          const lift = (stackDepth*depth/count)
          const w = mix(r.width,rect.width-lift*5,p)-(returning?30:29)*arc*unit
          const h = height(p)
          const x = mix(r.x+r.width/2,rect.x+rect.width/2,p)+side*(returning?12:4)*arc*unit
          const mid = rect.y+rect.height/2-2*unit
          const end = rect.y+rect.height/2-lift
          const y = returning ? mix(r.y+r.height/2,end,p) : mix(mix(r.y+r.height/2,mid,ease(p*2)),end,ease(p*2-1))
          return { x, y, w, h, p, angle:side*5*arc }
        }
        flight(tile,fanTime,t=>{
          const {x,y,w,h,angle}=pose(t)
          return {
            transform:translate(x-rect.width/2,y-rect.height/2)+' rotate('+angle+'deg) scale('+w/rect.width+','+h/rect.height+')',
          }
        })
        flight(picture,fanTime,t=>{
          const {x,y,w,p,angle}=pose(t)
          return {
            opacity:1-ease(p*3.5),
            transform:translate(x-r.width/2,y-r.height/2-p*4*unit)+' rotate('+angle+'deg) scaleX('+w/r.width+')',
          }
        })
        // Tint grows with the sheet, not while the row is still flat.
        flight(cover,fanTime,t=>({opacity:ease((phase(t)-.14)*4)}))
        if (front) flight(caption,fanTime,t=>{
          const { x,y,w,p,angle }=pose(t)
          // Move the topic above the countdown before revealing its digits.
          const lift = !returning && to==='prepare' ? ease((t-.48)/.21) : 0
          const scale=Math.min(w/rect.width,.74+.26*ease(p*2))*(1-.25*lift)
          return {
            transform:translate(x-rect.width/2,y-.36*rect.height*lift)+' translateY(-50%) rotate('+angle+'deg) scale('+scale+')',
            opacity:ease((p-.3)/.18) * (returning
              ? ease((t-.26)/.055)
              : to==='prompt' ? 1-ease((t-.62)/.07) : 1),
          }
        })
      })
      if (returning && old) {
        if (spent) {
          const label=spent.querySelector<HTMLElement>('.spent-price')!
          const path=spent.querySelector('path')!
          const mark=(el:Element,frames:Keyframe[],ms:number,delay:number)=>{
            animations.push(el.animate(frames,{duration:ms,delay:fanTime+delay,fill:'backwards',easing:'ease-in-out'}))
          }
          mark(label,[{opacity:1,transform:'scale(1)'},{opacity:0,transform:'scale(0)'}],230,78)
          mark(path,[{opacity:1,strokeDashoffset:1},{strokeDashoffset:0}],264,308)
          mark(spent,[{transform:'scale(1)'},{transform:'scale(.9)'},{transform:'scale(1.07)'},{transform:'scale(1)'}],550,78)
          mark(spent,[{color:'white',background:'#414fbc',borderColor:'#919eff'},
            {color:'#a3ddc2',background:'#172522',borderColor:'#508069',offset:.31},
            {color:'#a3ddc2',background:'#172522',borderColor:'#508069',offset:.68},
            {color:'#808295',background:'#141419',borderColor:'#31313a'}],980,0)
        }
      } else if (target) {
        const opening = target.closest<HTMLElement>('.deck-card,.deck-opening') ?? target
        if (to==='intro') fadeIn(opening,fanTime*.35,fanTime*.65)
        else fadeIn(opening,fanTime*.19,fanTime*.49)
      }
    } else if (old && target) {
      exchange(old.picture,old.rect,rect,target,Math.min(to==='event' ? (game().phase==='cat' ? 450 : 650) : 725,(game().remainingMs ?? 3000)*.48))
    }
    // Use the mock's back-sheet counter-rotation during the exchange.
    if (!returning && target && (!list.length || to==='intro')) {
      const delay=list.length ? duration*1080/1760 : 0
      target.parentElement?.querySelectorAll<HTMLElement>('.deck-layers i').forEach((back,i)=>{
        animations.push(back.animate([{transform:'none'},
          {transform:'rotate('+((1.5-i)*2.16)+'deg) scale(.85)'},{transform:'none'}],
          {duration:duration-delay,delay,easing:'ease-in-out'}))
      })
    }
    // The mark continues on the actual button after the flight is gone.
    const flights = animations.filter(a=>a.effect instanceof KeyframeEffect && layer.contains(a.effect.target))
    void Promise.allSettled(flights.map(a=>a.finished)).then(releaseFlight)
    // Do not retain finished animations (and the shadow copies they target)
    // until the next scene, which may wait indefinitely for a player.
    void Promise.allSettled(animations.map(a=>a.finished)).then(() => { detach(); animations.length = 0 })
  })
  return closing
}
