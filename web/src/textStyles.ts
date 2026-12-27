export const textStyleNames = ['bold', 'italic', 'code', 'underline', 'strike'] as const

export type TextStyle = typeof textStyleNames[number]
export interface TextSpan { start: number; end: number; styles: TextStyle[] }
export type TextField = 'prompt' | 'answer' | 'promptExplanation' | 'explanation'
export type QuestionTextStyles = Partial<Record<TextField, TextSpan[]>>

export function appendSpan(spans: TextSpan[], start: number, end: number, styles: TextStyle[]) {
  if (start >= end || !styles.length) return
  const last = spans[spans.length - 1]
  if (last?.end === start && last.styles.join() === styles.join()) last.end = end
  else spans.push({ start, end, styles })
}

export function selectionHasStyle(spans: TextSpan[], start: number, end: number, style: TextStyle) {
  if (start >= end) return false
  for (const span of spans) {
    if (span.end <= start) continue
    if (span.start > start || !span.styles.includes(style)) return false
    start = span.end
    if (start >= end) return true
  }
  return false
}

export function styledWordAtCaret(text: string, spans: TextSpan[], caret: number): TextSpan | undefined {
  if (!spans.length) return
  for (const match of text.matchAll(/[\p{L}\p{M}\p{N}_]+(?:['’‑-][\p{L}\p{M}\p{N}_]+)*|[^\s\p{L}\p{M}\p{N}_]+/gu)) {
    const start = match.index
    const end = start + match[0].length
    if (end < caret) continue
    if (start > caret) break
    // At a boundary, prefer the preceding character if it belongs to this word.
    const at = (index: number) => spans.find(span => span.start <= index && index < span.end)
    const active = (start < caret ? at(caret - 1) : undefined) ?? (caret < end ? at(caret) : undefined)
    if (active) return { start, end, styles: active.styles }
  }
}

export function toggleTextStyle(spans: TextSpan[], start: number, end: number, style?: TextStyle, removeOnly = false) {
  const remove = removeOnly || (style && selectionHasStyle(spans, start, end, style))
  const boundaries = [...new Set([start, end, ...spans.flatMap(span => [span.start, span.end])])].sort((a, b) => a - b)
  const result: TextSpan[] = []
  let index = 0
  for (let i = 0; i + 1 < boundaries.length; i++) {
    const left = boundaries[i], right = boundaries[i + 1]
    while (spans[index]?.end <= left) index++
    let styles = spans[index]?.start <= left ? spans[index].styles : []
    if (left >= start && right <= end) {
      styles = style ? textStyleNames.filter(name => name === style ? !remove : styles.includes(name)) : []
    }
    appendSpan(result, left, right, styles)
  }
  return result
}

export function editTextStyles(spans: TextSpan[], before: string, after: string, caret = after.length) {
  if (!spans.length || before === after) return spans
  const previous = Array.from(before), next = Array.from(after)
  let prefix = 0, start = 0
  while (prefix < previous.length && prefix < next.length && previous[prefix] === next[prefix]
    && start + next[prefix].length <= caret) {
    start += next[prefix++].length
  }
  let suffix = 0, tail = 0
  while (suffix < previous.length - prefix && suffix < next.length - prefix
    && previous[previous.length - 1 - suffix] === next[next.length - 1 - suffix]) {
    tail += next[next.length - 1 - suffix++].length
  }
  const oldEnd = before.length - tail
  const change = after.length - before.length
  const result: TextSpan[] = []
  for (const span of spans) {
    if (span.start < start) appendSpan(result, span.start, Math.min(start, span.end), span.styles)
    // Typing within a uniformly formatted span inherits its formatting.
    if (span.start < start && span.end > oldEnd) appendSpan(result, start, oldEnd + change, span.styles)
    if (span.end > oldEnd) appendSpan(result, Math.max(oldEnd, span.start) + change, span.end + change, span.styles)
  }
  return result
}

// Match Rust str::trim so offsets refer to the text stored by the server.
const leadingSpace = /^[\u0009-\u000d\u0020\u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]+/
const trailingSpace = /[\u0009-\u000d\u0020\u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]+$/

export function trimTextStyles(spans: TextSpan[], text: string) {
  if (!spans.length) return spans
  const first = text.match(leadingSpace)?.[0].length ?? 0
  const last = text.length - (text.match(trailingSpace)?.[0].length ?? 0)
  const result: TextSpan[] = []
  for (const span of spans) appendSpan(result, Math.max(first, span.start) - first, Math.min(last, span.end) - first, span.styles)
  return result
}
