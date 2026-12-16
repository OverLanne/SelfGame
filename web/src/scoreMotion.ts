import type { ObjectDirective } from 'vue'

// Finish within 1.56 s, including a full ten-player table. Ties appear together.
export function resultDelay(rank: number, total: number) {
  return 160 + 810 * (total - rank) / Math.max(1, total - 1)
}

const frames = new WeakMap<HTMLElement, number>()
function stop(el: HTMLElement) {
  const id = frames.get(el)
  if (id !== undefined) cancelAnimationFrame(id)
  frames.delete(el)
}

// Animate only the displayed number, never the source used for ranking.
export const vCountScore: ObjectDirective<HTMLElement, number> = {
  mounted(el, { value }) {
    if (!value || document.hidden || matchMedia('(prefers-reduced-motion: reduce)').matches) return
    const node = el.firstChild
    if (!node) return
    const start = performance.now() + (parseFloat(getComputedStyle(el).getPropertyValue('--delay')) || 0)
    const draw = (now: number) => {
      const progress = Math.max(0, Math.min(1, (now - start) / 590))
      const text = String(Math.round(value * (1 - (1 - progress) ** 3)))
      if (node.nodeValue !== text) node.nodeValue = text
      if (progress < 1) frames.set(el, requestAnimationFrame(draw))
      else frames.delete(el)
    }
    draw(performance.now())
  },
  updated(el, { value, oldValue }) {
    if (value !== oldValue) {
      stop(el)
      el.textContent = String(value)
    }
  },
  beforeUnmount: stop,
}
