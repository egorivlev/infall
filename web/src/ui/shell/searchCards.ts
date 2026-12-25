import type { CardVM } from '../../lib'
import { searchText } from '../searchText'
import type { SearchText } from '../searchText'

const byTitle = new Intl.Collator('en', { numeric: true, sensitivity: 'base' })

/** Whether `q` stands in `text` as whole words: "study 25" in "Study 25: noise", not in "study 256", nor "25" in "1.25". */
function wholeIn(text: string, q: string): boolean {
  const number = /^\p{N}/u.test(q)
  const endsInNumber = /\p{N}$/u.test(q)
  // (No lookbehind: older WebKits do not read it.)
  for (let at = text.indexOf(q); at >= 0; at = text.indexOf(q, at + 1)) {
    const before = text.slice(Math.max(0, at - 3), at)
    const after = text.slice(at + q.length, at + q.length + 3)
    const inWord = /[\p{L}\p{M}\p{N}]$/u.test(before) || /^[\p{L}\p{M}\p{N}]/u.test(after)
    const inNumber = (number && /\p{N}[.,]$/u.test(before)) || (endsInNumber && /^[.,]\p{N}/u.test(after))
    if (!inWord && !inNumber) return true
  }
  return false
}

const NO_MATCH = 7

/** 0 is the likeliest. */
function place(title: string, summary: string, q: string): number {
  if (q === '') return NO_MATCH
  if (title.includes(q)) {
    if (title === q) return 0
    const begins = title.startsWith(q)
    if (wholeIn(title, q)) return begins ? 1 : 2
    return begins ? 3 : 4
  }
  if (!summary.includes(q)) return NO_MATCH
  return wholeIn(summary, q) ? 5 : 6
}

// A Card keeps its object while nothing in it changes: its text is folded once, not at every letter typed.
const texts = new WeakMap<CardVM, { title: SearchText; summary: SearchText }>()

function textsOf(card: CardVM) {
  let t = texts.get(card)
  if (!t) texts.set(card, (t = { title: searchText(card.title), summary: searchText(card.summary) }))
  return t
}

/**
 * Every Card with `query` in its title or summary (accents, case and runs of white space aside, `searchText`), the
 * likeliest first: the title itself, titles with it as whole words, titles that begin with it, other titles, then
 * summaries. Of two alike, one that has it as typed is before one that has it without its accents; then by title, numbers
 * as numbers. Nothing is left out here: whoever shows only some says so.
 */
export function searchCards(cards: readonly CardVM[], query: string): CardVM[] {
  const q = searchText(query)
  if (q.plain === '') return []
  const found: CardVM[][] = Array.from({ length: 2 * NO_MATCH }, () => [])
  for (const c of cards) {
    const { title, summary } = textsOf(c)
    const typed = place(title.plain, summary.plain, q.plain)
    const folded = place(title.folded, summary.folded, q.folded)
    if (typed < NO_MATCH || folded < NO_MATCH) found[typed <= folded ? 2 * typed : 2 * folded + 1]!.push(c)
  }
  return found.flatMap((some) => some.sort((a, b) => byTitle.compare(a.title, b.title)))
}
