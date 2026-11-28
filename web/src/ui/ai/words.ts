// The sidebar's wording, in one place.
import type { AiScope, AiSetup } from '../../lib'

export const UNTITLED = 'Untitled'
export const titleOf = (card: { title: string }): string => card.title.trim() || UNTITLED

/** "Card: Surface code basics" / "Board: main". */
export function scopeLabel(scope: Pick<AiScope, 'branchName' | 'card'>): string {
  return scope.card ? `Card: ${titleOf(scope.card)}` : `Board: ${scope.branchName}`
}

export function sameScope(a: AiScope | undefined, b: AiScope | undefined): boolean {
  return a?.branch === b?.branch && a?.card?.id === b?.card?.id
}

export const CARD_STARTERS = ['What is missing from this Page?', 'Which Sources should this Card cite?', 'What should connect to this Card?']
export const BOARD_STARTERS = ['Summarise the state of this Board', 'Which Cards look related but are not connected?', 'Where are the open questions?']

const isSuggest = (tool: string) => tool.startsWith('suggest_')

/** The tools an answer read with, each once, in the order first used. */
export function readTools(tools: readonly string[] | undefined): string[] {
  return [...new Set((tools ?? []).filter((t) => !isSuggest(t)))]
}
export function proposed(tools: readonly string[] | undefined): boolean {
  return (tools ?? []).some(isSuggest)
}

/** What answers, for the header: the label, and what the tooltip adds. */
export function providerWords(setup: AiSetup, answeredBy?: string): { label: string; title?: string } {
  if (setup.provider === 'claude-code') {
    const first = setup.version ? `${setup.label} ${setup.version}` : undefined
    // The model that wrote the latest answer, as Claude Code reported it in `done`.
    const last = answeredBy ? `Latest answer: ${answeredBy}` : undefined
    return { label: setup.label, title: [first, last].filter(Boolean).join(' · ') || undefined }
  }
  if (setup.provider === 'openrouter') return { label: setup.label, title: `OpenRouter · ${setup.model}` }
  return { label: setup.reason === 'loading' ? 'checking…' : 'no model' }
}

/** The choices the model picker offers besides "Default" and "Other…": a name and the alias Claude Code knows it by. */
export const MODEL_CHOICES = [
  { name: 'Opus', value: 'opus' },
  { name: 'Sonnet', value: 'sonnet' },
  { name: 'Haiku', value: 'haiku' },
] as const

type ErrorLike = { code?: unknown; status?: unknown }
/** Why a question could not be sent, in plain words. */
export function sendError(e: unknown): string {
  const o: ErrorLike = typeof e === 'object' && e !== null ? e : {}
  if (o.code === 'busy') return 'An answer is still being written. Wait for it, or stop it.'
  if (o.code === 'no_ai') return 'AI is not set up, so nothing was sent.'
  if (o.code === 'network') return "Can't reach the server. Check your connection and try again."
  if (o.status === 400) return 'That could not be sent: a question needs some text, and at most 20 000 characters.'
  return 'That could not be sent. Try again.'
}

/** M21: under the chips while any file or a folder is open (desktop.md). */
export const FILES_LINE = 'Claude can read these files, and everything in the folder. Suggestions it makes now are shown only to you until you share them.'
export const FOLDER_HELP = 'Claude can read everything in the folder, and what links in it point to.'
/** M21: once every chip is gone, for a Conversation that ever had a file or a folder (it stays held until forgotten). */
export const EARLIER_LINE = 'Claude read your files earlier in this Conversation. Suggestions it makes are shown only to you until you share them.'
