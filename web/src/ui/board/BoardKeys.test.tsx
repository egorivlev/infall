// The Board's keys act from the Board and from the Cards and Frames on it, never from the controls around it
// (ui/DESIGN.md, "Board", Keyboard). Dialogs are drawn elsewhere, but React hands their keys to the Board too.
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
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

const { ops } = await import('../../lib')
const { BoardView } = await import('./index')
const { toasts } = await import('./toastStore')
const { ui, useBoardUi } = await import('./uiStore')
const { pagePanel, usePagePanel } = await import('../bridge')
const { card } = await import('../history/testkit')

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
  fake.boardStore.setState({
    cards: [card('c1', 'Surface code basics'), card('c2', 'MWPM decoder', { x: 300 }), card('c3', 'Toric code', { x: 600 })],
  })
})
afterEach(() => {
  cleanup()
  act(() => {
    toasts.clear()
    ui.reset()
    pagePanel.close()
  })
})

const node = (id: string) => document.querySelector<HTMLElement>(`.react-flow__node-card[data-id="${id}"]`)!
const button = (name: string | RegExp) => screen.getByRole('button', { name })

type User = ReturnType<typeof userEvent.setup>
const openMenu = async (user: User, name: RegExp, item: string) => {
  await user.click(button(name))
  return screen.getByRole('menuitem', { name: item })
}
const openDialog = async (user: User, menu: RegExp, item: string) => {
  await user.click(await openMenu(user, menu, item))
  return within(await screen.findByRole('dialog'))
}

const PLACES: [string, (user: User) => Promise<HTMLElement>][] = [
  ['a toolbar button', async () => button('+ Frame')],
  ['an open toolbar menu', (user) => openMenu(user, /^BibTeX/, 'Import BibTeX…')],
  ['the zoom control', async () => button('Zoom in')],
  ['the Import BibTeX dialog', async (user) => (await openDialog(user, /^BibTeX/, 'Import BibTeX…')).getByRole('button', { name: 'Cancel' })],
  ['the Export dialog', async (user) => (await openDialog(user, /^Export the Board/, 'Board as SVG…')).getByRole('button', { name: 'Cancel' })],
]

describe.each(PLACES)('with focus on %s', (_name, find) => {
  const start = async () => {
    const user = userEvent.setup()
    render(<BoardView />)
    act(() => ui.select(['c1']))
    const at = await find(user)
    act(() => at.focus())
    expect(at).toHaveFocus()
    return { user, at }
  }

  it('Enter presses the button there and opens no title editor', async () => {
    const { user, at } = await start()
    const pressed = vi.fn()
    at.addEventListener('click', pressed)
    await user.keyboard('{Enter}')
    expect(pressed).toHaveBeenCalledTimes(1)
    expect(useBoardUi.getState().editing?.id).not.toBe('c1')
  })

  it('no other key deletes, moves, selects or opens a Card', async () => {
    const { user } = await start()
    await user.keyboard('{Delete}{Backspace}{ArrowRight}{ArrowDown}{Shift>}{ArrowUp}{/Shift}o{Control>}a{/Control}')
    expect(submit).not.toHaveBeenCalled()
    expect(useBoardUi.getState().transient.size).toBe(0)
    expect([...useBoardUi.getState().selected]).toEqual(['c1'])
    expect(usePagePanel.getState().cardId).toBeNull()
  })

  it('Tab goes on to the next control, not to a Card', async () => {
    const { user, at } = await start()
    await user.tab()
    expect(at).not.toHaveFocus()
    expect(document.activeElement?.closest('.react-flow')).toBeNull()
    expect([...useBoardUi.getState().selected]).toEqual(['c1'])
  })
})

describe('with focus on the Board or on something on it', () => {
  it('Tab goes through the Cards in reading order and then on to the toolbar', async () => {
    const user = userEvent.setup()
    render(<BoardView />)
    act(() => screen.getByTestId('board').focus())
    for (const id of ['c1', 'c2', 'c3']) {
      await user.tab()
      expect(node(id)).toHaveFocus()
      expect([...useBoardUi.getState().selected]).toEqual([id])
    }
    await user.tab({ shift: true })
    expect(node('c2')).toHaveFocus()
    await user.tab()
    await user.tab() // past the last Card: its own status button, then the toolbar
    await user.tab()
    expect(button('+ Card')).toHaveFocus()
    await user.tab()
    expect(button('+ Frame')).toHaveFocus()
  })

  it('Enter, Delete and O act on the selected Card, from the Card and from the Board', async () => {
    const user = userEvent.setup()
    render(<BoardView />)
    act(() => ui.select(['c1']))
    act(() => node('c1').focus())
    await user.keyboard('{Enter}')
    expect(useBoardUi.getState().editing).toMatchObject({ id: 'c1', field: 'title' })
    await user.keyboard('{Escape}')
    expect(node('c1')).toHaveFocus()
    await user.keyboard('{Delete}')
    expect(submit).toHaveBeenCalledWith([ops.remove('c1')])
    expect(screen.getByTestId('board')).toHaveFocus()
    act(() => ui.select(['c2']))
    await user.keyboard('o')
    expect(usePagePanel.getState().cardId).toBe('c2')
  })

  it('Enter on the status button of a Card opens its menu, not the title editor', async () => {
    const user = userEvent.setup()
    render(<BoardView />)
    act(() => ui.select(['c1']))
    act(() => button(/Change status/).focus())
    await user.keyboard('{Enter}')
    expect(screen.getByRole('menu', { name: 'Status' })).toBeInTheDocument()
    expect(useBoardUi.getState().editing).toBeNull()
  })

  it('Esc clears the selection, also from the toolbar and the zoom control', async () => {
    const user = userEvent.setup()
    render(<BoardView />)
    for (const at of [() => node('c1'), () => screen.getByTestId('board'), () => button('+ Card'), () => button('Zoom in')]) {
      act(() => ui.select(['c1']))
      act(() => at().focus())
      await user.keyboard('{Escape}')
      expect(useBoardUi.getState().selected.size).toBe(0)
    }
  })

  it('Esc closes a toolbar menu or a dialog and leaves the selection alone', async () => {
    const user = userEvent.setup()
    render(<BoardView />)
    act(() => ui.select(['c1']))
    await openMenu(user, /^BibTeX/, 'Import BibTeX…')
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('menu')).toBeNull()
    await openDialog(user, /^BibTeX/, 'Import BibTeX…')
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('dialog')).toBeNull()
    expect([...useBoardUi.getState().selected]).toEqual(['c1'])
  })
})

describe('focus is never left nowhere', () => {
  const start = async () => {
    const user = userEvent.setup()
    render(<BoardView />)
    act(() => ui.select(['c2']))
    return user
  }
  const status = () => button(/Change status/)

  it.each([
    ['choosing a status', '{ArrowDown}{Enter}'],
    ['choosing the status it has', '{Enter}'],
    ['Esc', '{Escape}'],
  ])('a Card’s status menu, closed by %s: focus is on the Card', async (_how, keys) => {
    const user = await start()
    act(() => status().focus())
    await user.keyboard('{Enter}')
    expect(screen.getByRole('menu', { name: 'Status' })).toBeInTheDocument()
    await user.keyboard(keys)
    expect(screen.queryByRole('menu')).toBeNull()
    expect(node('c2')).toHaveFocus()
    expect([...useBoardUi.getState().selected]).toEqual(['c2'])
  })

  it('a Card’s status menu, closed by its button: focus is on the Card', async () => {
    await start()
    act(() => status().focus())
    fireEvent.click(status()) // user.click trips d3-drag here: jsdom gives its mouse events no window
    act(() => status().focus())
    fireEvent.click(status())
    expect(screen.queryByRole('menu')).toBeNull()
    expect(node('c2')).toHaveFocus()
  })

  it('a Card deleted by someone else under its status menu: focus is on the Board', async () => {
    const user = await start()
    act(() => status().focus())
    await user.keyboard('{Enter}')
    await act(async () => fake.boardStore.setState({ cards: [card('c1', 'Surface code basics')] }))
    expect(screen.getByTestId('board')).toHaveFocus()
  })

  it('the inspector closed by ×: focus is on its Card', async () => {
    const user = await start()
    act(() => button('Close').focus())
    await user.keyboard('{Enter}')
    expect(screen.queryByTestId('inspector')).toBeNull()
    expect(node('c2')).toHaveFocus()
  })

  it('“Delete Card” in the inspector: focus is on the Board', async () => {
    const user = await start()
    submit.mockImplementation(async () => fake.boardStore.setState({ cards: [card('c1', 'Surface code basics')] }))
    act(() => button('Delete Card').focus())
    await user.keyboard('{Enter}')
    expect(submit).toHaveBeenCalledWith([ops.remove('c2')])
    expect(screen.getByTestId('board')).toHaveFocus()
  })
})
