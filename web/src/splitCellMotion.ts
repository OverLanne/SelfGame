export const splitCellDuration = 740

export const clampUnit = (value: number) => Math.min(1, Math.max(0, value))
export const smoothStep = (value: number) => value * value * (3 - 2 * value)

// A new cell grows out of the previous one and detaches as the bridge closes.
export function splitCell(birth: number, stretch: number, span: number, distance: number) {
  const travel = smoothStep(birth)
  const neck = span * .47 * smoothStep(clampUnit((birth - .12) * 4))
    * (1 - smoothStep(clampUnit((birth - .84) * 7)))
  return {
    along: travel ** 4 * (1 + .08 * stretch),
    across: smoothStep(clampUnit(birth * 1.18)) * (1 - .12 * stretch),
    radius: 4 + 8 * Math.sin(Math.PI * birth),
    glow: Math.sin(Math.PI * birth) + .6 * stretch,
    bridge: neck ? `M0 ${-neck} Q${-distance / 2} 0 ${-distance} ${-neck} v${2 * neck} Q${-distance / 2} 0 0 ${neck}Z` : '',
  }
}
