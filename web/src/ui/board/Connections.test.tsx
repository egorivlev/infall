// Connections from the keyboard, in the inspector (ui/DESIGN.md, "Board", Interactions): making, changing and
// deleting one, with real key presses on the mounted Board, the real data layer and the fake server.
import { act, cleanup, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { board, ops, undo } from '../../lib'
import { membersStore } from '../../lib/people'
import { sessionStore } from '../../lib/session-store'
import { FakeServer, FakeSocket, GUEST, ME, OTHER, settle } from '../../lib/testing'
import type { Member } from '../../lib'
import { UndoKeys } from '../shell/UndoKeys'
import { BoardView } from './index'
import { toasts } from './toastStore'
import { ui } from './uiStore'

vi.mock('./useZoomLevel', () => ({ useZoomLevel: () => 'full' }))

let server: FakeServer
let ws: FakeSocket
let user: ReturnType<typeof userEvent.setup>

const flush = () => act(async () => settle())
const keys = async (text: string) => {
  await user.keyboard(text)
  await flush()
}
const node = (id: string) => document.querySelector<HTMLElement>(`.react-flow__node[data-id="${id}"]`)!
const inspector = () => within(screen.getByTestId('inspector'))
const connectButton = () => inspector().getByRole('button', { name: 'Connect to a Card…' })
const editButton = (to: string) => inspector().getByRole('button', { name: `Edit the Connection to ${to}` })
const jumps = () => [...document.querySelectorAll('.qb-inspector__conn')].map((b) => b.textContent)
const kind = (name: string) => inspector().getByRole('radio', { name })
const label = () => inspector().getByRole('textbox', { name: 'Label' })
const options = () => inspector().getAllByRole('option').map((o) => o.textContent)
/** The Connections the server has, as "from kind to label". */
const kept = () =>
  Object.values(server.entities)
    .filter((e) => e!.kind === 'Connection' && !e!.deleted)
    .map((e) => {
      const f = e!.fields as Record<string, { Ref?: string; Text?: string } | undefined>
      return [f.from?.Ref, f.kind?.Text ?? 'related', f.to?.Ref, f.label?.Text ?? ''].join(' ').trim()
    })
const undoOnce = async () => {
  await act(async () => void (await undo.undo()))
  await flush()
}

async function openAs(member: Member) {
  sessionStore.setState({ status: 'signed_in', member }, true)
  server.actor = member
  await act(async () => board.open())
  ws = FakeSocket.last()
  act(() => {
    ws.open()
    ws.receive({ type: 'subscribed', branch: 'main-id', seq: server.seq })
  })
  render(
    <>
      <UndoKeys />
      <BoardView />
    </>,
  )
  await flush()
}

beforeAll(() => {
  class RO {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  vi.stubGlobal('ResizeObserver', RO)
  Object.defineProperty(window.navigator, 'platform', { configurable: true, value: 'Linux x86_64' })
})
beforeEach(() => {
  user = userEvent.setup()
  server = new FakeServer()
  server.members = [ME, OTHER]
  server.commit(
    [
      ops.createCard({ id: 'a', x: 0, y: 0, title: 'Axions' }),
      ops.createCard({ id: 'b', x: 300, y: 0, title: 'Bosons' }),
      ops.createCard({ id: 'd', x: 600, y: 0, title: 'Dark matter' }),
      ops.createCard({ id: 'c', x: 900, y: 0, title: 'Cold dark matter' }),
    ],
    OTHER.id,
  )
  FakeSocket.all = []
  vi.stubGlobal('fetch', server.fetch)
  vi.stubGlobal('WebSocket', FakeSocket)
  membersStore.setState({ members: [ME, OTHER] })
})
afterEach(async () => {
  cleanup()
  await flush()
  act(() => {
    toasts.clear()
    ui.reset()
    board.close()
    sessionStore.setState({ status: 'signed_out' }, true)
  })
})

const onCard = async (id: string) => {
  await openAs(ME)
  act(() => ui.select([id]))
  act(() => node(id).focus())
}
const connected = (...list: Parameters<typeof ops.createConnection>[0][]) => server.commit(list.map((c) => ops.createConnection(c)), OTHER.id)

describe('making a Connection', () => {
  it('is within reach of the keyboard from the selected Card', async () => {
    await onCard('b')
    await keys('{Enter}') // the title editor; Tab leaves it for the controls around the Board
    for (let i = 0; i < 30 && document.activeElement !== connectButton(); i++) await user.tab()
    expect(connectButton()).toHaveFocus()
    expect(inspector().getByRole('textbox', { name: 'Title' })).toHaveValue('Bosons')
    expect(server.requests.filter((r) => r.path.endsWith('/ops'))).toEqual([])
  })

  it('search by title, arrows, Enter: a Related Connection, one step, open for editing with focus on its kind', async () => {
    await onCard('a')
    act(() => connectButton().focus())
    await keys('{Enter}')
    expect(inspector().getByRole('combobox', { name: 'Card to connect to' })).toHaveFocus()
    expect(options()).toEqual(['Bosons', 'Cold dark matter', 'Dark matter']) // every other Card, by title
    await keys('dark')
    expect(options()).toEqual(['Cold dark matter', 'Dark matter'])
    await keys('{ArrowDown}')
    expect(inspector().getByRole('option', { selected: true })).toHaveTextContent('Dark matter')
    await keys('{Enter}')
    expect(kept()).toEqual(['a related d'])
    expect(undo.current().undo).toBe('Connect Axions → Dark matter')
    expect(jumps()).toEqual(['—Dark matter'])
    expect(kind('Related')).toBeChecked()
    expect(kind('Related')).toHaveFocus()

    await undoOnce()
    expect(kept()).toEqual([])
    expect(connectButton()).toHaveFocus() // what had the focus is gone
  })

  it('↑ goes round to the last Card', async () => {
    await onCard('a')
    act(() => connectButton().focus())
    await keys('{Enter}{ArrowUp}{Enter}')
    expect(kept()).toEqual(['a related d'])
  })

  it('Esc returns to the button and makes nothing', async () => {
    await onCard('a')
    act(() => connectButton().focus())
    await keys('{Enter}bos{Escape}')
    expect(inspector().queryByRole('combobox')).toBeNull()
    expect(connectButton()).toHaveFocus()
    expect(kept()).toEqual([])
  })

  it('leaving the search closes it', async () => {
    await onCard('a')
    act(() => connectButton().focus())
    await keys('{Enter}')
    await user.tab()
    expect(connectButton()).toBeInTheDocument()
    expect(inspector().getByRole('button', { name: 'Delete Card' })).toHaveFocus()
  })

  it('says when no Card matches, and Enter then does nothing', async () => {
    await onCard('a')
    act(() => connectButton().focus())
    await keys('{Enter}zzz')
    expect(inspector().getByText('No Cards match.')).toBeInTheDocument()
    await keys('{Enter}')
    expect(kept()).toEqual([])
  })

  it('says so when it could not be sent, and focus is on the button again', async () => {
    await onCard('a')
    server.failNext = { status: 500, code: 'http_500' }
    act(() => connectButton().focus())
    await keys('{Enter}{Enter}')
    expect(screen.getByTestId('toast')).toHaveTextContent('That Change was not saved.')
    expect(jumps()).toEqual([])
    expect(connectButton()).toHaveFocus()
  })
})

describe('changing a Connection', () => {
  beforeEach(() => connected({ id: 'k1', from: 'a', to: 'b' }, { id: 'k2', from: 'a', to: 'c' }, { id: 'k3', from: 'd', to: 'a' }))

  it('Edit opens the kinds, the Label and Delete Connection in place; each change is a step of its own', async () => {
    await onCard('a')
    act(() => editButton('Bosons').focus())
    expect(editButton('Bosons')).toHaveAttribute('aria-expanded', 'false')
    await keys('{Enter}')
    expect(editButton('Bosons')).toHaveAttribute('aria-expanded', 'true')
    expect(kind('Related')).toHaveFocus()

    await keys('{ArrowRight}')
    expect(kind('Directed')).toHaveFocus()
    expect(kept()[0]).toBe('a related b') // moving is not choosing
    await keys('{Enter}')
    expect(kept()[0]).toBe('a directed b')
    expect(undo.current().undo).toBe('Mark Axions → Bosons as directed')

    await user.tab()
    expect(label()).toHaveFocus()
    await keys('decays to{Enter}')
    expect(kept()[0]).toBe('a directed b decays to')
    expect(undo.current().undo).toBe('Label Axions → Bosons: decays to')
    expect(inspector().queryByRole('radio', { name: 'Directed' })).toBeNull()
    expect(editButton('Bosons')).toHaveFocus()

    await undoOnce()
    expect(kept()[0]).toBe('a directed b')
    await undoOnce()
    expect(kept()[0]).toBe('a related b')
  })

  it('Esc closes it and returns to Edit; from the Label it drops what was typed', async () => {
    await onCard('a')
    act(() => editButton('Bosons').focus())
    await keys('{Enter}{Escape}')
    expect(editButton('Bosons')).toHaveFocus()
    expect(editButton('Bosons')).toHaveAttribute('aria-expanded', 'false')
    await keys('{Enter}')
    act(() => label().focus())
    await keys('never mind{Escape}')
    expect(editButton('Bosons')).toHaveFocus()
    expect(kept()[0]).toBe('a related b')
    expect(screen.queryByTestId('toast')).toBeNull()
  })

  it('each row still jumps to its other Card, with the focus', async () => {
    await onCard('a')
    act(() => inspector().getByRole('button', { name: /^Bosons/ }).focus())
    await keys('{Enter}')
    expect(inspector().getByRole('textbox', { name: 'Title' })).toHaveValue('Bosons')
    expect(node('b')).toHaveFocus()
  })
})

describe('deleting a Connection', () => {
  const remove = async (to: string) => {
    act(() => editButton(to).focus())
    await keys('{Enter}')
    act(() => inspector().getByRole('button', { name: 'Delete Connection' }).focus())
    await keys('{Enter}')
  }

  it('goes on to the next Connection, then the one before, then the button; each is one step', async () => {
    connected({ id: 'k1', from: 'a', to: 'b' }, { id: 'k2', from: 'a', to: 'c' }, { id: 'k3', from: 'd', to: 'a' })
    await onCard('a')
    await remove('Cold dark matter')
    expect(kept()).toEqual(['a related b', 'd related a'])
    expect(editButton('Dark matter')).toHaveFocus()
    expect(undo.current().undo).toBe('Disconnect Axions → Cold dark matter')
    await remove('Dark matter')
    expect(editButton('Bosons')).toHaveFocus()
    await remove('Bosons')
    expect(kept()).toEqual([])
    expect(connectButton()).toHaveFocus()
    await undoOnce()
    expect(kept()).toEqual(['a related b'])
    expect(connectButton()).toHaveFocus()
  })

  it('by someone else while it is being edited: focus goes to the button', async () => {
    connected({ id: 'k1', from: 'a', to: 'b' })
    await onCard('a')
    act(() => editButton('Bosons').focus())
    await keys('{Enter}')
    act(() => ws.receive(server.external([ops.remove('k1')], OTHER.id)))
    await flush()
    expect(jumps()).toEqual([])
    expect(connectButton()).toHaveFocus()
  })

  it('from the popover on its line: focus goes to the Board', async () => {
    connected({ id: 'k1', from: 'a', to: 'b' })
    await openAs(ME)
    act(() => ui.select(['k1']))
    act(() => screen.getByRole('button', { name: 'Delete Connection' }).focus())
    await keys('{Enter}')
    expect(kept()).toEqual([])
    expect(screen.getByTestId('board')).toHaveFocus()
  })
})

describe('read-only', () => {
  it('a Guest sees the Connections and jumps along them, and no more', async () => {
    connected({ id: 'k1', from: 'a', to: 'b', label: 'decays to' })
    await openAs(GUEST)
    act(() => ui.select(['a']))
    expect(jumps()).toEqual(['—Bosonsdecays to'])
    expect(inspector().queryByRole('button', { name: /^Edit/ })).toBeNull()
    expect(inspector().queryByRole('button', { name: /Connect to/ })).toBeNull()
  })
})
