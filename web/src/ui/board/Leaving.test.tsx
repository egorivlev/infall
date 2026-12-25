// The page goes away with an editor of the Board open: what leaving that editor saves is saved then too, by a request
// that may outlive the page (ui/DESIGN.md, "Leaving the page"). Against the real data layer and the fake server; what
// makes the browser ask is tested in page/Leaving.test.tsx.
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { board, ops } from '../../lib'
import { membersStore } from '../../lib/people'
import { sessionStore } from '../../lib/session-store'
import { FakeServer, FakeSocket, ME, OTHER, settle } from '../../lib/testing'
import { BoardView } from './index'
import { toasts } from './toastStore'
import { ui } from './uiStore'

vi.mock('./useZoomLevel', () => ({ useZoomLevel: () => 'full' }))

vi.hoisted(() => void ((globalThis as { infallDesktop?: unknown }).infallDesktop = {}))

let server: FakeServer
const fetched = vi.fn<(path: string, init?: RequestInit) => Promise<Response>>()
const flush = () => act(async () => settle())
const sent = () =>
  fetched.mock.calls
    .filter(([path]) => String(path).endsWith('/ops'))
    .map(([, init]) => ({ ops: (JSON.parse(String(init?.body)) as { ops: unknown[] }).ops, keepalive: init?.keepalive ?? false }))
const asks = () => {
  const e = new Event('beforeunload', { cancelable: true })
  act(() => void window.dispatchEvent(e))
  return e.defaultPrevented
}
const leave = async () => {
  act(() => void window.dispatchEvent(new Event('pagehide')))
  await flush()
}

beforeAll(() => {
  class RO {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  vi.stubGlobal('ResizeObserver', RO)
})
beforeEach(async () => {
  server = new FakeServer()
  server.members = [ME, OTHER]
  server.commit(
    [
      ops.createCard({ id: 'a', x: 0, y: 0, title: 'Axions', summary: 'Light' }),
      ops.createCard({ id: 'b', x: 300, y: 0, title: 'Bosons' }),
      ops.createFrame({ id: 'f', x: -40, y: -40, w: 700, h: 300, title: 'Fields' }),
      ops.createConnection({ id: 'k', from: 'a', to: 'b', kind: 'related' }),
    ],
    OTHER.id,
  )
  FakeSocket.all = []
  fetched.mockReset()
  fetched.mockImplementation((path, init) => server.fetch(path, init))
  vi.stubGlobal('fetch', fetched)
  vi.stubGlobal('WebSocket', FakeSocket)
  sessionStore.setState({ status: 'signed_in', member: ME }, true)
  membersStore.setState({ members: [ME, OTHER] })
  await act(async () => board.open())
  const ws = FakeSocket.last()
  act(() => {
    ws.open()
    ws.receive({ type: 'subscribed', branch: 'main-id', seq: server.seq })
  })
  render(<BoardView />)
  await flush()
})
afterEach(async () => {
  cleanup()
  await flush()
  // An editor left with words offers them in a toast a moment later: not in the next test.
  await act(() => new Promise<void>((done) => setTimeout(done, 5)))
  act(() => {
    toasts.clear()
    ui.reset()
    board.close()
    sessionStore.setState({ status: 'signed_out' }, true)
  })
})

describe('leaving the page with an editor open', () => {
  it.each([
    ['the title of a Card', () => ui.edit('a', 'title'), 'Title', ops.setText('a', 'title', 'Rewritten')],
    ['the summary of a Card', () => ui.edit('a', 'summary'), 'Summary', ops.setText('a', 'summary', 'Rewritten')],
    ['the title of a Frame', () => ui.edit('f', 'title'), 'Frame title', ops.setText('f', 'title', 'Rewritten')],
  ])('on the Board: %s', async (_, edit, name, op) => {
    act(edit)
    const field = screen.getByRole('textbox', { name })
    expect(asks()).toBe(false)
    fireEvent.input(field, { target: { value: 'Rewritten' } })
    expect(asks()).toBe(false)
    await leave()
    expect(sent()).toEqual([{ ops: [op], keepalive: true }])
  })

  it.each([
    ['the title', 'Title', ops.setText('a', 'title', 'Rewritten')],
    ['the summary', 'Summary', ops.setText('a', 'summary', 'Rewritten')],
  ])('in the inspector: %s', async (_, name, op) => {
    act(() => ui.select(['a']))
    const field = screen.getByRole('textbox', { name })
    fireEvent.focus(field)
    expect(asks()).toBe(false)
    fireEvent.change(field, { target: { value: 'Rewritten' } })
    expect(asks()).toBe(false)
    await leave()
    expect(sent()).toEqual([{ ops: [op], keepalive: true }])
  })

  it('the label of a Connection', async () => {
    act(() => ui.select(['a']))
    fireEvent.click(screen.getByRole('button', { name: /^Edit.*Bosons/ }))
    const field = screen.getByRole('textbox', { name: 'Label' })
    fireEvent.focus(field)
    fireEvent.change(field, { target: { value: 'couples to' } })
    expect(asks()).toBe(false)
    await leave()
    expect(sent()).toEqual([{ ops: [ops.setText('k', 'label', 'couples to')], keepalive: true }])
  })

  it('emptied to write it anew: it is not saved as empty, on the Board or in the inspector', async () => {
    act(() => ui.edit('a', 'summary'))
    fireEvent.input(screen.getByRole('textbox', { name: 'Summary' }), { target: { value: '' } })
    expect(asks()).toBe(false)
    await leave()
    expect(sent()).toEqual([])
    act(() => ui.stopEditing('a'))
    act(() => ui.select(['a']))
    const field = screen.getByRole('textbox', { name: 'Summary' })
    fireEvent.focus(field)
    fireEvent.change(field, { target: { value: ' ' } })
    expect(asks()).toBe(false)
    await leave()
    expect(sent()).toEqual([])
    expect(field).toHaveValue(' ')
  })

  it('opened and not typed in: nothing is sent', async () => {
    act(() => ui.edit('a', 'title'))
    await leave()
    expect(sent()).toEqual([])
  })

  it('words of the inspector that failed to be saved are asked about', async () => {
    server.failNext = { status: 500, code: 'internal' }
    act(() => ui.select(['a']))
    const field = screen.getByRole('textbox', { name: 'Title' })
    fireEvent.focus(field)
    fireEvent.change(field, { target: { value: 'Rewritten' } })
    fireEvent.blur(field)
    await flush()
    await act(() => new Promise<void>((done) => setTimeout(done, 5)))
    expect(field).toHaveValue('Rewritten')
    expect(asks()).toBe(true)
  })

  it('words of the Board that failed to be saved are asked about', async () => {
    server.failNext = { status: 500, code: 'internal' }
    act(() => ui.edit('a', 'title'))
    fireEvent.input(screen.getByRole('textbox', { name: 'Title' }), { target: { value: 'Rewritten' } })
    fireEvent.keyDown(screen.getByRole('textbox', { name: 'Title' }), { key: 'Enter' })
    await flush()
    await act(() => new Promise<void>((done) => setTimeout(done, 5)))
    expect(screen.getByRole('textbox', { name: 'Title' })).toHaveValue('Rewritten')
    expect(asks()).toBe(true)
  })
})

describe('the desktop app, before it closes the window', () => {
  const lost = async () => {
    let said: { lost: boolean } | undefined
    await act(async () => void (said = await window.__infallUnsent!.leave()))
    return said!.lost
  }

  it('a field of the inspector is saved and left; typed in again, it is a field like any other', async () => {
    act(() => ui.select(['a']))
    const field = screen.getByRole('textbox', { name: 'Title' })
    act(() => field.focus())
    fireEvent.change(field, { target: { value: 'Rewritten' } })
    expect(await lost()).toBe(false)
    expect(sent().map((r) => r.ops)).toEqual([[ops.setText('a', 'title', 'Rewritten')]])
    expect(field).not.toHaveFocus()
    act(() => field.focus())
    fireEvent.change(field, { target: { value: 'Rewritten twice' } })
    expect(asks()).toBe(false)
  })

  const move = () => {
    act(() => ui.select(['a']))
    act(() => document.querySelector<HTMLElement>('.react-flow__node[data-id="a"]')!.focus())
    fireEvent.keyDown(document.activeElement!, { key: 'ArrowRight' })
    expect(sent()).toEqual([])
  }

  it('a Card just moved with the arrow keys is lost without a connection', async () => {
    move()
    act(() => FakeSocket.last().drop())
    expect(await lost()).toBe(true)
  })

  it('a Card just moved with the arrow keys is moved', async () => {
    move()
    expect(await lost()).toBe(false)
    expect(sent().map((r) => r.ops)).toEqual([ops.move('a', 8, 0)])
  })
})
