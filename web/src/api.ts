export interface Player {
  id: string
  name: string
}

export interface Snapshot {
  roomId: string
  hostName: string
  phase: 'lobby'
  revision: number
  role: 'host' | 'player'
  playerId: string | null
  players: Player[]
  game: GameView | null
  packName: string | null
}

export class ApiError extends Error {
  constructor(readonly status: number, readonly code: string) {
    super(code)
  }
}

export async function api<T>(path: string, body?: unknown, method = 'POST'): Promise<T> {
  const response = await fetch('/api/v1' + path, body === undefined ? {} : {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (!response.ok) {
    const payload = await response.json().catch(() => null)
    throw new ApiError(response.status, payload?.error?.code ?? 'REQUEST_FAILED')
  }
  return response.json()
}

export interface GameView {
  phase: 'lobby' | 'round' | 'themes' | 'field' | 'reading' | 'buzz' | 'answer' | 'review' | 'finished'
  phaseId: string
  remainingMs: number | null
  round: number
  rounds: number
  rows: { name: string; cells: { used: boolean; points: number }[] }[] | null
  question: { prompt: string; answer: string | null; points: number } | null
  chooser: string | null
  speaker: string | null
  scores: Record<string, number>
  canChoose: boolean
  canBuzz: boolean
  signalOrder: [string, number][] | null
  signalWindow: string | null
}
