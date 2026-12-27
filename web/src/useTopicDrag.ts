import { onBeforeUnmount, watch } from 'vue'

// Keep pointer updates local to the moving row. Only a completed drop edits the draft.
export function useTopicDrag(
  active: () => boolean,
  reorder: (from: number, to: number) => Promise<boolean>,
  transfer: (topicId: string, roundId?: string) => void,
) {
  let cancel: (() => void) | undefined
  watch(active, enabled => { if (!enabled) cancel?.() })
  onBeforeUnmount(() => cancel?.())

  async function move(grid: HTMLElement, from: number, to: number, keyboard = false) {
    if (from === to || !grid.children[to]?.classList.contains('topic-slot')) return
    // Rows outside the moved interval keep their positions.
    const rows = Array.from(grid.children).slice(Math.min(from, to), Math.max(from, to) + 1) as HTMLElement[]
    const before = new Map<string, DOMRect>()
    const animate = !matchMedia('(prefers-reduced-motion: reduce)').matches
    for (const a of grid.getAnimations({ subtree: true })) if (a.id === 'topic-move') a.cancel()
    if (animate) {
      for (const row of rows) {
        if (row.dataset.topicId && row.offsetParent) before.set(row.dataset.topicId, row.getBoundingClientRect())
      }
    }
    if (!await reorder(from, to) || !grid.isConnected) return
    if (keyboard) grid.children[to]?.querySelector('button')?.focus()
    if (!before.size) return
    // Finish all layout reads before starting any transforms.
    const offsets = rows.map(row => {
      const start = before.get(row.dataset.topicId ?? '')
      if (!start || !row.offsetParent) return
      const end = row.getBoundingClientRect()
      return { row, x: start.x - end.x, y: start.y - end.y }
    })
    for (const offset of offsets) {
      if (!offset || (!offset.x && !offset.y)) continue
      const { row, x, y } = offset
      row.animate([{ transform: `translate(${x}px,${y}px)` }, { transform: 'none' }],
        { id: 'topic-move', duration: 240, easing: 'ease-out' })
    }
  }

  function key(event: KeyboardEvent, slot: number) {
    if (cancel || !['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight'].includes(event.key)) return
    event.preventDefault()
    const grid = (event.currentTarget as HTMLElement).closest<HTMLElement>('.topic-grid')!
    const direction = event.key === 'ArrowLeft' || event.key === 'ArrowUp' ? -1 : 1
    let to = slot + direction
    while (grid.children[to]?.classList.contains('topic-slot') && !(grid.children[to] as HTMLElement).offsetParent) {
      to += direction
    }
    void move(grid, slot, to, true)
  }

  function start(event: PointerEvent, slot: number) {
    if (cancel || event.button !== 0 || !event.isPrimary) return
    const handle = event.currentTarget as HTMLElement
    const row = handle.closest<HTMLElement>('.topic-slot')!
    const grid = row.parentElement!
    const topicId = row.dataset.topicId
    const rounds = grid.closest('.topic-editor-layout')?.querySelector<HTMLElement>(':scope > .rounds')
    const pointer = event.pointerId
    const startY = window.scrollY
    let hover: HTMLElement | null = null
    let frame: number | undefined
    let latest = event
    let dragging = false
    const listeners = new AbortController()
    const options = { signal: listeners.signal }
    function target(e: PointerEvent) {
      const hit = document.elementFromPoint(e.clientX, e.clientY)?.closest<HTMLElement>('.topic-slot, [data-round-id]')
      if (hit?.dataset.roundId && rounds?.contains(hit)) return hit.classList.contains('current') ? null : hit
      return hit && hit !== row && hit.parentElement === grid ? hit : null
    }
    function paint() {
      frame = undefined
      if (!handle.isConnected) return cleanup()
      const { clientX, clientY } = latest
      // The entire strip scrolls, including its gaps and the current round.
      // Only another round button is eligible for a drop.
      const rect = rounds?.getBoundingClientRect()
      if (rounds && rect && clientX >= rect.left && clientX < rect.right &&
          clientY >= rect.top && clientY < rect.bottom) {
        const dx = clientX < rect.left + 24 ? -8 : clientX > rect.right - 24 ? 8 : 0
        const dy = clientY < rect.top + 20 ? -8 : clientY > rect.bottom - 20 ? 8 : 0
        if (dx || dy) {
          const { scrollLeft, scrollTop } = rounds
          rounds.scrollBy({ left: dx, top: dy, behavior: 'instant' })
          if (scrollLeft !== rounds.scrollLeft || scrollTop !== rounds.scrollTop) frame = requestAnimationFrame(paint)
        }
      } else {
        // On phones the sticky strip covers the top edge. Leave room below it
        // to scroll back to the first row without scrolling the strip itself.
        const bounds = grid.getBoundingClientRect()
        const top = rect && rect.right > bounds.left && rect.left < bounds.right ? rect.bottom : 0
        const edge = clientY < top + 44 && bounds.top < top ? -12
          : clientY > innerHeight - 90 && bounds.bottom > innerHeight - 52 ? 12 : 0
        if (edge) {
          const y = window.scrollY
          window.scrollBy({ top: edge, behavior: 'instant' })
          if (window.scrollY !== y) frame = requestAnimationFrame(paint)
        }
      }
      const next = target(latest)
      if (next !== hover) {
        hover?.classList.remove('topic-target')
        hover = next
        hover?.classList.add('topic-target')
      }
      row.style.transform = `translate(${clientX-event.clientX}px,${clientY-event.clientY+window.scrollY-startY}px)`
    }
    function cleanup() {
      listeners.abort()
      cancel = undefined
      if (frame !== undefined) cancelAnimationFrame(frame)
      hover?.classList.remove('topic-target')
      row.classList.remove('topic-moving')
      row.style.removeProperty('transform')
      if (handle.hasPointerCapture(pointer)) handle.releasePointerCapture(pointer)
    }
    handle.setPointerCapture(pointer)
    cancel = cleanup
    handle.addEventListener('pointermove', e => {
      if (e.pointerId !== pointer) return
      if (!dragging) {
        if (Math.hypot(e.clientX-event.clientX, e.clientY-event.clientY) < 6) return
        dragging = true
        row.classList.add('topic-moving')
      }
      if (e.clientX === latest.clientX && e.clientY === latest.clientY) return
      latest = e
      if (frame === undefined) frame = requestAnimationFrame(paint)
    }, options)
    handle.addEventListener('pointerup', e => {
      if (e.pointerId !== pointer) return
      const destination = dragging && target(e)
      cleanup()
      if (topicId && (!dragging || (destination && destination.dataset.roundId))) {
        transfer(topicId, destination ? destination.dataset.roundId : undefined)
      } else if (destination) void move(grid, slot, Number(destination.dataset.slot))
    }, options)
    handle.addEventListener('pointercancel', cleanup, options)
    handle.addEventListener('lostpointercapture', cleanup, options)
    window.addEventListener('blur', cleanup, options)
    document.addEventListener('visibilitychange', cleanup, options)
    window.addEventListener('keydown', e => { if (e.key === 'Escape') cleanup() }, options)
  }
  return { start, key }
}
