// A run of arrow presses on the same selection is one step of Undo and one request (docs/specs/undo.md decision 3):
// the mounted Board against the real data layer and the fake server.
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { board, ops, undo } from '../../lib'
import { membersStore } from '../../lib/people'
import { request, whileLeaving } from '../../lib/http'
import { sessionStore } from '../../lib/session-store'
import { FakeServer, FakeSocket, ME, OTHER, settle } from '../../lib/testing'
import { UndoKeys } from '../shell/UndoKeys'
import { BoardView } from './index'
import { HELD_MS, PAUSE_MS } from './arrowRun'
import { toasts } from './toastStore'
import { ui, useBoardUi } from './uiStore'

vi.mock('./useZoomLevel', () => ({ useZoomLevel: () => 'full' }))

let server: FakeServer
let ws: FakeSocket

const x = (id: string) => (server.entities[id]!.fields.x as { Float: number }).Float
const y = (id: string) => (server.entities[id]!.fields.y as { Float: number }).Float
const sent = () => server.requests.filter((r) => r.path.endsWith('/ops')).map((r) => (r.body as { ops: unknown[] }).ops)
const node = (id: string) => document.querySelector<HTMLElement>(`.react-flow__node[data-id="${id}"]`)!
const shownAt = (id: string) => /translate\(([-\d.]+)px, ?([-\d.]+)px\)/.exec(node(id).style.transform)!.slice(1).map(Number)
const steps = () => undo.current().undo

const flush = () => act(async () => settle())
const wait = async (ms: number) => {
  act(() => void vi.advanceTimersByTime(ms))
  await flush()
}
const down = (key: string, init: KeyboardEventInit = {}) => fireEvent.keyDown(document.activeElement!, { key, ...init })
const up = (key: string) => fireEvent.keyUp(document.activeElement!, { key })
const tap = (key: string, init: KeyboardEventInit = {}) => {
  down(key, init)
  up(key)
}
const pick = (...ids: string[]) => {
  act(() => ui.select(ids))
  act(() => node(ids[0]!).focus())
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
beforeEach(async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  server = new FakeServer()
  server.members = [ME, OTHER]
  server.commit(
    [
      ops.createCard({ id: 'a', x: 0, y: 0, title: 'Axions' }),
      ops.createCard({ id: 'b', x: 300, y: 0, title: 'Bosons' }),
      ops.createFrame({ id: 'f', x: -40, y: -40, w: 700, h: 300, title: 'Fields' }),
    ],
    OTHER.id,
  )
  FakeSocket.all = []
  vi.stubGlobal('fetch', server.fetch)
  vi.stubGlobal('WebSocket', FakeSocket)
  sessionStore.setState({ status: 'signed_in', member: ME }, true)
  membersStore.setState({ members: [ME, OTHER] })
  await act(async () => board.open())
  ws = FakeSocket.last()
  act(() => {
    ws.open()
    ws.receive({ type: 'subscribed', branch: 'main-id', seq: server.seq })
  })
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
  vi.useRealTimers()
})

const mount = () =>
  render(
    <>
      <UndoKeys />
      <BoardView />
    </>,
  )

describe('holding an arrow key', () => {
  it('moves the Card at once on screen, and sends one request that is one step', async () => {
    mount()
    pick('a')
    for (let i = 1; i <= 40; i++) {
      down('ArrowRight', { repeat: i > 1 })
      expect(shownAt('a')).toEqual([8 * i, 0])
    }
    await flush()
    expect(sent()).toEqual([])
    up('ArrowRight')
    await wait(PAUSE_MS)
    expect(sent()).toEqual([ops.move('a', 320, 0)])
    expect(shownAt('a')).toEqual([320, 0])
    expect(steps()).toBe('Move 1 Card')

    await act(async () => void (await undo.undo()))
    expect(x('a')).toBe(0)
    expect(steps()).toBeNull()
  })

  it('waits while the key is held, through the pause before it repeats', async () => {
    mount()
    pick('a')
    down('ArrowRight')
    await wait(HELD_MS - 1)
    expect(sent()).toEqual([])
    down('ArrowRight', { repeat: true })
    up('ArrowRight')
    await wait(PAUSE_MS)
    expect(sent()).toEqual([ops.move('a', 16, 0)])
  })

  it('is sent also when the release of the key was never seen', async () => {
    mount()
    pick('a')
    down('ArrowRight')
    await wait(HELD_MS)
    expect(sent()).toEqual([ops.move('a', 8, 0)])
  })
})

describe('a run of presses', () => {
  it('in any direction, with and without Shift, on several Cards and a Frame, is one step', async () => {
    mount()
    pick('a', 'b', 'f')
    tap('ArrowRight')
    await wait(PAUSE_MS - 1)
    tap('ArrowDown', { shiftKey: true })
    tap('ArrowDown')
    await wait(PAUSE_MS)
    expect(sent()).toHaveLength(1)
    expect([x('a'), y('a'), x('b'), y('b'), x('f'), y('f')]).toEqual([8, 32, 308, 32, -32, -8])
    await act(async () => void (await undo.undo()))
    expect([x('a'), y('a'), x('b'), y('b'), x('f'), y('f')]).toEqual([0, 0, 300, 0, -40, -40])
  })

  it('after a pause is a step of its own', async () => {
    mount()
    pick('a')
    tap('ArrowRight')
    await wait(PAUSE_MS)
    tap('ArrowRight')
    await wait(PAUSE_MS)
    expect(sent()).toEqual([ops.move('a', 8, 0), ops.move('a', 16, 0)])
    await act(async () => void (await undo.undo()))
    expect(x('a')).toBe(8)
  })

  it('that ends where it began sends nothing', async () => {
    mount()
    pick('a')
    tap('ArrowRight')
    tap('ArrowLeft')
    await wait(PAUSE_MS)
    expect(sent()).toEqual([])
    expect(steps()).toBeNull()
    expect(useBoardUi.getState().transient.size).toBe(0)
  })

  it('leaves out a Card someone else deleted meanwhile', async () => {
    mount()
    pick('a', 'b')
    tap('ArrowRight')
    act(() => ws.receive(server.external([ops.remove('b')], OTHER.id)))
    await wait(PAUSE_MS)
    expect(sent()).toEqual([ops.move('a', 8, 0)])
  })
})

describe('Alt with the arrows, on a Frame', () => {
  const w = () => (server.entities.f!.fields.w as { Float: number }).Float
  const h = () => (server.entities.f!.fields.h as { Float: number }).Float
  const size = () => [node('f').style.width, node('f').style.height]
  const alt = (key: string, init: KeyboardEventInit = {}) => tap(key, { altKey: true, ...init })

  it('moves its right and bottom edges, by 24 or with Shift by 8: one request, one step, and no Card moves', async () => {
    mount()
    pick('f')
    alt('ArrowRight')
    expect(size()).toEqual(['724px', '300px'])
    alt('ArrowDown', { shiftKey: true })
    expect(size()).toEqual(['724px', '308px'])
    alt('ArrowRight', { repeat: true })
    await flush()
    expect(sent()).toEqual([])
    await wait(PAUSE_MS)
    expect(sent()).toEqual([ops.resize('f', 748, 308)])
    expect([x('f'), y('f'), x('a'), y('a'), x('b'), y('b')]).toEqual([-40, -40, 0, 0, 300, 0])
    expect(steps()).toBe('Resize 1 Frame')
    await act(async () => void (await undo.undo()))
    expect([w(), h()]).toEqual([700, 300])
    expect(steps()).toBeNull()
  })

  it('stops at the smallest size the pointer allows, and leaves a smaller Frame as it is', async () => {
    mount()
    pick('f')
    for (let i = 0; i < 40; i++) {
      alt('ArrowLeft')
      alt('ArrowUp')
    }
    expect(size()).toEqual(['160px', '120px'])
    await wait(PAUSE_MS)
    expect([w(), h()]).toEqual([160, 120])
    act(() => ws.receive(server.external(ops.resize('f', 100, 90), OTHER.id)))
    alt('ArrowLeft')
    alt('ArrowUp')
    expect(size()).toEqual(['100px', '90px'])
    alt('ArrowRight')
    expect(size()).toEqual(['124px', '90px'])
  })

  it('goes on while Alt is let go and pressed again; the arrows alone are a step of their own', async () => {
    mount()
    pick('f')
    alt('ArrowRight')
    up('Alt')
    down('Alt', { altKey: true })
    alt('ArrowRight')
    expect(sent()).toEqual([])
    up('Alt')
    tap('ArrowRight')
    await flush()
    expect(sent()).toEqual([ops.resize('f', 748, 300)])
    down('Alt', { altKey: true }) // and Alt ends those
    await flush()
    expect(sent()).toEqual([ops.resize('f', 748, 300), ops.move('f', -32, -40)])
  })

  it('leaves the Cards selected with it where they are, and does nothing for Cards alone', async () => {
    mount()
    pick('a', 'f')
    alt('ArrowDown')
    expect(shownAt('a')).toEqual([0, 0])
    await wait(PAUSE_MS)
    expect(sent()).toEqual([ops.resize('f', 700, 324)])
    pick('a')
    alt('ArrowDown')
    await wait(PAUSE_MS)
    expect(sent()).toHaveLength(1)
  })

  it('is never Back in the browser there; with Ctrl or ⌘ too, or with nothing selected, it is not ours', async () => {
    mount()
    pick('f')
    expect(down('ArrowLeft', { altKey: true })).toBe(false)
    expect(down('ArrowLeft', { altKey: true, ctrlKey: true })).toBe(true)
    act(() => ui.clearSelection())
    expect(down('ArrowLeft', { altKey: true })).toBe(true)
    await wait(HELD_MS)
    expect(sent()).toEqual([ops.resize('f', 676, 300)])
  })

  it('is a word jump in a field: the Board does nothing', async () => {
    mount()
    pick('f')
    down('Enter')
    const field = screen.getByRole('textbox', { name: 'Frame title' })
    expect(field).toHaveFocus()
    expect(down('ArrowLeft', { altKey: true })).toBe(true)
    await wait(HELD_MS)
    expect(sent()).toEqual([])
    expect(size()).toEqual(['700px', '300px'])
  })

  it('is sent also when the window closes within it', async () => {
    mount()
    pick('f')
    alt('ArrowRight')
    act(() => void window.dispatchEvent(new Event('pagehide')))
    await flush()
    expect(sent()).toEqual([ops.resize('f', 724, 300)])
    expect(useBoardUi.getState().transient.size).toBe(0)
  })
})

describe('a run ends early, and nothing of it is lost', () => {
  const run = () => {
    mount()
    pick('a')
    tap('ArrowRight')
    expect(sent()).toEqual([])
  }
  const MOVED = ops.move('a', 8, 0)

  it('at another selection', async () => {
    run()
    down('Tab')
    await flush()
    expect(sent()).toEqual([MOVED])
    tap('ArrowRight')
    await wait(PAUSE_MS)
    expect(sent()).toEqual([MOVED, ops.move('b', 308, 0)])
  })

  it('at another action, which comes after it', async () => {
    run()
    down('Delete')
    await flush()
    expect(sent()).toEqual([MOVED, [ops.remove('a')]])
    expect(steps()).toBe('Delete Card Axions')
  })

  it('at Undo: ⌘Z takes back the run itself', async () => {
    run()
    down('z', { code: 'KeyZ', ctrlKey: true })
    await flush()
    expect(sent()).toHaveLength(2)
    expect(sent()[0]).toEqual(MOVED)
    expect(shownAt('a')).toEqual([0, 0])
    expect(undo.current()).toEqual({ undo: null, redo: 'Move 1 Card' })
  })

  it('at Undo from the desktop app’s menu, which sends no key', async () => {
    run()
    act(() => window.__infallUndo!.undo())
    await flush()
    expect(x('a')).toBe(0)
    expect(undo.current().redo).toBe('Move 1 Card')
  })

  it.each([
    ['focus leaves the Card', () => screen.getByRole('button', { name: 'Zoom in' }).focus()],
    ['a press of the pointer', () => fireEvent.pointerDown(node('a'))],
    ['Back in the browser', () => window.dispatchEvent(new Event('popstate'))],
    ['the window closing', () => window.dispatchEvent(new Event('pagehide'))],
    ['the window going out of sight', () => document.dispatchEvent(new Event('visibilitychange', { bubbles: true }))],
    ['the Board closing', () => cleanup()],
  ])('%s', async (_name, end) => {
    run()
    act(end)
    await flush()
    expect(sent()).toEqual([MOVED])
    expect(useBoardUi.getState().transient.size).toBe(0)
    await wait(HELD_MS)
    expect(sent()).toHaveLength(1)
  })

  it('and says so when it could not be sent', async () => {
    run()
    server.failNext = { status: 500, code: 'http_500' }
    await wait(PAUSE_MS)
    expect(screen.getByTestId('toast')).toHaveTextContent('That Change was not saved.')
    expect(shownAt('a')).toEqual([0, 0])
  })
})

describe('with a pointer drag', () => {
  // A canvas with a size, or every place in it is its edge, where React Flow pans by itself during a drag.
  const measured = Element.prototype.getBoundingClientRect
  const size = (px: number) => {
    Element.prototype.getBoundingClientRect = function () {
      return this.classList.contains('react-flow') ? new DOMRect(0, 0, px, px) : measured.call(this)
    }
  }
  beforeEach(() => size(1000))
  afterEach(() => {
    Element.prototype.getBoundingClientRect = measured
  })

  // d3-drag listens on the window its events name, which jsdom leaves out.
  const at = (type: 'mousedown' | 'mousemove' | 'mouseup', target: EventTarget, clientX: number) => {
    const e = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientX: 400 + clientX, clientY: 500 })
    Object.defineProperty(e, 'view', { value: window })
    act(() => void target.dispatchEvent(e))
  }

  it('arrows do nothing while it lasts: the drop is where the pointer let go, in one request', async () => {
    mount()
    pick('a')
    at('mousedown', node('a'), 0)
    at('mousemove', document.body, 10)
    at('mousemove', document.body, 110)
    const held = shownAt('a')
    expect(held[0]).toBeGreaterThan(50)
    down('ArrowRight')
    down('ArrowRight', { repeat: true })
    expect(shownAt('a')).toEqual(held)
    at('mouseup', document.body, 110)
    up('ArrowRight')
    await wait(HELD_MS)
    expect(sent()).toHaveLength(1)
    expect(x('a')).toBe(Math.round(held[0]!))
    await act(async () => void (await undo.undo()))
    expect(x('a')).toBe(0)
    expect(steps()).toBeNull()

    tap('ArrowRight') // and they work again after it
    await wait(PAUSE_MS)
    expect(x('a')).toBe(8)
  })

  it('a drop at the edge, where the Board pans by itself, leaves nothing behind that holds the Card', async () => {
    size(0)
    mount()
    pick('a')
    at('mousedown', node('a'), 0)
    at('mousemove', document.body, 10)
    at('mousemove', document.body, 110)
    at('mouseup', document.body, 110) // in the same frame: React Flow has only begun to pan
    for (let i = 0; i < 4; i++) await act(() => new Promise<void>((done) => requestAnimationFrame(() => done())))
    await wait(HELD_MS)
    expect(sent()).toHaveLength(1)
    expect(useBoardUi.getState().transient.size).toBe(0)
    expect(shownAt('a')).toEqual([x('a'), y('a')])
    const dropped = x('a')
    tap('ArrowRight')
    await wait(PAUSE_MS)
    expect(x('a')).toBe(dropped + 8)
  })

  it('arrows do nothing while a Frame is being resized', async () => {
    mount()
    act(() => ui.select(['f']))
    act(() => screen.getByTestId('board').focus())
    const corner = node('f').querySelector('.qb-frame__corner.bottom.right')!
    at('mousedown', corner, 0)
    at('mousemove', document.body, 10)
    at('mousemove', document.body, 110)
    tap('ArrowRight')
    tap('ArrowDown', { altKey: true })
    at('mouseup', document.body, 110)
    await wait(HELD_MS)
    expect(sent()).toHaveLength(1)
    expect((server.entities.f!.fields.w as { Float: number }).Float).toBeGreaterThan(700)
    expect(x('f')).toBe(-40)
    tap('ArrowRight')
    await wait(PAUSE_MS)
    expect(x('f')).toBe(-32)
  })

  it('a run under way when the drag begins is sent first, and the drag goes on from there', async () => {
    mount()
    pick('a')
    at('mousedown', node('a'), 0)
    tap('ArrowRight')
    expect(shownAt('a')).toEqual([8, 0])
    at('mousemove', document.body, 10)
    at('mousemove', document.body, 110)
    const held = shownAt('a')
    await wait(PAUSE_MS) // the end of the run must not take the Card from under the pointer
    expect(shownAt('a')).toEqual(held)
    at('mouseup', document.body, 110)
    await wait(HELD_MS)
    expect(sent()).toHaveLength(2)
    expect(sent()[0]).toEqual(ops.move('a', 8, 0))
    expect(x('a')).toBe(Math.round(held[0]!))
  })
})

describe('the request of a run that ends with the window', () => {
  const inits = () => fetched.mock.calls.filter(([path]) => String(path).endsWith('/ops')).map(([, init]) => init?.keepalive ?? false)
  const fetched = vi.fn<(path: string, init?: RequestInit) => Promise<Response>>()
  beforeEach(() => {
    fetched.mockReset()
    fetched.mockImplementation((path, init) => server.fetch(path, init))
    vi.stubGlobal('fetch', fetched)
  })

  it('may outlive the page; any other does not ask to', async () => {
    mount()
    pick('a')
    tap('ArrowRight')
    act(() => void window.dispatchEvent(new Event('pagehide')))
    await flush()
    tap('ArrowRight')
    await wait(PAUSE_MS)
    expect(inits()).toEqual([true, false])
  })

  it('does not when it is larger than browsers take for that', async () => {
    await act(async () => void (await whileLeaving(() => request('POST', '/api/branches/main-id/ops', { ops: [], pad: 'é'.repeat(32_000) }).catch(() => {}))))
    expect(inits()).toEqual([false])
  })
})

