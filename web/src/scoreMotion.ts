import type { ObjectDirective } from 'vue'

// Finish within 1.56 s, including a full ten-player table. Ties appear together.
export function resultDelay(rank: number, total: number) {
  return 160 + 810 * (total - rank) / Math.max(1, total - 1)
}

const scheduled = new WeakMap<HTMLElement, { id: number; kind: 'frame' | 'timer' }>()
function stop(el: HTMLElement) {
  const pending = scheduled.get(el)
  if (!pending) return
  if (pending.kind === 'frame') cancelAnimationFrame(pending.id)
  else clearTimeout(pending.id)
  scheduled.delete(el)
}

// Animate only the displayed number, never the source used for ranking.
export const vCountScore: ObjectDirective<HTMLElement, number> = {
  mounted(el, { value }) {
    const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)')
    if (!value || document.hidden || reducedMotion.matches) return
    const node = el.firstChild
    if (!node) return
    const delay = Math.max(0, parseFloat(getComputedStyle(el).getPropertyValue('--delay')) || 0)
    const start = performance.now() + delay
    const draw = (now: number) => {
      const progress = document.hidden || reducedMotion.matches ? 1 : Math.max(0, Math.min(1, (now - start) / 590))
      const text = String(Math.round(value * (1 - (1 - progress) ** 3)))
      if (node.nodeValue !== text) node.nodeValue = text
      if (progress < 1) queueFrame()
      else scheduled.delete(el)
    }
    const queueFrame = () => scheduled.set(el, { id: requestAnimationFrame(draw), kind: 'frame' })
    node.nodeValue = '0'
    if (delay) scheduled.set(el, { id: window.setTimeout(queueFrame, delay), kind: 'timer' })
    else queueFrame()
  },
  updated(el, { value, oldValue }) {
    if (value !== oldValue) {
      stop(el)
      el.textContent = String(value)
    }
  },
  beforeUnmount: stop,
}
