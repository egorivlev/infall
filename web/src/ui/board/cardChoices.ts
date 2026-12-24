import type { CardVM } from '../../lib'

/** How many Cards the list shows at once; typing finds the others. */
const SHOWN = 50

export type CardChoice = Pick<CardVM, 'id' | 'title'>
export type CardChoices = { shown: CardChoice[]; total: number }

// One for all comparisons: setting one up is what makes `localeCompare` with options slow.
const byTitle = new Intl.Collator(undefined, { numeric: true })

/**
 * The Cards whose title contains `query`, sorted by title, those without one last. They are sorted once, and again
 * only when a title or a Card has changed: the Board hands over a new list at every Change, most of which are moves.
 */
export function createCardChoices(): (cards: readonly CardVM[], query: string) => CardChoices {
  let titles: CardChoice[] = []
  let sorted: { card: CardChoice; words: string }[] = []
  let last: { q: string; found: CardChoices } | null = null

  return (cards, query) => {
    if (cards.length !== titles.length || cards.some((c, i) => c.id !== titles[i]!.id || c.title !== titles[i]!.title)) {
      titles = cards.map(({ id, title }) => ({ id, title }))
      sorted = titles
        .map((card) => ({ card, words: card.title.toLowerCase() }))
        .sort((a, b) => Number(a.words === '') - Number(b.words === '') || byTitle.compare(a.card.title, b.card.title))
      last = null
    }
    const q = query.trim().toLowerCase()
    if (last?.q !== q) {
      const found = sorted.filter((c) => c.words.includes(q))
      last = { q, found: { shown: found.slice(0, SHOWN).map((c) => c.card), total: found.length } }
    }
    return last.found
  }
}
