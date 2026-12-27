import { h, type VNodeChild } from 'vue'
import type { TextSpan, TextStyle } from './textStyles'

const tags: Record<TextStyle, string> = {
  bold: 'strong', italic: 'em', code: 'code', underline: 'u', strike: 's',
}

export default function StyledText({ text, spans }: { text?: string | null; spans?: TextSpan[] | null }) {
  if (!text || !spans?.length) return text ?? ''
  const parts: VNodeChild[] = []
  let cursor = 0
  for (const span of spans) {
    parts.push(text.slice(cursor, span.start))
    parts.push(span.styles.reduce<VNodeChild>(
      (content, style) => tags[style] ? h(tags[style], style === 'code' ? { class: 'question-code' } : null, [content]) : content,
      text.slice(span.start, span.end),
    ))
    cursor = span.end
  }
  parts.push(text.slice(cursor))
  return parts
}

StyledText.props = ['text', 'spans']
