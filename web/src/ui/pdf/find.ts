// Find in document: matches in the stored text of each page, and their marks on the page's text layer. The text
// is the same that search uses (the server's `pdf_text`, or extracted here when there is none yet), and so is what makes
// no difference: case, accents, how white space runs (`placesOf`).
import { foldText, placesIn, placesOf } from '../searchText'
import type { Folded } from '../searchText'

/** One match: page from 1, where it starts in that page's text, how long it is. */
export type Match = { page: number; index: number; length: number }

/** At most this many matches are counted; more read "1000+". */
export const MAX_MATCHES = 1000

// The pages folded, each when it is first looked through: a document is looked through again at every key.
const foldedPages = new WeakMap<readonly string[], Folded[]>()

export function findMatches(pages: readonly string[], query: string, limit = MAX_MATCHES): Match[] {
  const out: Match[] = []
  if (query.trim() === '') return out
  let folded = foldedPages.get(pages)
  if (!folded) foldedPages.set(pages, (folded = []))
  for (let p = 0; p < pages.length && out.length < limit; p++) {
    for (const { start, end } of placesIn((folded[p] ??= foldText(pages[p] ?? '')), query, limit - out.length)) {
      out.push({ page: p + 1, index: start, length: end - start })
    }
  }
  return out
}

/** The match to go to next (+1) or before (-1), round the end. -1 when there are none. */
export function stepMatch(count: number, current: number, dir: 1 | -1): number {
  if (count === 0) return -1
  if (current < 0) return dir > 0 ? 0 : count - 1
  return (current + dir + count) % count
}

/** The first match on page `page` or after it (round to the start), for a find that begins where the reader is. */
export function firstMatchFrom(matches: readonly Match[], page: number): number {
  if (matches.length === 0) return -1
  const i = matches.findIndex((m) => m.page >= page)
  return i < 0 ? 0 : i
}

/** Which of its page's matches `matches[i]` is (0 for the first on its page). */
export function ordinalOnPage(matches: readonly Match[], i: number): number {
  const m = matches[i]
  if (!m) return -1
  let k = 0
  for (let j = i - 1; j >= 0 && matches[j]!.page === m.page; j--) k++
  return k
}

/** "3 of 12", "1000+ matches", "No matches". */
export function matchLabel(count: number, current: number): string {
  if (count === 0) return 'No matches'
  const of = count >= MAX_MATCHES ? `${MAX_MATCHES}+` : String(count)
  return current >= 0 ? `${current + 1} of ${of}` : `${of} ${count === 1 ? 'match' : 'matches'}`
}

/** A short piece of `text` around `index`, on one line, with "…" where it was cut. */
export function snippetAt(text: string, index: number, length: number, radius = 40): string {
  const from = Math.max(0, index - radius)
  const to = Math.min(text.length, index + length + radius)
  const piece = text.slice(from, to).replace(/\s+/g, ' ').trim()
  return `${from > 0 ? '…' : ''}${piece}${to < text.length ? '…' : ''}`
}

export const MARK_CLASS = 'qr-hit'
export const ACTIVE_CLASS = 'is-active'

/**
 * Marks every match of the query in a page's text layer. `spans` are the pieces it puts the page's text in, in order, a
 * `<br>` after one that ends a line: together the text `findMatches` counts in, so the matches are the same ones. A match
 * that goes over several pieces has a mark in each. Returns the marks of each match, in order. Marks made before are
 * taken out first, so this can run again for another query.
 */
export function markSpans(spans: readonly HTMLElement[], query: string): HTMLElement[][] {
  let page = ''
  const pieces = spans.map((span) => {
    if (span.querySelector(`mark.${MARK_CLASS}`)) span.textContent = span.textContent ?? ''
    const piece = { span, text: span.textContent ?? '', from: page.length }
    page += piece.text + (span.nextElementSibling?.tagName === 'BR' ? '\n' : '')
    return piece
  })
  const places = placesOf(page, query)
  const marks: HTMLElement[][] = places.map(() => [])
  let next = 0 // the first place that ends in this piece or after it
  for (const { span, text, from } of pieces) {
    if (text === '') continue
    while (next < places.length && places[next]!.end <= from) next++
    const doc = span.ownerDocument
    const parts: Node[] = []
    let at = 0
    for (let i = next; i < places.length && places[i]!.start < from + text.length; i++) {
      const start = Math.max(places[i]!.start - from, 0)
      const end = Math.min(places[i]!.end - from, text.length)
      if (start > at) parts.push(doc.createTextNode(text.slice(at, start)))
      const mark = doc.createElement('mark')
      mark.className = MARK_CLASS
      mark.textContent = text.slice(start, end)
      parts.push(mark)
      marks[i]!.push(mark)
      at = end
    }
    if (parts.length === 0) continue
    if (at < text.length) parts.push(doc.createTextNode(text.slice(at)))
    span.replaceChildren(...parts)
  }
  return marks
}
