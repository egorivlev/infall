// Inline TeX in a Card's title is drawn as a formula on the Board, at every zoom level; the raw text is
// what is edited and what labels and tooltips carry.
import { act, cleanup, render, screen, within } from '@testing-library/react'
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

const zoom = vi.hoisted(() => ({ level: 'full' as 'full' | 'compact' | 'tile' }))
vi.mock('./useZoomLevel', () => ({ useZoomLevel: () => zoom.level }))

const fake = await vi.hoisted(async () => (await import('../history/testkit')).createFakeLib())
vi.mock('../../lib', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../lib')>()),
  ...fake.lib,
  board: { open: vi.fn(), close: vi.fn(), submit: vi.fn(async () => undefined) },
}))

const { BoardView } = await import('./index')
const { ui } = await import('./uiStore')
const { card } = await import('../history/testkit')

beforeAll(() => {
  class RO {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  vi.stubGlobal('ResizeObserver', RO)
})
afterAll(() => vi.unstubAllGlobals())
beforeEach(() => {
  fake.reset()
  fake.boardStore.setState({
    cards: [
      card('m1', 'Softmax on $\\Delta_n^\\circ$'),
      card('m2', 'Plain title', { x: 300 }),
      card('m3', 'Costs \\$5', { x: 600 }),
      card('m4', 'Pay $5 or $10', { x: 900 }),
    ],
  })
})
afterEach(() => {
  cleanup()
  act(() => ui.reset())
  zoom.level = 'full'
})

describe.each(['full', 'compact', 'tile'] as const)('a Card title at the %s level', (level) => {
  it('draws math, leaves plain text, \\$ and prices as text', () => {
    zoom.level = level
    render(<BoardView />)
    const title = (id: string) => screen.getByTestId(`card-${id}`).querySelector('.qb-card__title')!
    expect(title('m1').querySelector('.katex')).not.toBeNull()
    expect(title('m2').innerHTML).toBe('Plain title')
    expect(title('m3').querySelector('.katex')).toBeNull()
    expect(title('m3').textContent).toBe('Costs $5')
    expect(title('m4').querySelector('.katex')).toBeNull()
    expect(title('m4').textContent).toBe('Pay $5 or $10')
  })
})

describe('a Card title being edited, and the places that need plain text', () => {
  it('shows the raw text in the editor', () => {
    render(<BoardView />)
    act(() => ui.edit('m1', 'title'))
    const card = screen.getByTestId('card-m1')
    expect(card.querySelector('.katex')).toBeNull()
    expect(within(card).getByRole<HTMLTextAreaElement>('textbox', { name: 'Title' }).value).toBe('Softmax on $\\Delta_n^\\circ$')
  })

  it('keeps the raw TeX in the Card\'s aria-label', () => {
    render(<BoardView />)
    const labelled = document.querySelector('[aria-label^="Softmax on"]')
    expect(labelled?.getAttribute('aria-label')).toContain('Softmax on $\\Delta_n^\\circ$')
  })
})
