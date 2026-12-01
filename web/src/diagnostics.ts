import { newId } from './draft'

const prefix = 'selfgame:diagnostics:'
export const pageId = newId()
const entries: { time: string; ms: number; event: string; data: Record<string, unknown> }[] = []
const pageKey = prefix + pageId

export function diagnostic(event: string, data: Record<string, unknown> = {}) {
  entries.push({ time: new Date().toISOString(), ms: Math.round(performance.now()), event, data })
  if (entries.length > 64) entries.shift()
  try {
    const added = localStorage.getItem(pageKey) === null
    localStorage.setItem(pageKey, JSON.stringify({ pageId, entries }))
    if (added) for (const { key } of savedPages().slice(16)) localStorage.removeItem(key)
  } catch {
    // The current page keeps its own events when storage is unavailable.
  }
}

function savedPages() {
  return Object.keys(localStorage).filter(key => key.startsWith(prefix)).flatMap(key => {
    try {
      const raw = localStorage.getItem(key)
      if (!raw) return []
      const page = JSON.parse(raw) as { pageId: string; entries: typeof entries }
      if (!Array.isArray(page.entries) || !page.entries.length) return []
      return [{ key, pageId: page.pageId, entries: page.entries }]
    } catch {
      return []
    }
  }).sort((a, b) => b.entries.at(-1)!.time.localeCompare(a.entries.at(-1)!.time))
}

export function downloadDiagnostics() {
  diagnostic('diagnostics.download')
  let pages = [{ pageId, entries }]
  try {
    const saved = savedPages().filter(page => page.pageId !== pageId)
    pages = [...pages, ...saved.map(({ pageId, entries }) => ({ pageId, entries }))]
  } catch {
    // Download the current document's events even with storage disabled.
  }
  const url = URL.createObjectURL(new Blob([JSON.stringify({ version: 1, pages }, null, 2)], {
    type: 'application/json',
  }))
  const link = document.createElement('a')
  link.href = url
  link.download = 'selfgame-browser-log.json'
  link.click()
  window.setTimeout(() => URL.revokeObjectURL(url), 1000)
}

function destination(value: string | URL | undefined) {
  if (!value) return 'empty'
  try {
    const url = new URL(value, location.href)
    return url.origin === location.origin ? 'same-origin' : 'other-origin'
  } catch { return 'invalid' }
}

const navigation = performance.getEntriesByType('navigation')[0] as PerformanceNavigationTiming | undefined
diagnostic('document.loaded', {
  navigation: navigation?.type ?? 'unknown',
  navigationId: navigation?.serverTiming?.find(entry => entry.name === 'sg-nav')?.description ?? null,
  referrer: destination(document.referrer),
  hasOpener: window.opener !== null,
  route: location.pathname === '/' ? 'host' : location.pathname.startsWith('/join/') ? 'join' : 'other',
  visibility: document.visibilityState,
})

for (const type of ['pageshow', 'pagehide'] as const) {
  window.addEventListener(type, event => diagnostic('document.' + type, { persisted: event.persisted }))
}
document.addEventListener('visibilitychange', () => diagnostic('document.visibility', {
  visibility: document.visibilityState,
}))
for (const type of ['online', 'offline'] as const) {
  window.addEventListener(type, () => diagnostic('network.' + type))
}
window.addEventListener('error', () => diagnostic('document.error'))
window.addEventListener('unhandledrejection', () => diagnostic('document.unhandled_rejection'))

const nativeOpen = window.open
window.open = function (...args: Parameters<typeof window.open>) {
  const frame = new Error().stack?.match(/\/assets\/[A-Za-z0-9_.-]+\.js:\d+:\d+|\/src\/[A-Za-z0-9_.-]+\.(?:ts|vue):\d+:\d+/g)?.[1]
  diagnostic('navigation.window_open', {
    destination: destination(args[0]),
    target: args[1] === '_self' ? 'self' : args[1] ? 'explicit' : 'default',
    frame,
    userActivation: navigator.userActivation?.isActive ?? null,
  })
  return nativeOpen.apply(window, args)
}
function logLink(event: MouseEvent) {
  const anchor = event.target instanceof Element ? event.target.closest('a[href]') : null
  if (!(anchor instanceof HTMLAnchorElement)) return
  const target = (anchor.target || document.querySelector<HTMLBaseElement>('base[target]')?.target || '').toLowerCase()
  const externalContext = !!target && !['_self', '_parent', '_top'].includes(target)
  if (externalContext || event.metaKey || event.ctrlKey || event.button === 1) {
    diagnostic('navigation.link_new_context', { destination: destination(anchor.href), trusted: event.isTrusted })
  }
}
document.addEventListener('click', logLink, true)
document.addEventListener('auxclick', logLink, true)
