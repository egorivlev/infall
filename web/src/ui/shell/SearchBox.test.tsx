// Search Cards: what is shown, what is left out and said to be, and the keyboard.
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { CardVM, PdfHit, SourceVM } from '../../lib'

const h = vi.hoisted(() => ({ cards: [] as unknown[], sources: [] as unknown[], hits: [] as unknown[] }))
vi.mock('../../lib', async (original) => ({
  ...(await original<typeof import('../../lib')>()),
  useBoard: () => ({ cards: h.cards }),
  useSources: () => h.sources,
  pdfFiles: { search: async () => h.hits },
}))

const { SearchBox } = await import('./SearchBox')

const card = (id: string, title: string): CardVM => ({ id, title, summary: '', status: 'idea', x: 0, y: 0, w: 224, h: 132, blocks: 0, sources: 0 }) as CardVM
const HASH = 'a'.repeat(64)
const ELSEWHERE = 'b'.repeat(64)
const places = (n: number, hash = HASH): PdfHit[] => Array.from({ length: n }, (_, i) => ({ hash, page: i + 1, snippet: 'noise' }))
const paper = { id: 's1', title: 'A paper', pdf: HASH, pdfName: 'a.pdf', cards: ['c0'] } as unknown as SourceVM

const field = () => screen.getByRole('combobox', { name: 'Search Cards' })
async function search(text: string) {
  render(<SearchBox />)
  fireEvent.focus(field())
  fireEvent.change(field(), { target: { value: text } })
  await act(async () => {
    await vi.advanceTimersByTimeAsync(300)
  })
}
const options = () => screen.getAllByRole('option').map((o) => o.textContent)

beforeEach(() => {
  vi.useFakeTimers()
  h.cards = Array.from({ length: 30 }, (_, i) => card(`c${i}`, `Noise ${i}`))
  h.sources = [paper]
  h.hits = []
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  Reflect.deleteProperty(Element.prototype, 'scrollIntoView')
})

describe('Cards', () => {
  it('shows the first eight and says how many more there are, to the eye and to a screen reader', async () => {
    await search('noise')
    expect(options()).toEqual(Array.from({ length: 8 }, (_, i) => `Noise ${i}`))
    expect(within(screen.getByRole('listbox')).getByText('22 more. Type more to narrow it.')).toBeInTheDocument()
    expect(screen.getByRole('status')).toHaveTextContent('22 more Cards match. Type more to narrow it.')
  })

  it('says nothing of more when all are shown', async () => {
    await search('noise 1')
    // Noise 1, 10 … 19: eleven; "noise 12": one
    expect(screen.getByText('3 more. Type more to narrow it.')).toBeInTheDocument()
    fireEvent.change(field(), { target: { value: 'noise 12' } })
    expect(options()).toEqual(['Noise 12'])
    expect(screen.queryByText(/Type more to narrow it/)).toBeNull()
    expect(screen.getByRole('status')).toHaveTextContent('')
  })

  it('keeps the one the arrow keys are on in sight; the pointer moves nothing', async () => {
    const seen: string[] = []
    Element.prototype.scrollIntoView = function (this: Element, how?: boolean | ScrollIntoViewOptions) {
      seen.push(`${this.textContent} ${JSON.stringify(how)}`)
    }
    await search('noise')
    fireEvent.mouseEnter(screen.getAllByRole('option')[5]!)
    expect(seen).toEqual([])
    fireEvent.keyDown(field(), { key: 'ArrowDown' })
    expect(seen).toEqual(['Noise 6 {"block":"nearest"}'])
  })
})

describe('In PDFs', () => {
  const group = () => screen.getByText('In PDFs')

  it('says how many more places there are', async () => {
    h.cards = [card('c0', 'Decoders')]
    h.hits = places(10)
    await search('noise')
    expect(group()).toBeInTheDocument()
    expect(screen.getAllByRole('option')).toHaveLength(6)
    expect(screen.getByText('4 more. Type more to narrow it.')).toBeInTheDocument()
    expect(screen.getByRole('status')).toHaveTextContent('4 more places in PDFs match. Type more to narrow it.')
  })

  it('does not claim a number when the server gave as many as it ever gives', async () => {
    h.cards = [card('c0', 'Decoders')]
    h.hits = places(50)
    await search('noise')
    expect(screen.getByText('At least 44 more. Type more to narrow it.')).toBeInTheDocument()
  })

  it('says that there may be some when all it gave are of PDFs that are not on this Branch', async () => {
    h.cards = [card('c0', 'Decoders')]
    h.hits = places(50, ELSEWHERE)
    await search('noise')
    expect(screen.getByText('No Cards match.')).toBeInTheDocument()
    expect(group()).toBeInTheDocument()
    expect(screen.getByText('There may be some. Type more to narrow it.')).toBeInTheDocument()
  })

  it('says nothing when all are shown', async () => {
    h.cards = [card('c0', 'Decoders')]
    h.hits = places(6)
    await search('noise')
    expect(screen.getAllByRole('option')).toHaveLength(6)
    expect(screen.queryByText(/Type more to narrow it/)).toBeNull()
  })
})
