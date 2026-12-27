import type { QuestionTextStyles } from './textStyles'
import type { MediaClip, FinalMode } from './draft'
import { diagnostic, pageId } from './diagnostics'

export const DEFAULT_PLAYER_LIMIT = 10

export interface Invitation {
  packName: string | null
  hostName: string
  acceptingPlayers: boolean
  playerCount: number
  playerLimit: number
}

export interface Player {
  id: string
  name: string
  connected: boolean
  reconnecting?: boolean
  seat: number
}

export interface Snapshot {
  roomId: string
  hostName: string
  phase: 'lobby'
  revision: number
  role: 'host' | 'player' | 'display'
  playerId: string | null
  players: Player[]
  playerLimit?: number
  game: GameView | null
  packName: string | null
  packTopics?: string[]
  importProgress?: [number, string | null, topics?: [number, number] | null] | null
  importOperationId?: string
  recoveryCode?: string | null
  recoveryRequests?: SeatRecovery[]
}

export class ApiError extends Error {
  constructor(readonly status: number, readonly code: string, readonly packName?: string) {
    super(code)
  }
}

interface RequestOptions {
  signal?: AbortSignal
  timeoutMs?: number
  operationId?: string
}

// Older browsers support cancellation without exposing the abort reason.
const abortReasons = new WeakMap<AbortSignal, unknown>()
export function abortReason(signal?: AbortSignal): unknown {
  return signal?.reason ?? (signal && abortReasons.get(signal)) ?? new DOMException('Операция отменена', 'AbortError')
}

export function abortRequest(controller: AbortController, reason: unknown) {
  if (controller.signal.aborted) return
  abortReasons.set(controller.signal, reason)
  controller.abort(reason)
}

export function throwIfAborted(signal: AbortSignal) {
  if (signal.aborted) throw abortReason(signal)
}

export async function withRequestDeadline<T>(
  request: (signal: AbortSignal) => Promise<T>,
  { signal, timeoutMs = 12000 }: RequestOptions = {},
): Promise<T> {
  if (signal?.aborted) throw abortReason(signal)
  const controller = new AbortController()
  let abort!: (reason: unknown) => void
  const interrupted = new Promise<never>((_, reject) => {
    abort = reason => {
      abortRequest(controller, reason)
      reject(abortReason(controller.signal))
    }
  })
  const cancel = () => abort(abortReason(signal))
  signal?.addEventListener('abort', cancel, { once: true })
  const timer = window.setTimeout(() => abort(new ApiError(0, 'REQUEST_TIMEOUT')), timeoutMs)
  try {
    const result = await Promise.race([Promise.resolve().then(() => {
      throwIfAborted(controller.signal)
      return request(controller.signal)
    }), interrupted])
    throwIfAborted(controller.signal)
    return result
  } catch (failure) {
    throw controller.signal.aborted ? abortReason(controller.signal) : failure
  } finally {
    clearTimeout(timer)
    signal?.removeEventListener('abort', cancel)
  }
}

export async function api<T>(path: string, body?: unknown, method = 'POST', options?: RequestOptions): Promise<T> {
  const headers = new Headers({ 'X-SelfGame-Page': pageId })
  if (options?.operationId) headers.set('X-SelfGame-Operation', options.operationId)
  if (body !== undefined) headers.set('Content-Type', 'application/json')
  const verb = body === undefined && method === 'POST' ? 'GET' : method
  const area = ['/host/', '/rooms/', '/drafts'].find(prefix => path.startsWith(prefix)) ?? 'other'
  const start = performance.now()
  try {
    return await withRequestDeadline(async signal => {
      const response = await fetch('/api/v1' + path, {
        method: verb,
        headers,
        body: body === undefined ? undefined : JSON.stringify(body),
        cache: 'no-store',
        signal,
      })
      if (response.ok) return response.status === 204 ? undefined as T : response.json()
      diagnostic('http.rejected', { area, method: verb, status: response.status, elapsedMs: Math.round(performance.now() - start) })
      const payload = await response.json().catch(() => null)
      const packName = payload?.error?.packName
      throw new ApiError(response.status, payload?.error?.code ?? 'REQUEST_FAILED',
        typeof packName === 'string' ? packName : undefined)
    }, options)
  } catch (failure) {
    if (!options?.signal?.aborted && (!(failure instanceof ApiError) || failure.status === 0)) {
      const event = failure instanceof ApiError ? 'http.timeout' : 'http.network_error'
      diagnostic(event, { area, method: verb, elapsedMs: Math.round(performance.now() - start) })
    }
    throw failure
  }
}

export interface WarmupSettings { enabled: boolean; topic: string | null; counts: number[]; replacement?: string | null }
export interface WarmupReplacement { id: string; name: string; eventCapacity: number }
export interface WarmupTopic {
  id: string
  name: string
  counts: number[]
  round?: number | null
  doublePoints?: boolean
  replacementIndices?: number[] | null
  replacements?: WarmupReplacement[] | null
}
export function warmupReplacements(topics: WarmupTopic[], topic?: WarmupTopic, eventCapacity = 0): WarmupReplacement[] {
  if (!topic) return []
  if (!topic.replacementIndices) return topic.replacements ?? []
  const available = eventCapacity + Number(!!topic.doublePoints)
  return topic.replacementIndices.flatMap(index => {
    const replacement = topics[index]
    return replacement ? [{
      id: replacement.id, name: replacement.name,
      eventCapacity: available - Number(!!replacement.doublePoints),
    }] : []
  })
}
export interface PlaybackState { full?: boolean; playing: boolean; positionMs: number }

export type SpecialKind = 'double' | 'risk' | 'cat' | 'auction'
export interface GameView {
  mediaPlayback?: { prompt: PlaybackState | null; answer: PlaybackState | null } | null
  auctionResult?: { winner: string | null; points: number } | null
  mediaExpanded?: boolean
  finalSource?: import('./draft').FinalSource
  finalMode?: FinalMode
  finalIssue?: string | null
  fixedFinal?: string
  replacement?: {plays:number; available:number; fresh:number}
  riskFreeOpened?: number | null
  riskFree?: { recipient: string; nominal: number; topic: string } | null
  warmupTopics?: WarmupTopic[] | null
  phase: 'lobby' | 'round' | 'themes' | 'building' | 'waiting' | 'field' | 'auction' | 'cat' | 'preparing' | 'reading' | 'buzz' | 'answer' | 'review' | 'roundComplete' | 'roundSummary' | 'final' | 'finished'
  phaseId: string
  remainingMs: number | null
  paused: boolean
  startReview?: boolean
  autoReveal?: 'timeout' | 'skip' | null
  publicAnswer: boolean
  finalRound: FinalView | null
  finalAvailable?: boolean | null
  finalScores: Record<string, number> | null
  journalCount: number | null
  settings: { prepare?: number; warmup?: WarmupSettings; finalEnabled?: boolean; read: number; buzz: number; answer: number; unlimitedAnswer?: boolean; cats: number; auctions: number; riskFree: number; doubles: number; penalty: boolean; autoplay: boolean; first: string | null }
  participants?: string[]
  catRecipient?: string | null
  boardPosition?: { row: number; column: number; count: number }
  displaySelection?: { sender?: string | null; topic: string; points: number; recipient: string | null } | null
  readingRecipient?: string | null
  scoreLimit?: number
  event: {topic: string; points: number; top: [string, number] | null; bids?: [string,number][]; canBid: boolean; bidLimit: number | null; canAssign: boolean; nominee?: string | null} | null
  played?: number
  roundChanges?: Record<string,number> | null
  roundScoreProgress?: Record<string, { peak: number; lastDelta: number }> | null
  verdict?: {player:string;correct:boolean;delta:number} | null
  round: number
  rounds: number
  roundTopics?: number
  warmup?: boolean
  roundQuestions?: number
  eventCapacity?: number
  doublePoints?: boolean
  specialIntro?: { kind: SpecialKind; topic: string; points: number; recipient: string | null }
  rows: { name: string; cells: { used: boolean; points: number; difficulty?: string }[] }[] | null
  question: { textStyles?: QuestionTextStyles; specialKind?: SpecialKind | null; doublePoints?: boolean; promptExplanation?: string | null; explanation?: string | null; promptStartMs?: number; answerClip?: MediaClip | null; options?: string[] | null; topic?: string; prompt: string; answer: string | null; points: number; promptPhoto: string | null; answerPhoto: string | null; promptMime: string | null; answerMime: string | null; cutoffMs: number | null } | null
  chooser: string | null
  speaker: string | null
  scores: Record<string, number>
  canChoose: boolean
  canBuzz: boolean
  signalOrder: [string, number][] | null
  signalWindow: string | null
  signalMissing: string[] | null
}

export interface FinalView {
  mode?: FinalMode
  step?: number
  hintCount?: number | null
  hints?: string[] | null
  blitzThemes?: string[]
  ownBet?: number | null
  ownParts?: number[] | null
  ownAnswer?: string | null
  prize?: number
  duelists?: string[]
  duel?: { eligible:string[]; queue:string[]; rejected:number; winner?:string; open:boolean; done:boolean } | null
  promptStartMs?: number | null
  answerClip?: MediaClip | null
  options?: string[] | null
  cutoffMs?: number | null
  stage: 'themes' | 'bets' | 'answers' | 'reveal'
  themes: string[]
  turn: string | null
  participants: string[]
  excluded?: {player: string; theme: string}[]
  reviewed?: Record<string, number> | null
  betReady: string[]
  answerReady: string[]
  bets: Record<string, number> | null
  answers: Record<string, string | null> | null
  prompt: string | null
  promptPhoto: string | null
  answerPhoto: string | null
  promptMime: string | null
  answerMime: string | null
  solution: string | null
  promptExplanation?: string | null
  explanation?: string | null
  textStyles?: QuestionTextStyles | null
  revealed: { factor?:number; player: string; ordinal?: number; bet: number; answer: string | null; delta: number | null; correct?: boolean | null } | null
  canFinish: boolean
}

export function mediaPath(snapshot: Snapshot, id: string) {
  return '/api/v1/rooms/' + snapshot.roomId + '/media/' + id + '?role=' + snapshot.role
}

export interface JournalEntry { player: string; delta: number; reason: string; round?: number; from?: string | null }

export interface SeatRecovery { id: string; player: string; name: string; seat: number }
