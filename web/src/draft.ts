import type { QuestionTextStyles } from './textStyles'

export const finalModes = {
  classic: 'Классический',
  hints: '3 подсказки',
  blitz: 'Блиц',
  duel: 'Дуэль',
} as const
export type FinalMode = keyof typeof finalModes
export type FinalSource = 'reserve' | 'pack' | 'topics'
export interface FinalConfig { source:FinalSource; mode: FinalMode; hints: [string,string,string] }
export type Mode = 'perRound' | 'sharedPool'
export type Difficulty = 'easy' | 'medium' | 'hard'
export interface MediaClip { startMs: number; endMs: number | null }
export interface Question {
  singleAnswer?: boolean
  specialFinal?: boolean
  finalHints?: FinalConfig['hints']
  promptClip?: MediaClip
  answerClip?: MediaClip
  id: string
  slot: number | null
  difficulty: Difficulty
  promptPhoto: string | null
  answerPhoto: string | null
  promptMime?: string
  answerMime?: string
  cutoffMs?: number
  quiz?: { options: string[]; correct: number | null }
  prompt: string
  answer: string
  promptExplanation?: string
  explanation?: string
  textStyles?: QuestionTextStyles
}
export interface Topic {
  quizCount?: number
  singleAnswer?: boolean
  doublePoints?: boolean
  favorite?: boolean
  excludeFromRounds?: boolean
  hidden?: boolean
  id: string
  roundId: string | null
  roundSlot: number | null
  poolSlot: number | null
  name: string
  questions: Question[]
}
export interface Warmup { enabled: boolean; selected: string | null; topics: Topic[] }
export interface DraftView {
  draftId: string
  revision: number
  progress: { ready: number; required: number }
  warmupReady: boolean
  playableCount: number | null
  themesReady: boolean
  ready: boolean
  roundSizes: number[]
  automaticDistribution: boolean
  roundQuotas: number[][]
  poolQuota: number[]
  draft: { finalTopic?: Topic; finalConfig?: FinalConfig; id: string; title: string; rounds: string[]; topicsPerRound: number; questionsPerTopic: number; hiddenRounds?: string[]; warmup: Warmup; topicMode: Mode; topics: Topic[]; cursor: string | null }
}
export function newId() {
  const bytes = crypto.getRandomValues(new Uint8Array(16))
  bytes[6] = (bytes[6] & 15) | 64
  bytes[8] = (bytes[8] & 63) | 128
  const hex = Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('')
  return [hex.slice(0, 8), hex.slice(8, 12), hex.slice(12, 16), hex.slice(16, 20), hex.slice(20)].join('-')
}
