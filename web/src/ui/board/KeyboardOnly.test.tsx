// What used to need the pointer (docs/specs/undo.md, "Keyboard only"; ui/DESIGN.md, "Board", Keyboard): keeping several
// Cards and Frames with Space, going to a Frame and back with F, its title, and the inspector with I.
// Moving a Frame's edges with Alt and the arrows is in ArrowRun.test.tsx, with the other runs.
import { act, cleanup, createEvent, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

const fake = await vi.hoisted(async () => (await import('../history/testkit')).createFakeLib())
const submit = vi.fn<(ops: unknown[]) => Promise<void>>()
vi.mock('../../lib', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../lib')>()),
  ...fake.lib,
  board: { open: vi.fn(), close: vi.fn(), submit: (ops: unknown[]) => submit(ops) },
}))
vi.mock('./useZoomLevel', () => ({ useZoomLevel: () => 'full' }))
// React Flow's own store: a click on a Connection, which jsdom does not draw, ends in one call to it.
const flow = vi.hoisted(() => ({ store: null as { optionsStore: { getState(): { addSelectedEdges(ids: string[]): void } } } | null }))
vi.mock('@xyflow/react', async (importOriginal) => {
  const real = await importOriginal<typeof import('@xyflow/react')>()
  const Probe = () => {
    flow.store = real.useReactFlowStoreApi() as unknown as typeof flow.store
    return null
  }
  const ReactFlow = (props: Parameters<typeof real.ReactFlow>[0]) => (
    <real.ReactFlow {...props}>
      {props.children}
      <Probe />
    </real.ReactFlow>
  )
  return { ...real, ReactFlow }
})

const { ops } = await import('../../lib')
const { BoardView } = await import('./index')
const { toasts } = await import('./toastStore')
const { ui, useBoardUi } = await import('./uiStore')
const { pagePanel, usePagePanel } = await import('../bridge')
const { card } = await import('../history/testkit')

// c1 and c2 sit in f1; c3 is in no Frame; f2 has no Cards.
const CARDS = [card('c1', 'Surface code basics'), card('c2', 'MWPM decoder', { x: 300 }), card('c3', 'Toric code', { x: 1000 })]
const FRAMES = [
  { id: 'f1', title: 'Codes', x: -40, y: -40, w: 700, h: 300 },
  { id: 'f2', title: 'Later', x: 0, y: 600, w: 520, h: 360 },
]

beforeAll(() => {
  class RO {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  vi.stubGlobal('ResizeObserver', RO)
})
beforeEach(() => {
  submit.mockReset()
  submit.mockResolvedValue(undefined)
  fake.reset()
  fake.boardStore.setState({ cards: CARDS, frames: FRAMES })
})
afterEach(() => {
  cleanup()
  act(() => {
    toasts.clear()
    ui.reset()
    pagePanel.close()
  })
})

const node = (id: string) => document.querySelector<HTMLElement>(`.react-flow__node[data-id="${id}"]`)!
const theBoard = () => screen.getByTestId('board')
const selected = () => [...useBoardUi.getState().selected].sort()
const marked = () => [...document.querySelectorAll('.react-flow__node:has(.qb-kept)')].map((n) => n.getAttribute('data-id')).sort()
const spoken = () => screen.getByTestId('board-spoken').textContent
/** A key press; false when the Board kept it from the browser. */
const press = (key: string, init: KeyboardEventInit = {}) => fireEvent.keyDown(document.activeElement!, { key, ...init })

/** The Board with the keyboard, and the selection, on one Card or Frame. */
const start = (id = 'c1') => {
  const user = userEvent.setup()
  render(<BoardView />)
  act(() => ui.select([id]))
  act(() => node(id).focus())
  return user
}

describe('Space', () => {
  it('keeps the Card selected while Tab moves on, so several move together, and nothing else does', async () => {
    const user = start()
    await user.tab()
    expect([node('c2') === document.activeElement, selected()]).toEqual([true, ['c2']]) // Tab as it always was
    await user.keyboard(' ')
    await user.tab()
    expect(node('c3')).toHaveFocus()
    expect(selected()).toEqual(['c2'])
    await user.tab({ shift: true })
    await user.tab({ shift: true })
    expect(node('c1')).toHaveFocus()
    expect(selected()).toEqual(['c2'])
    await user.keyboard(' ')
    await user.tab()
    await user.tab()
    expect(node('c3')).toHaveFocus()
    expect(selected()).toEqual(['c1', 'c2'])
    press('ArrowRight')
    press('Shift') // the run goes on
    press('F13') // any other key ends it
    expect(submit).toHaveBeenCalledTimes(1)
    expect(submit).toHaveBeenCalledWith([...ops.move('c1', 8, 0), ...ops.move('c2', 308, 0)])
  })

  it('pressed again gives it back, and Delete takes what is kept', async () => {
    const user = start()
    await user.keyboard(' {Tab} {Tab} ')
    expect(selected()).toEqual(['c1', 'c2', 'c3'])
    await user.tab({ shift: true })
    await user.keyboard(' ')
    expect(node('c2')).toHaveFocus()
    expect(selected()).toEqual(['c1', 'c3'])
    await user.keyboard('{Delete}')
    expect(submit).toHaveBeenCalledWith([ops.remove('c1'), ops.remove('c3')])
  })

  it('once nothing is kept any more, Tab moves the selection again', async () => {
    const user = start()
    await user.keyboard('  ')
    expect(selected()).toEqual([])
    expect(node('c1')).toHaveFocus()
    await user.tab()
    expect(node('c2')).toHaveFocus()
    expect(selected()).toEqual(['c2'])
    expect(marked()).toEqual([])
  })

  it('shows what is kept with a mark, apart from the focus, and says it', async () => {
    const user = start()
    expect(marked()).toEqual([]) // selected by Tab alone: focus and selection are one
    await user.keyboard(' ')
    expect(spoken()).toBe('Selected, 1 in all.')
    await user.tab()
    expect(marked()).toEqual(['c1'])
    expect(node('c1')).toHaveAccessibleName('Surface code basics — Idea, selected')
    expect(node('c2')).toHaveFocus()
    expect(node('c2')).toHaveAccessibleName('MWPM decoder — Idea')
    await user.keyboard(' ')
    expect(spoken()).toBe('Selected, 2 in all.')
    await user.keyboard(' ')
    expect(spoken()).toBe('Not selected, 1 left.')
    await user.keyboard('{Escape}')
    expect(spoken()).toBe('Nothing selected.')
    expect(marked()).toEqual([])
    expect(node('c1')).toHaveAccessibleName('Surface code basics — Idea')
  })

  it('keeps a Frame as it keeps a Card', async () => {
    const user = start()
    await user.keyboard(' f ')
    expect(node('f1')).toHaveFocus()
    expect(selected()).toEqual(['c1', 'f1'])
    expect(marked()).toEqual(['c1', 'f1'])
    expect(node('f1')).toHaveAccessibleName('Frame: Codes, 2 Cards, selected')
    await user.keyboard('{Delete}')
    expect(submit).toHaveBeenCalledWith([ops.remove('c1'), ops.remove('f1')])
  })

  it('Esc drops it all, and Tab is as it was', async () => {
    const user = start()
    await user.keyboard(' {Tab} {Escape}')
    expect(selected()).toEqual([])
    await user.tab()
    expect(node('c3')).toHaveFocus()
    expect(selected()).toEqual(['c3'])
  })

  it('after ⌘A keeps them all, so that one can be left out', async () => {
    const user = start()
    await user.keyboard('{Control>}a{/Control} {Tab} ')
    expect(selected()).toEqual(['c1', 'c3'])
  })

  it('⌘A adds all Cards to what is kept, a Frame too', async () => {
    const user = start('f2')
    await user.keyboard(' {Control>}a{/Control}')
    expect(marked()).toEqual(['c1', 'c2', 'c3', 'f2'])
  })

  it('held down is one press', () => {
    start()
    press(' ')
    press(' ', { repeat: true })
    press(' ', { repeat: true })
    expect(selected()).toEqual(['c1'])
    expect(marked()).toEqual(['c1'])
  })

  it('works from the Board for the one that is selected there', async () => {
    const user = start('f2') // chosen in the list of Frames: the Board has the keyboard
    act(() => theBoard().focus())
    await user.keyboard(' {Tab}')
    expect(selected()).toEqual(['f2'])
    expect(marked()).toEqual(['f2'])
    expect(node('c1')).toHaveFocus()
  })

  it('never scrolls the page; in an editor and on a button it is theirs', async () => {
    const user = start()
    expect(press(' ')).toBe(false)
    press(' ')
    act(() => ui.select(['c1']))
    await user.keyboard('{Enter}')
    const title = within(node('c1')).getByRole('textbox', { name: 'Title' })
    await user.keyboard('{End} two')
    expect(title).toHaveValue('Surface code basics two')
    await user.keyboard('{Escape}')
    expect(marked()).toEqual([])
    act(() => within(node('c1')).getByRole('button', { name: /Change status/ }).focus())
    await user.keyboard(' ')
    expect(screen.getByRole('menu', { name: 'Status' })).toBeInTheDocument()
    expect(marked()).toEqual([])
  })

  it.each([{ shiftKey: true }, { ctrlKey: true }, { metaKey: true }, { altKey: true }])('is another key with %o', (init) => {
    start()
    press(' ', init)
    expect(marked()).toEqual([])
  })

  it('a click on another Card starts over; with Shift it adds to what is kept', async () => {
    const user = start()
    await user.keyboard(' ')
    fireEvent.keyDown(document.body, { key: 'Shift', shiftKey: true })
    fireEvent.click(node('c2'), { shiftKey: true })
    fireEvent.keyUp(document.body, { key: 'Shift' })
    expect(marked()).toEqual(['c1', 'c2'])
    fireEvent.click(node('c3'))
    expect(selected()).toEqual(['c3'])
    expect(marked()).toEqual([])
  })

  describe('with a Connection, for which React Flow reports one click in two parts', () => {
    const clickConnection = () => act(() => flow.store!.optionsStore.getState().addSelectedEdges(['k']))
    const withShift = (click: () => void) => {
      fireEvent.keyDown(document.body, { key: 'Shift', shiftKey: true })
      click()
      fireEvent.keyUp(document.body, { key: 'Shift' })
    }
    const state = () => [selected(), useBoardUi.getState().keeping]
    beforeEach(() => fake.boardStore.setState({ connections: [{ id: 'k', from: 'c1', to: 'c2', kind: 'related', label: '' }] }))

    it('a click on the Connection starts over (its part comes first)', async () => {
      const user = start()
      await user.keyboard(' ')
      clickConnection()
      expect(state()).toEqual([['k'], false])
      act(() => node('c1').focus())
      await user.tab()
      expect(selected()).toEqual(['c2']) // Tab moves both again
    })

    it('so does a click on a Card beside a Connection added with Shift (the Cards’ part comes first)', async () => {
      const user = start()
      await user.keyboard(' ')
      withShift(clickConnection)
      expect(state()).toEqual([['c1', 'k'], true])
      fireEvent.click(node('c2'))
      expect(state()).toEqual([['c2'], false])
    })

    it('with Shift both are added to what is kept, and taken from it', async () => {
      const user = start()
      await user.keyboard(' ')
      withShift(clickConnection)
      withShift(() => fireEvent.click(node('c2')))
      expect(state()).toEqual([['c1', 'c2', 'k'], true])
      withShift(() => fireEvent.click(node('c1')))
      expect(state()).toEqual([['c2', 'k'], true])
    })
  })

  it('lets Tab leave the Board: a kept Card is no stop of its own', async () => {
    // c1 comes after c3 in the document, and before it in reading order.
    fake.boardStore.setState({ cards: [CARDS[2]!, CARDS[0]!, CARDS[1]!] })
    const user = start()
    await user.keyboard(' {Tab}{Tab}')
    expect(node('c3')).toHaveFocus()
    await user.tab()
    expect(document.activeElement?.closest('.react-flow')).toBeNull()
    expect(selected()).toEqual(['c1'])
  })

  describe('with the pointer', () => {
    const measured = Element.prototype.getBoundingClientRect
    beforeEach(() => {
      Element.prototype.getBoundingClientRect = function () {
        return this.classList.contains('react-flow') ? new DOMRect(0, 0, 1000, 1000) : measured.call(this)
      }
    })
    afterEach(() => {
      Element.prototype.getBoundingClientRect = measured
    })
    const at = (type: 'mousedown' | 'mousemove' | 'mouseup', target: EventTarget, clientX: number) => {
      const e = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientX, clientY: 500 })
      Object.defineProperty(e, 'view', { value: window })
      act(() => void target.dispatchEvent(e))
    }
    const place = () => document.querySelector<HTMLElement>('.react-flow__viewport')!.style.transform

    it('held while dragging pans the Board, and keeps nothing', () => {
      start()
      const pane = document.querySelector('.react-flow__pane')!
      const before = place()
      fireEvent.keyDown(node('c1'), { key: ' ', code: 'Space' })
      fireEvent.pointerDown(pane)
      at('mousedown', pane, 500)
      at('mousemove', document.body, 520)
      at('mousemove', document.body, 620)
      at('mouseup', document.body, 620)
      fireEvent.keyUp(document.activeElement!, { key: ' ', code: 'Space' })
      expect(place()).not.toBe(before)
      expect(marked()).toEqual([])
      expect(selected()).toEqual(['c1'])
    })

    it('let go before a press, it stays', () => {
      start()
      fireEvent.keyDown(node('c1'), { key: ' ', code: 'Space' })
      fireEvent.keyUp(node('c1'), { key: ' ', code: 'Space' })
      fireEvent.pointerDown(document.querySelector('.react-flow__pane')!)
      expect(marked()).toEqual(['c1'])
    })
  })
})

describe('F', () => {
  it('goes from a Card to its Frame, and from a Frame to its first Card', async () => {
    const user = start('c2')
    await user.keyboard('f')
    expect(node('f1')).toHaveFocus()
    expect(selected()).toEqual(['f1'])
    await user.keyboard('f')
    expect(node('c1')).toHaveFocus()
    expect(selected()).toEqual(['c1'])
  })

  it('moves the view to the Frame', async () => {
    const user = start()
    const place = () => document.querySelector<HTMLElement>('.react-flow__viewport')!.style.transform
    const before = place()
    await user.keyboard('f')
    await waitFor(() => expect(place()).not.toBe(before))
  })

  it('takes the smallest of several Frames around the Card', async () => {
    fake.boardStore.setState({ frames: [...FRAMES, { id: 'f3', title: 'Decoders', x: 280, y: -20, w: 300, h: 200 }] })
    const user = start('c2')
    await user.keyboard('f')
    expect(node('f3')).toHaveFocus()
    await user.keyboard('f')
    expect(node('c2')).toHaveFocus()
  })

  it('does nothing where there is no Frame, or no Card in it', async () => {
    const user = start('c3')
    await user.keyboard('f')
    expect(node('c3')).toHaveFocus()
    expect(selected()).toEqual(['c3'])
    act(() => ui.select(['f2']))
    act(() => node('f2').focus())
    await user.keyboard('f')
    expect(node('f2')).toHaveFocus()
    expect(selected()).toEqual(['f2'])
  })

  it('moves only the focus while Space keeps something', async () => {
    const user = start()
    await user.keyboard(' f')
    expect(node('f1')).toHaveFocus()
    expect(selected()).toEqual(['c1'])
  })

  it('works from the Board for the one that is selected there', async () => {
    const user = start('f1')
    act(() => theBoard().focus())
    await user.keyboard('f')
    expect(node('c1')).toHaveFocus()
  })

  it('Tab goes on from a Frame into it, and back to what comes before it', async () => {
    fake.boardStore.setState({ cards: [...CARDS, card('c0', 'Codes in general', { y: -500 })], frames: [{ ...FRAMES[0]!, id: 'f0', title: 'Before', y: -540 }, ...FRAMES] })
    const user = start('f1')
    await user.tab()
    expect(node('c1')).toHaveFocus()
    act(() => node('f1').focus())
    await user.tab({ shift: true })
    expect(node('c0')).toHaveFocus()
  })

  it('is found by its place on a keyboard without Latin letters', () => {
    start()
    press('а', { code: 'KeyF' })
    expect(node('f1')).toHaveFocus()
  })

  it.each([{ shiftKey: true }, { ctrlKey: true }, { metaKey: true }, { altKey: true }])('F and I are other keys with %o', (init) => {
    start()
    expect(press('f', init)).toBe(true)
    expect(press('i', init)).toBe(true)
    expect(node('c1')).toHaveFocus()
  })
})

describe('O and ⌘A', () => {
  it('are found by their place too, on a keyboard without Latin letters', () => {
    start('c2')
    expect(press('ф', { code: 'KeyA', ctrlKey: true })).toBe(false)
    expect(selected()).toEqual(['c1', 'c2', 'c3'])
    act(() => ui.select(['c2']))
    expect(press('щ', { code: 'KeyO' })).toBe(false)
    expect(usePagePanel.getState().cardId).toBe('c2')
  })

  it('go by the letter where there is one, wherever its key is', () => {
    start('c2')
    press('r', { code: 'KeyO' }) // Dvorak
    expect(usePagePanel.getState().cardId).toBeNull()
    press('a', { code: 'KeyQ', ctrlKey: true }) // AZERTY
    expect(selected()).toEqual(['c1', 'c2', 'c3'])
  })

  it('AltGr with A types a letter on some keyboards, and selects nothing', () => {
    start('c2')
    expect(press('ą', { code: 'KeyA', ctrlKey: true, altKey: true })).toBe(true)
    expect(selected()).toEqual(['c2'])
  })
})

describe('Enter on a Frame', () => {
  const title = () => screen.getByRole('textbox', { name: 'Frame title' })

  it('edits its title; Enter there saves it and gives the focus back', async () => {
    const user = start('f1')
    await user.keyboard('{Enter}')
    expect(title()).toHaveFocus()
    expect(title()).toHaveValue('Codes')
    await user.keyboard('Decoders{Enter}')
    expect(submit).toHaveBeenCalledWith([ops.setText('f1', 'title', 'Decoders')])
    expect(node('f1')).toHaveFocus()
  })

  it('Esc leaves the title as it was and gives the focus back', async () => {
    const user = start('f1')
    await user.keyboard('{Enter}Never mind{Escape}')
    expect(submit).not.toHaveBeenCalled()
    expect(node('f1')).toHaveFocus()
    expect(selected()).toEqual(['f1'])
  })
})

describe('I', () => {
  const inspector = () => within(screen.getByTestId('inspector'))

  it('goes from the one selected Card into the inspector, and Esc comes back', async () => {
    const user = start()
    await user.keyboard('i')
    expect(inspector().getByRole('button', { name: 'Open Page' })).toHaveFocus()
    await user.keyboard('{Escape}')
    expect(node('c1')).toHaveFocus()
    expect(selected()).toEqual(['c1'])
    expect(screen.getByTestId('inspector')).toBeInTheDocument()
  })

  it('goes to the first control after the × when there is no Open Page, and types nothing there', async () => {
    const user = start()
    inspector().getByRole('button', { name: 'Open Page' }).remove()
    await user.keyboard('i')
    expect(inspector().getByRole('textbox', { name: 'Title' })).toHaveFocus()
    expect(inspector().getByRole('textbox', { name: 'Title' })).toHaveValue('Surface code basics')
  })

  it.each(['Title', 'Summary'])('Esc in %s drops what was typed there and comes back too', async (label) => {
    const user = start()
    act(() => inspector().getByRole('textbox', { name: label }).focus())
    await user.keyboard('Never mind{Escape}')
    expect(submit).not.toHaveBeenCalled()
    expect(node('c1')).toHaveFocus()
  })

  it('leaves Esc to a search that is open in there', async () => {
    const user = start()
    act(() => inspector().getByRole('button', { name: 'Connect to a Card…' }).focus())
    await user.keyboard('{Enter}{Escape}')
    expect(inspector().getByRole('button', { name: 'Connect to a Card…' })).toHaveFocus()
    await user.keyboard('{Escape}')
    expect(node('c1')).toHaveFocus()
  })

  it('does nothing with several Cards, or with a Frame', () => {
    start()
    act(() => ui.select(['c1', 'c2']))
    expect(press('i')).toBe(true)
    expect(node('c1')).toHaveFocus()
    act(() => ui.select(['f1']))
    expect(press('i')).toBe(true)
    expect(node('c1')).toHaveFocus()
  })
})

describe('where nothing can be changed', () => {
  it('a Guest moves the focus with F and I, and changes and keeps nothing', async () => {
    fake.boardStore.setState({ readOnly: true })
    const user = start('c2')
    await user.keyboard(' {Tab}')
    expect(node('c3')).toHaveFocus()
    expect(selected()).toEqual(['c3'])
    await user.tab({ shift: true })
    await user.keyboard('f')
    expect(node('f1')).toHaveFocus()
    await user.keyboard('{Enter}')
    expect(screen.queryByRole('textbox')).toBeNull()
    // Back in the browser stays Back: the Board has no use for it here.
    const back = createEvent.keyDown(node('f1'), { key: 'ArrowLeft', altKey: true })
    fireEvent(node('f1'), back)
    expect(back.defaultPrevented).toBe(false)
    await user.keyboard('fi')
    expect(within(screen.getByTestId('inspector')).getByRole('button', { name: 'Open Page' })).toHaveFocus()
    await user.keyboard('{Escape}')
    expect(node('c1')).toHaveFocus()
    expect(submit).not.toHaveBeenCalled()
    expect(useBoardUi.getState().transient.size).toBe(0)
  })

  it('an earlier moment from History: F and Tab move the focus, I has nowhere to go', async () => {
    fake.boardAt.fn = () => ({ cards: CARDS, frames: FRAMES, connections: [] })
    const user = userEvent.setup()
    render(<BoardView />)
    act(() => fake.history.preview(3))
    act(() => theBoard().focus())
    await user.keyboard('{Tab}{Tab} f')
    expect(node('f1')).toHaveFocus()
    await user.keyboard('{Enter}f')
    expect(node('c1')).toHaveFocus()
    await user.keyboard('i')
    expect(node('c1')).toHaveFocus()
    expect(marked()).toEqual([])
    expect(submit).not.toHaveBeenCalled()
    expect(usePagePanel.getState().cardId).toBeNull()
  })
})
