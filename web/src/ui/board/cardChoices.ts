import type { CardVM } from '../../lib'
import { searchText } from '../searchText'
import type { SearchText } from '../searchText'

/** How many Cards the list shows at once; typing finds the others. */
const SHOWN = 50

export type CardChoice = Pick<CardVM, 'id' | 'title'>
export type CardChoices = { shown: CardChoice[]; total: number }

// One for all comparisons: setting one up is what makes `localeCompare` with options slow.
const byTitle = new Intl.Collator(undefined, { numeric: true })

const holds = (words: SearchText, q: SearchText) => words.plain.includes(q.plain) || (q.folded !== '' && words.folded.includes(q.folded))

/**
 * The Cards whose title contains `query` (accents, case and runs of white space aside, as in Search Cards), sorted by title, those without one last. They are sorted once, and again
 * only when a title or a Card has changed: the Board hands over a new list at every Change, most of which are moves.
 */
export function createCardChoices(): (cards: readonly CardVM[], query: string) => CardChoices {
  let titles: CardChoice[] = []
  let sorted: { card: CardChoice; words: SearchText }[] = []
  let last: { q: string; found: CardChoices } | null = null

  return (cards, query) => {
    if (cards.length !== titles.length || cards.some((c, i) => c.id !== titles[i]!.id || c.title !== titles[i]!.title)) {
      titles = cards.map(({ id, title }) => ({ id, title }))
      sorted = titles
        .map((card) => ({ card, words: searchText(card.title) }))
        .sort((a, b) => Number(a.words.plain === '') - Number(b.words.plain === '') || byTitle.compare(a.card.title, b.card.title))
      last = null
    }
    const q = searchText(query)
    if (last?.q !== q.plain) {
      const found = sorted.filter((c) => holds(c.words, q))
      last = { q: q.plain, found: { shown: found.slice(0, SHOWN).map((c) => c.card), total: found.length } }
    }
    return last.found
  }
}
