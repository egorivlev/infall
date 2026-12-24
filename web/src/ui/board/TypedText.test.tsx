// A Member never loses typed text because sending it failed: the editors on the Board (ui/DESIGN.md, "Failures").
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

const fake = await vi.hoisted(async () => (await import('../history/testkit')).createFakeLib())
const submit = vi.fn<(ops: unknown[]) => Promise<void>>()
vi.mock('../../lib', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../lib')>()),
  ...fake.lib,
  board: { open: vi.fn(), close: vi.fn(), submit: (ops: unknown[]) => submit(ops) },
}))

// jsdom has no layout, so the view would be too far out for the Cards to show their editors.
vi.mock('./useZoomLevel', () => ({ useZoomLevel: () => 'full' }))

const { ApiError } = await import('../../lib')
const { BoardView } = await import('./index')
const { toasts } = await import('./toastStore')
const { ui } = await import('./uiStore')
const { card } = await import('../history/testkit')

const { pagePanel } = await import('../bridge')

const { boardStore, history } = fake

const later = () => new Promise<void>((done) => setTimeout(done, 5))
function holdNext() {
  let fail!: () => Promise<void>
  submit.mockImplementationOnce(
    () =>
      new Promise<void>((_, reject) => {
        fail = async () => {
          await act(async () => {
            reject(new ApiError(0, 'network', 'Cannot reach the server.'))
            await later()
          })
          await act(later)
        }
      }),
  )
  return { fail: () => fail() }
}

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
  boardStore.setState({
    cards: [card('c1', 'Surface code basics'), card('c2', 'MWPM decoder', { x: 300 })],
    frames: [{ id: 'f1', title: 'Reading', x: -40, y: -80, w: 600, h: 360 }],
  })
})
afterEach(async () => {
  cleanup()
  await act(later)
  act(() => {
    toasts.clear()
    ui.reset()
    pagePanel.close()
  })
})

const inCard = () => within(screen.getByTestId('card-c1'))
const offered = () => screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'What you typed' }).value
function typeInto(name: string, value: string, key: Parameters<typeof fireEvent.keyDown>[1]) {
  const field = screen.getByRole('textbox', { name })
  fireEvent.change(field, { target: { value } })
  fireEvent.keyDown(field, key)
}

describe('a failed submit of typed text on the Board', () => {
  it.each([
    ['title', 'Surface code basics', 'Title', { key: 'Enter' }],
    ['summary', '', 'Summary', { key: 'Enter', metaKey: true }],
  ] as const)('Card %s: the editor opens again with what was typed', async (field, _was, label, key) => {
    render(<BoardView />)
    const sent = holdNext()
    act(() => ui.edit('c1', field))
    typeInto(label, ' Threshold of 1% ', key)
    expect(inCard().queryByRole('textbox')).toBeNull()
    await sent.fail()
    expect(inCard().getByRole('textbox', { name: label })).toHaveValue(' Threshold of 1% ')
    expect(screen.getByTestId('toast')).toHaveTextContent('What you typed is back in the editor.')
  })

  it('Card title: another editor already open is left alone, and the words are offered', async () => {
    render(<BoardView />)
    const sent = holdNext()
    act(() => ui.edit('c1', 'title'))
    typeInto('Title', 'Lost words', { key: 'Enter' })
    await act(later) // focus is back on the first Card before the next editor opens
    act(() => ui.edit('c2', 'title'))
    fireEvent.change(screen.getByRole('textbox', { name: 'Title' }), { target: { value: 'Typing here' } })
    await sent.fail()
    expect(screen.getByRole('textbox', { name: 'Title' })).toHaveValue('Typing here')
    expect(offered()).toBe('Lost words')
  })

  it('a new Card whose creation failed: what was typed into its title is offered', async () => {
    render(<BoardView />)
    act(() => ui.edit('c1', 'title'))
    fireEvent.change(screen.getByRole('textbox', { name: 'Title' }), { target: { value: 'Never saved' } })
    act(() => boardStore.setState({ cards: [] }))
    await act(later)
    expect(offered()).toBe('Never saved')
  })

  it('Frame title: the editor opens again', async () => {
    render(<BoardView />)
    const sent = holdNext()
    act(() => ui.edit('f1', 'title'))
    typeInto('Frame title', 'Decoders', { key: 'Enter' })
    await sent.fail()
    expect(screen.getByRole('textbox', { name: 'Frame title' })).toHaveValue('Decoders')
  })

  it.each(['Title', 'Summary'])('inspector %s: the field shows what was typed again, also after focusing it', async (label) => {
    render(<BoardView />)
    act(() => ui.select(['c1']))
    const inspector = within(screen.getByTestId('inspector'))
    const field = inspector.getByRole('textbox', { name: label })
    const sent = holdNext()
    act(() => field.focus())
    fireEvent.change(field, { target: { value: 'From the inspector' } })
    act(() => field.blur())
    await sent.fail()
    expect(field).toHaveValue('From the inspector')
    act(() => field.focus())
    expect(field).toHaveValue('From the inspector')
  })
})

describe('a failed submit of a Connection’s label', () => {
  const popover = () => within(screen.getByRole('dialog', { name: 'Connection' }))
  const inspector = () => within(screen.getByTestId('inspector'))
  const back = () => expect(screen.getByTestId('toast')).toHaveTextContent('What you typed is back in the editor.')
  beforeEach(() => {
    boardStore.setState({
      cards: [card('c1', 'Surface code basics'), card('c2', 'MWPM decoder', { x: 300 })],
      connections: [{ id: 'k1', from: 'c1', to: 'c2', kind: 'related', label: '' }],
    })
    render(<BoardView />)
  })
  const inPopover = () => {
    act(() => ui.select(['k1']))
    act(() => popover().getByRole('textbox', { name: 'Label' }).focus())
  }
  const inInspector = () => {
    act(() => ui.select(['c1']))
    fireEvent.click(inspector().getByRole('button', { name: 'Edit the Connection to MWPM decoder' }))
    act(() => inspector().getByRole('textbox', { name: 'Label' }).focus())
  }

  it('in the popover still open: the field holds what was typed', async () => {
    inPopover()
    const sent = holdNext()
    typeInto('Label', ' decoded by ', { key: 'Enter' })
    await act(later)
    await sent.fail()
    expect(popover().getByRole('textbox', { name: 'Label' })).toHaveValue(' decoded by ')
    back()
  })

  it('in a popover left since: it opens again, unless something else is selected', async () => {
    for (const elsewhere of [[], ['c2']]) {
      inPopover()
      const sent = holdNext()
      fireEvent.change(screen.getByRole('textbox', { name: 'Label' }), { target: { value: 'decoded by' } })
      act(() => screen.getByTestId('board').focus())
      act(() => ui.select(elsewhere))
      expect(screen.queryByRole('dialog', { name: 'Connection' })).toBeNull()
      await sent.fail()
      if (elsewhere.length === 0) {
        expect(popover().getByRole('textbox', { name: 'Label' })).toHaveValue('decoded by')
        expect(popover().getByRole('textbox', { name: 'Label' })).toHaveFocus()
        back()
        act(() => popover().getByRole('textbox', { name: 'Label' }).blur())
        act(() => toasts.clear())
      } else {
        expect(screen.queryByRole('dialog', { name: 'Connection' })).toBeNull()
        expect(offered()).toBe('decoded by')
      }
    }
  })

  it('in the inspector: the row opens again with what was typed', async () => {
    inInspector()
    const sent = holdNext()
    typeInto('Label', 'decoded by', { key: 'Enter' })
    expect(inspector().queryByRole('textbox', { name: 'Label' })).toBeNull()
    await sent.fail()
    expect(inspector().getByRole('textbox', { name: 'Label' })).toHaveValue('decoded by')
    expect(inspector().getByRole('button', { name: 'Edit the Connection to MWPM decoder' })).toHaveFocus()
    back()
    fireEvent.keyDown(inspector().getByRole('textbox', { name: 'Label' }), { key: 'Escape' })
    await act(later)
    expect(offered()).toBe('decoded by')
  })

  it('in the inspector of a Card no longer selected: the words are offered', async () => {
    inInspector()
    const sent = holdNext()
    typeInto('Label', 'decoded by', { key: 'Enter' })
    act(() => ui.select(['c2']))
    await sent.fail()
    expect(offered()).toBe('decoded by')
  })

  it.each([
    ['popover', inPopover],
    ['inspector', inInspector],
  ])('words being typed in the %s when the Connection is deleted are offered', async (_where, open) => {
    open()
    fireEvent.change(screen.getByRole('textbox', { name: 'Label' }), { target: { value: 'decoded by' } })
    act(() => boardStore.setState({ connections: [] }))
    await act(later)
    expect(offered()).toBe('decoded by')
  })
})

describe('words put back into an editor, which then goes away', () => {
  const inspector = () => within(screen.getByTestId('inspector'))
  const nothingOffered = () => expect(screen.queryByRole('textbox', { name: 'What you typed' })).toBeNull()

  it.each([
    ['Title', 'the inspector closes', () => ui.clearSelection()],
    ['Summary', 'the inspector closes', () => ui.clearSelection()],
    ['Title', 'another Card is selected', () => ui.select(['c2'])],
    ['Summary', 'the Page of the Card opens', () => pagePanel.open('c1')],
  ] as const)('inspector %s, never focused again: offered when %s', async (label, _when, leave) => {
    render(<BoardView />)
    act(() => ui.select(['c1']))
    const field = inspector().getByRole('textbox', { name: label })
    const sent = holdNext()
    act(() => field.focus())
    fireEvent.change(field, { target: { value: 'Put back' } })
    act(() => field.blur())
    await sent.fail()
    expect(field).toHaveValue('Put back')
    nothingOffered()
    act(leave)
    await act(later)
    expect(offered()).toBe('Put back')
  })

  // The editor opens again without the keyboard, because another field has it: no blur will send its words.
  const putBack = async (id: string, field: 'title' | 'summary', label: string, key: Parameters<typeof fireEvent.keyDown>[1]) => {
    render(<BoardView />)
    const sent = holdNext()
    act(() => ui.edit(id, field))
    typeInto(label, 'Put back', key)
    await act(later)
    act(() => ui.select(['c2']))
    act(() => inspector().getByRole('textbox', { name: 'Title' }).focus())
    await sent.fail()
    nothingOffered()
  }
  it.each([
    ['Card title', 'c1', 'title', 'Title', { key: 'Enter' }],
    ['Card summary', 'c1', 'summary', 'Summary', { key: 'Enter', metaKey: true }],
    ['Frame title', 'f1', 'title', 'Frame title', { key: 'Enter' }],
  ] as const)('%s: offered when another editor opens, and when History shows an earlier moment', async (_name, id, field, label, key) => {
    fake.boardAt.fn = () => ({ cards: boardStore.getState().cards, frames: boardStore.getState().frames, connections: [] })
    for (const leave of [() => ui.edit('c2', 'title'), () => history.preview(3)]) {
      await putBack(id, field, label, key)
      act(leave)
      await act(later)
      expect(offered()).toBe('Put back')
      cleanup()
      act(() => {
        toasts.clear()
        ui.reset()
        history.preview(null)
      })
    }
  })

  it('says nothing when they were saved', async () => {
    render(<BoardView />)
    act(() => ui.select(['c1']))
    const field = inspector().getByRole('textbox', { name: 'Title' })
    const sent = holdNext()
    act(() => field.focus())
    fireEvent.change(field, { target: { value: 'Put back' } })
    act(() => field.blur())
    await sent.fail()
    act(() => field.focus())
    act(() => field.blur())
    act(() => ui.clearSelection())
    await act(later)
    nothingOffered()
  })

  it.each([
    ['Card title', 'c1', 'title', 'Title', { key: 'Enter' }],
    ['Card summary', 'c1', 'summary', 'Summary', { key: 'Enter', metaKey: true }],
    ['Frame title', 'f1', 'title', 'Frame title', { key: 'Enter' }],
  ] as const)('%s: Esc closes the editor and offers them; Esc in any other editor says nothing', async (_name, id, field, label, key) => {
    render(<BoardView />)
    act(() => ui.edit(id, field))
    typeInto(label, 'Never sent', { key: 'Escape' })
    await act(later)
    nothingOffered()
    const sent = holdNext()
    act(() => ui.edit(id, field))
    typeInto(label, 'Put back', key)
    await sent.fail()
    fireEvent.keyDown(screen.getByRole('textbox', { name: label }), { key: 'Escape' })
    await act(later)
    expect(screen.queryByRole('textbox', { name: label })).toBeNull()
    expect(offered()).toBe('Put back')
  })

  it.each(['Title', 'Summary'])('inspector %s: Esc offers them', async (label) => {
    render(<BoardView />)
    act(() => ui.select(['c1']))
    const field = inspector().getByRole('textbox', { name: label })
    const sent = holdNext()
    act(() => field.focus())
    fireEvent.change(field, { target: { value: 'Put back' } })
    act(() => field.blur())
    await sent.fail()
    act(() => field.focus())
    fireEvent.keyDown(field, { key: 'Escape' })
    await act(later)
    expect(field).not.toHaveValue('Put back')
    expect(offered()).toBe('Put back')
  })
})

describe('an editor that opens again takes the keyboard only when nothing in particular has it', () => {
  /** Types a title for c1, leaves the editor for `to`, and lets the save fail. */
  const leaveFor = async (to: () => HTMLElement | null) => {
    const sent = holdNext()
    act(() => ui.edit('c1', 'title'))
    fireEvent.change(screen.getByRole('textbox', { name: 'Title' }), { target: { value: 'Put back' } })
    const target = to()
    act(() => (target ? target.focus() : (document.activeElement as HTMLElement).blur()))
    await sent.fail()
    expect(inCard().getByRole('textbox', { name: 'Title' })).toHaveValue('Put back')
    return target
  }
  const node = (id: string) => document.querySelector<HTMLElement>(`.react-flow__node-card[data-id="${id}"]`)!
  const button = (name: string | RegExp) => screen.getByRole('button', { name })

  it.each([
    ['nothing', () => null],
    ['the Board', () => screen.getByTestId('board')],
    ['its own Card', () => node('c1')],
  ])('%s has it: the editor takes it', async (_who, to) => {
    render(<BoardView />)
    await leaveFor(to)
    expect(inCard().getByRole('textbox', { name: 'Title' })).toHaveFocus()
  })

  it('a button has it: it stays there, and nothing is sent again by moving on', async () => {
    render(<BoardView />)
    const target = await leaveFor(() => button('Zoom in'))
    expect(target).toHaveFocus()
    for (const next of ['Zoom out', '+ Card', '+ Frame']) act(() => button(next).focus())
    await act(later)
    expect(button('+ Frame')).toHaveFocus()
    expect(submit).toHaveBeenCalledTimes(1)
    expect(inCard().getByRole('textbox', { name: 'Title' })).toHaveValue('Put back')
  })

  it('another Card has it: it stays there; Enter on the Card of the editor goes into it, words and all', async () => {
    render(<BoardView />)
    expect(await leaveFor(() => node('c2'))).toHaveFocus()
    act(() => ui.select(['c1']))
    act(() => node('c1').focus())
    fireEvent.keyDown(node('c1'), { key: 'Enter' })
    expect(inCard().getByRole('textbox', { name: 'Title' })).toHaveFocus()
    expect(inCard().getByRole('textbox', { name: 'Title' })).toHaveValue('Put back')
  })

  it('an open menu or dialog has it: it stays open', async () => {
    render(<BoardView />)
    const item = await leaveFor(() => {
      fireEvent.click(button(/^BibTeX/))
      return screen.getByRole('menuitem', { name: 'Import BibTeX…' })
    })
    expect(item).toBeInTheDocument()
    expect(item).toHaveFocus()
    act(() => ui.stopEditing('c1'))
    await act(later)
    act(() => toasts.clear())

    await leaveFor(() => {
      fireEvent.click(button(/^BibTeX/))
      fireEvent.click(screen.getByRole('menuitem', { name: 'Import BibTeX…' }))
      ;(document.activeElement as HTMLElement).blur() // a press on the dialog's own text leaves the focus nowhere
      return null
    })
    expect(screen.getByRole('dialog')).toBeInTheDocument()
    expect(document.body).toHaveFocus()
  })
})

describe('a field opened while someone else changes the same words', () => {
  const THEIRS = 'Renamed by Ana'
  beforeEach(() => {
    boardStore.setState({
      cards: [card('c1', 'Surface code basics', { summary: 'On a lattice.' }), card('c2', 'MWPM decoder', { x: 300 })],
      connections: [{ id: 'k1', from: 'c1', to: 'c2', kind: 'related', label: 'builds on' }],
    })
    render(<BoardView />)
  })
  const theyChange = () =>
    act(() =>
      boardStore.setState((s) => ({
        cards: s.cards.map((c) => (c.id === 'c1' ? { ...c, title: THEIRS, summary: THEIRS } : c)),
        frames: s.frames.map((f) => ({ ...f, title: THEIRS })),
        connections: s.connections.map((k) => ({ ...k, label: THEIRS })),
      })),
    )
  const inspected = (name: string) => () => {
    act(() => ui.select(['c1']))
    if (name === 'Label') fireEvent.click(screen.getByRole('button', { name: 'Edit the Connection to MWPM decoder' }))
    const field = within(screen.getByTestId('inspector')).getByRole('textbox', { name })
    act(() => field.focus())
    return field
  }
  const inPlace = (id: string, field: 'title' | 'summary', name: string) => () => {
    act(() => ui.edit(id, field))
    return screen.getByRole('textbox', { name })
  }
  const inPopover = () => {
    act(() => ui.select(['k1']))
    const field = screen.getByRole('textbox', { name: 'Label' })
    act(() => field.focus())
    return field
  }
  const KINDS: [string, () => HTMLElement][] = [
    ['inspector title', inspected('Title')],
    ['inspector summary', inspected('Summary')],
    ['Connection label in the inspector', inspected('Label')],
    ['Connection label in the popover', inPopover],
    ['Card title in place', inPlace('c1', 'title', 'Title')],
    ['Card summary in place', inPlace('c1', 'summary', 'Summary')],
    ['Frame title in place', inPlace('f1', 'title', 'Frame title')],
  ]

  it.each(KINDS)('%s: left without typing, it sends nothing', (_kind, openField) => {
    const field = openField()
    theyChange()
    act(() => field.blur())
    expect(submit).not.toHaveBeenCalled()
  })

  it.each(KINDS)('%s: what was typed is sent, as ever', (_kind, openField) => {
    const field = openField()
    theyChange()
    fireEvent.change(field, { target: { value: 'Mine' } })
    act(() => field.blur())
    expect(submit).toHaveBeenCalledTimes(1)
  })

  it.each([KINDS[0]!, KINDS[4]!])('%s: words put back after a failure count as typed', async (_kind, openField) => {
    const sent = holdNext()
    const field = openField()
    fireEvent.change(field, { target: { value: 'Mine' } })
    act(() => field.blur())
    await sent.fail()
    theyChange()
    const again = screen.getAllByRole('textbox', { name: 'Title' }).find((f) => (f as HTMLInputElement).value === 'Mine')!
    act(() => again.focus())
    act(() => again.blur())
    expect(submit).toHaveBeenCalledTimes(2)
    expect(submit.mock.calls[1]).toEqual(submit.mock.calls[0])
  })
})
