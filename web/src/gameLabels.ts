const plural = new Intl.PluralRules('ru')

export function quantity(count: number, one: string, few: string, many: string) {
  const form = plural.select(Math.abs(count))
  return count + ' ' + (form === 'one' ? one : form === 'few' ? few : many)
}

export function scoreLabel(score: number) {
  return quantity(score, 'очко', 'очка', 'очков')
}

export function clockLabel(ms: number) {
  const seconds = Math.ceil(Math.max(0, ms) / 1000)
  return Math.floor(seconds / 60) + ':' + String(seconds % 60).padStart(2, '0')
}

export function optionLabel(index: number): string {
  return index < 26 ? String.fromCharCode(65 + index) : String(index + 1)
}
