// Words for the Suggestions panel.
import type { ConnectionKind, Member, Status, Suggestion } from '../../lib'
import { formatDay } from '../history/format'
import { firstName } from '../page/people'

export type People = ReadonlyMap<string, Member>

/** "Ana", or "a former Member" for someone who is no longer on the team. */
export function who(people: People, id: string): string {
  const m = people.get(id)
  return m ? firstName(m.name) : 'a former Member'
}

/** "via Ana's AI · claude-opus · 14 Nov" — the model only when the AI named one. */
export function viaLine(s: Suggestion, people: People, now: Date = new Date()): string {
  const model = s.model?.trim()
  return [`via ${who(people, s.created_by)}'s AI`, model, formatDay(s.created_at, now)].filter(Boolean).join(' · ')
}

/** "Accepted by Mei · 14 Nov" / "Rejected by you · 14 Nov" — a decision that was not made here just now. */
export function decidedLine(s: Suggestion, people: People, me: string | undefined, now: Date = new Date()): string {
  const verb = s.state === 'rejected' ? 'Rejected' : 'Accepted'
  const by = s.decided_by === undefined ? '' : ` by ${s.decided_by === me ? 'you' : who(people, s.decided_by)}`
  const when = s.decided_at === undefined ? '' : ` · ${formatDay(s.decided_at, now)}`
  return `${verb}${by}${when}`
}

/** A plain sentence for a decision that did not go through. */
export function failureSentence(e: unknown, action: 'accept' | 'reject' | 'reopen' | 'share'): string {
  const code = codeOf(e)
  if (action === 'share') {
    if (code === 'already_decided') return 'This one was already decided, so it cannot be shared.'
    if (code === 'not_found') return 'This Suggestion is no longer yours to share.'
    if (code === 'network') return 'Cannot reach the server. Try again in a moment.'
    return 'This Suggestion could not be shared. Try again in a moment.'
  }
  if (code === 'already_decided') return 'Someone else already decided this one.'
  if (action === 'accept' && code === 'stale') return 'This Suggestion is out of date: what it was for has changed or is gone.'
  if (action === 'accept' && code === 'rejected') return 'The Card this was for is no longer on this Branch.'
  if (code === 'network') return 'Cannot reach the server. Try again in a moment.'
  if (action === 'accept') return 'This Suggestion could not be accepted. Try again in a moment.'
  if (action === 'reject') return 'This Suggestion could not be rejected. Try again in a moment.'
  return 'That could not be undone. Try again in a moment.'
}

export function codeOf(e: unknown): string | undefined {
  const code = typeof e === 'object' && e !== null && 'code' in e ? (e as { code: unknown }).code : undefined
  return typeof code === 'string' ? code : undefined
}

/** M21: on a held Suggestion, and on its Accept button (api.md §22). */
export const HELD_LINE = 'Only you see this'
export const ACCEPT_HELD = 'Accept — adds it to the Board for everyone'

/** The first four lines of a Markdown text that are not blank, for a glance; a formula begun in them is kept whole. */
export function firstLines(text: string): { first: string; more: boolean } {
  const lines = text.split('\n')
  let end = 0
  let formula = false
  for (let shown = 0; end < lines.length && (shown < 4 || formula); end++) {
    const line = lines[end]!.trim()
    if (line === '$$') formula = !formula
    if (line !== '') shown++
  }
  return { first: lines.slice(0, end).join('\n'), more: lines.slice(end).some((l) => l.trim() !== '') }
}

/** "contradicts · at large depth": the label, and before it the kind when it is not plain related and the label does not say it. */
export function connectionWords(kind: ConnectionKind, label: string): string {
  if (label === '') return kind
  return kind === 'related' || new RegExp(`\\b${kind}\\b`, 'i').test(label) ? label : `${kind} · ${label}`
}

/** "1 Card", "2 Cards". */
export const count = (n: number, word: string) => `${n} ${word}${n === 1 ? '' : 's'}`

/** The text of a group's accept button (api.md §23): what it adds, and for a held one, that everyone will see it. */
export function acceptGroupWords(cards: number, ofCards: number, connections: number, ofConnections: number, held: boolean): string {
  const part = (n: number, of: number, word: string) => (n === of ? count(n, word) : `${n} of ${of} ${word}s`)
  const what = [part(cards, ofCards, 'Card'), ofConnections > 0 ? part(connections, ofConnections, 'Connection') : ''].filter(Boolean).join(' and ')
  return `Accept ${what}${held ? ' — adds them to the Board for everyone' : ''}`
}

export const STATUS_WORD: Record<Status, string> = {
  idea: 'Idea',
  reading: 'Reading',
  understood: 'Understood',
  open_question: 'Open question',
  dead_end: 'Dead end',
}
