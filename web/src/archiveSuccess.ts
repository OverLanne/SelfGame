// All coordinates are relative to the ticket, including the last step above it.
function center(element: Element, origin: DOMRect) {
  const box = element.getBoundingClientRect()
  return { x: box.left + box.width / 2 - origin.left, y: box.top + box.height / 2 - origin.top }
}

function effectGroup(onResize?: () => void) {
  const nodes: HTMLElement[] = []
  const animations: Animation[] = []
  function add(parent: Element, name: string, element: HTMLElement = document.createElement('div')) {
    element.classList.add(name)
    element.inert = true
    element.setAttribute('aria-hidden', 'true')
    parent.append(element)
    nodes.push(element)
    return element
  }
  function play(element: Element, frames: Keyframe[], duration: number, delay = 0, easing = 'ease-in-out') {
    const animation = element.animate(frames, { duration, delay, easing, fill: 'both' })
    animations.push(animation)
    return animation
  }
  function stop() {
    animations.splice(0).forEach(a => a.cancel())
    nodes.splice(0).forEach(n => n.remove())
    window.removeEventListener('resize', resize)
  }
  function resize() {
    stop()
    onResize?.()
  }
  window.addEventListener('resize', resize)
  return { add, play, stop }
}

export function revealSuccess(panel: HTMLElement, previous?: HTMLElement) {
  const ticket = panel.querySelector<HTMLElement>('.archive-ticket')!
  const box = ticket.getBoundingClientRect()
  const check = ticket.querySelector('.archive-stub svg')!
  const target = center(check, box)
  const step = panel.querySelector('li:last-child span')!
  const { add, play, stop } = effectGroup()
  const layer = add(ticket.parentElement!, 'success-effects')
  const fade = [{ opacity: 0 }, { opacity: 1 }]
  const bounce = [{ scale: '1' }, { scale: '1.25', offset: .44 }, { scale: '1' }]
  play(step, bounce, 320, previous ? 190 : 460)

  if (previous) {
    // Freeze the pre-completion face behind the circular reveal.
    const back = add(ticket.parentElement!, 'previous-ticket', previous)
    back.classList.remove('archive-ticket')
    play(back.querySelector('.archive-stub > :first-child')!, [{ opacity: 1 }, { opacity: 0 }], 100, 700)
    play(back.querySelector('.reading')!, [{ opacity: 1 }, { opacity: 0 }], 150, 825)
    const bar = ticket.querySelector('.track')!.getBoundingClientRect()
    const start = { x: bar.right - box.left - 4, y: bar.top - box.top + bar.height / 2 }
    const via = center(step, box)
    const flight = Array.from({ length: 51 }, (_, index) => {
      const first = index <= 20
      const t = first ? index / 20 : (index - 20) / 30
      const p = t * t * (3 - 2 * t)
      const a = first ? start : via
      const b = first ? via : target
      const x = a.x + (b.x - a.x) * p + (first ? 24 * Math.sin(Math.PI * t) : 0)
      const y = a.y + (b.y - a.y) * p - (first ? 0 : 26 * Math.sin(Math.PI * t))
      return { transform: `translate(${x}px,${y}px) scale(${index === 50 ? 0 : 1})` }
    })
    for (let j = 0; j < 10; j++) {
      const dot = add(layer, 'relay-dot')
      dot.style.opacity = String(1 - j / 10)
      dot.style.width = dot.style.height = (11 - j * .55) + 'px'
      play(dot, flight, 800, j * 8, 'linear')
    }
    const radius = Math.hypot(box.width - target.x, Math.max(target.y, box.height - target.y))
    const circle = (r: number) => `circle(${r}px at ${target.x}px ${target.y}px)`
    const mask = add(layer, 'wave-mask')
    const wave = add(mask, 'wave-edge')
    Object.assign(wave.style, { left: target.x - radius + 'px', top: target.y - radius + 'px',
      width: radius * 2 + 'px', height: radius * 2 + 'px' })
    play(wave, [{ scale: '0', opacity: 1 }, { scale: '1', opacity: 0 }], 680, 800)
    play(ticket, [{ clipPath: circle(0) }, { clipPath: circle(radius + 2) }], 680, 800)
      .finished.then(stop, stop)
  } else {
    const shade = add(layer, 'seal-shade')
    play(shade, [{ opacity: 0 }, { opacity: .72, offset: .21 }, { opacity: .72, offset: .58 },
      { opacity: 0 }], 860)
    const disk = add(layer, 'seal-rim')
    const stroke = check.querySelector('path')!
    const length = stroke.getTotalLength()
    play(stroke, [{ strokeDasharray: String(length), strokeDashoffset: String(length) },
      { strokeDasharray: String(length), strokeDashoffset: '0' }], 260, 100)
    for (let j = 0; j < 12; j++) {
      const spark = add(layer, 'relay-dot')
      Object.assign(spark.style, { left: '50%', top: '50%', width: '5px', height: '5px' })
      const angle = j * Math.PI / 6
      play(spark, [{ transform: `rotate(${angle}rad) translateX(37px)`, opacity: 0 },
        { opacity: 1, offset: .24 }, { transform: `rotate(${angle}rad) translateX(73px) scale(.15)`, opacity: 0 }], 310, 154)
    }
    const dx = box.width / 2 - target.x
    const dy = box.height / 2 - target.y
    Object.assign(disk.style, { left: target.x - 38 + 'px', top: target.y - 38 + 'px' })
    const path = (x: number, y: number, scale: number) => `translate(${x}px,${y}px) scale(${scale})`
    const frames = [
      { transform: path(dx, dy, 1.45), opacity: 0 },
      { transform: path(dx, dy, .95), opacity: 1, offset: .22 },
      { transform: path(dx, dy, 1), offset: .43 },
      { transform: path(dx * .48, dy * .5 - 38, .76), offset: .68 },
      { transform: path(0, 0, .5), offset: 1 },
    ]
    play(disk, frames, 900)
    // Move the real check to its permanent position, fading only its surround.
    play(check, frames.map((frame, index) => ({ ...frame, transform: frame.transform + ' scale(2)',
      opacity: index === 0 ? 0 : 1 })), 900)
    play(ticket.querySelector('.archive-stub b')!, fade, 250, 560)
    const rim = play(disk, [{ opacity: 1 }, { opacity: 0 }], 250, 900, 'ease-out')
    rim.effect?.updateTiming({ fill: 'forwards' })
    rim.finished.then(stop, stop)
  }
  return stop
}

export function popSuccess(circle: HTMLElement, done: () => void) {
  // Rotation can interrupt the burst. Finish closing instead of stranding the circle.
  const { add, play, stop } = effectGroup(done)
  const box = circle.getBoundingClientRect()
  for (let j = 0; j < 12; j++) {
    const dot = add(circle.parentElement!, 'burst-dot')
    dot.style.left = box.left + box.width / 2 + 'px'
    dot.style.top = box.top + box.height / 2 + 'px'
    const angle = j * Math.PI / 6
    play(dot, [{ transform: `rotate(${angle}rad) translateX(26px)`, opacity: 0 },
      { opacity: 1, offset: .2 }, { transform: `rotate(${angle}rad) translateX(54px) scale(.2)`, opacity: 0 }], 360, 210, 'ease-out')
  }
  play(circle, [{ scale: '1' }, { scale: '.87', offset: .23 }, { scale: '1.16', offset: .4 },
    { scale: '1.24', opacity: 0, offset: .56 }, { opacity: 0 }], 580)
    .finished.then(() => { stop(); done() }, stop)
  return stop
}
