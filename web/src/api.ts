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
