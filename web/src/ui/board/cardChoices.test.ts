import { describe, expect, it, vi } from 'vitest'
import type { CardVM } from '../../lib'
import { createCardChoices } from './cardChoices'

const c = (id: string, title: string, x = 0): CardVM => ({ id, title, summary: 'quark', status: 'idea', x, y: 0, w: 224, h: 132, blocks: 0, sources: 0 })
const ids = (r: { shown: { id: string }[] }) => r.shown.map((x) => x.id)

describe('cardChoices', () => {
  it('sorts by title, Cards without one last, and finds by title only', () => {
    const choose = createCardChoices()
    const cards = [c('1', ''), c('2', 'beta decay'), c('3', 'Card 10'), c('4', 'Card 2'), c('5', 'Alpha')]
    expect(ids(choose(cards, ''))).toEqual(['5', '2', '4', '3', '1'])
    expect(ids(choose(cards, ' CARD '))).toEqual(['4', '3'])
    expect(choose(cards, 'quark').shown).toEqual([])
  })

  it('finds across accents, Unicode forms and spaces, as Search Cards does', () => {
    const choose = createCardChoices()
    const cards = [c('1', 'Schro\u0308dinger  equation'), c('2', 'P ≠ NP'), c('3', 'P = NP'), c('4', 'Infall™'), c('5', 'Мой учёт'), c('6', '')]
    expect(ids(choose(cards, 'schrodinger   equation'))).toEqual(['1'])
    expect(ids(choose(cards, 'Schrödinger'))).toEqual(['1'])
    expect(ids(choose(cards, 'p = np'))).toEqual(['3'])
    expect(ids(choose(cards, '™'))).toEqual(['4'])
    expect(ids(choose(cards, 'мой учет'))).toEqual(['5'])
    expect(choose(cards, '\u0301').total).toBe(0) // an accent by itself is not every Card
  })

  it('shows at most 50 and says how many there are', () => {
    const r = createCardChoices()(Array.from({ length: 120 }, (_, i) => c(String(i), `Card ${i}`)), '')
    expect(r.shown).toHaveLength(50)
    expect(r.total).toBe(120)
  })

  it('sorts and searches again only when a title or a Card changed, not at every Change on the Board', () => {
    const choose = createCardChoices()
    const at = (x: number, first = 'Card 0') => Array.from({ length: 2000 }, (_, i) => c(String(i), i === 0 ? first : `Card ${i}`, x))
    const found = choose(at(0), 'card 1')
    const sort = vi.spyOn(Array.prototype, 'sort')
    const locale = vi.spyOn(String.prototype, 'localeCompare')
    try {
      expect(choose(at(8), 'card 1')).toBe(found) // moved: the same answer, not only an equal one
      choose(at(8), 'card 2')
      expect(sort).not.toHaveBeenCalled()
      expect(ids(choose(at(8, 'Card 10a'), 'card 10a'))).toEqual(['0'])
      expect(ids(choose(at(8, 'Card 10a').slice(1), 'card 10a'))).toEqual([])
      expect(sort).toHaveBeenCalledTimes(2)
      expect(locale).not.toHaveBeenCalled() // one shared collator: localeCompare sets one up for every comparison
    } finally {
      sort.mockRestore()
      locale.mockRestore()
    }
  })
})
