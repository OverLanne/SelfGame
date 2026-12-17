// Only the cover is copied. The incoming ticket always shows the actual transfer,
// including jobs that finish before the folder lands.
export function flyFolder(form: HTMLFormElement, panel: HTMLElement, stub: HTMLElement) {
  if (matchMedia('(prefers-reduced-motion: reduce)').matches || !panel.animate) return
  const modal = panel.closest('dialog')!
  const ticket = stub.parentElement!
  const from = form.getBoundingClientRect()
  const art = form.querySelector('img')!.getBoundingClientRect()
  const to = stub.getBoundingClientRect()
  const field = form.querySelector('input')!.getBoundingClientRect()
  const name = ticket.querySelector('strong')!
  const dest = name.getBoundingClientRect()
  const card = panel.getBoundingClientRect()
  if (from.top < 0 || from.bottom > innerHeight || panel.scrollHeight > panel.clientHeight) return

  const copy = form.cloneNode(true) as HTMLFormElement
  copy.inert = true
  copy.setAttribute('aria-hidden', 'true')
  copy.querySelectorAll('[id]').forEach(el => el.removeAttribute('id'))
  Object.assign(copy.style, {
    position: 'fixed', left: from.x + 'px', top: from.y + 'px', width: from.width + 'px',
    pointerEvents: 'none', borderRadius: '15px', overflow: 'hidden',
  })
  const folder = copy.querySelector('img')!
  folder.style.left = art.x - from.x + 'px'
  folder.style.top = art.y - from.y + 'px'
  copy.append(folder)
  modal.append(copy)

  const animations: Animation[] = []
  function play(el: Element, frames: Keyframe[], delay: number, duration: number) {
    animations.push(el.animate(frames, { delay, duration, fill: 'both', easing: 'ease-in-out' }))
  }
  const appear = [{ opacity: 0 }, { opacity: 1 }]
  play(panel, [{ height: from.height + 2 + 'px', overflow: 'hidden' },
    { height: card.height + 'px', overflow: 'hidden' }], 90, 575)
  play(copy.querySelector('.hero')!, [{ opacity: 1 }, { opacity: 0, transform: 'translateY(-24px)' }], 27, 195)
  play(copy.querySelector('footer')!, [{ opacity: 1 }, { opacity: 0 }], 27, 195)
  play(copy.querySelector('input')!, [{ opacity: 1 }, { opacity: 0 }], 86, 52)
  play(copy.querySelector('.paper')!, [{ opacity: 1 }, { opacity: 0 }], 62, 200)
  play(panel.querySelector('header')!, appear, 164, 171)
  play(panel.querySelector('footer')!, appear, 285, 225)
  panel.querySelectorAll('li').forEach((item, i) => {
    play(item, [{ opacity: 0, transform: 'translateY(-12px)' }, { opacity: 1, transform: 'none' }], 633 + i * 77, 280)
  })
  play(ticket, appear, 80, 135)
  // Make room for the stub without reflowing the text during the flight.
  const full = 'inset(0 0 0 0 round 12px)'
  play(ticket, [{ clipPath: full },
    { clipPath: `inset(0 0 0 ${to.width}px round 12px)`, offset: .7 }, { clipPath: full }], 163, 666)
  play(name, appear, 130, 55)
  play(stub, [{ opacity: 0, transform: 'scale(.45)' }, { opacity: 1, transform: 'none' }], 550, 279)
  for (const badge of Array.from(stub.children)) play(badge, appear, 714, 181)
  play(name, [{ transform: `translate(${field.x - dest.x}px,${field.y - dest.y + (field.height - dest.height) / 2}px)` },
    { transform: 'none' }], 128, 507)
  ticket.querySelectorAll('.archive-details > :not(strong)').forEach(el => play(el, appear, 520, 340))

  // Independently ease both axes so the folder clears the title before descending.
  const dx = to.x + to.width / 2 - art.x - art.width / 2
  const dy = to.y + to.height / 2 - art.y - art.height / 2
  const path = Array.from({ length: 51 }, (_, i) => {
    function ease(start: number, end: number) {
      const t = Math.max(0, Math.min(1, (i * 16 - start) / (end - start)))
      return t * t * (3 - 2 * t)
    }
    const turn = ease(38, 704)
    const arc = Math.sin(Math.PI * turn)
    const x = dx * ease(76, 598)
    const y = dy * ease(37, 763) - 18 * arc
    const scale = 1 - .42 * arc - .54 * ease(550, 829)
    return {
      transform: `translate(${x}px,${y}px) rotate(${-19 * arc + 8 * turn}deg) scale(${scale})`,
      opacity: 1 - ease(540, 759),
    }
  })
  animations.push(folder.animate(path, { duration: 800, fill: 'both' }))

  function stop() {
    window.removeEventListener('resize', stop)
    copy.remove()
    animations.forEach(animation => animation.cancel())
    animations.length = 0
  }
  window.addEventListener('resize', stop)
  void Promise.allSettled(animations.map(animation => animation.finished)).then(stop)
  return stop
}
