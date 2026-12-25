// "Sign out" with something typed and not saved: it asks first, and after it nothing of what was typed is kept
// (ui/DESIGN.md, "Leaving the page"). The whole app against the real data layer and the fake server.
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { board, ops } from '../../lib'
import { commentsInternal } from '../../lib/comments'
import { membersStore } from '../../lib/people'
import { sessionStore } from '../../lib/session-store'
import { FakeServer, FakeSocket, ME, OTHER, settle } from '../../lib/testing'
import type { Member } from '../../lib'
import { sidebarState, useSidebarState } from '../ai/state'
import { toasts, useToasts } from '../board/toastStore'
import { ui } from '../board/uiStore'
import { pagePanel } from '../bridge'
import { App } from './App'

vi.hoisted(() => void ((globalThis as { infallDesktop?: unknown }).infallDesktop = {}))
vi.mock('../board/useZoomLevel', () => ({ useZoomLevel: () => 'full' }))

let server: FakeServer
let who: Member | null
/** What was asked of the server that changes something, in order. */
let log: string[]
const flush = () => act(async () => settle())
const later = (ms = 5) => act(() => new Promise<void>((done) => setTimeout(done, ms)))
const answer = (status: number, body: unknown) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })

const asks = () => {
  const e = new Event('beforeunload', { cancelable: true })
  act(() => void window.dispatchEvent(e))
  return e.defaultPrevented
}
const lost = async () => {
  let said: { lost: boolean } | undefined
  await act(async () => void (said = await window.__infallUnsent!.leave()))
  return said!.lost
}

class RO {
  observe() {}
  unobserve() {}
  disconnect() {}
}
beforeEach(async () => {
  vi.stubGlobal('ResizeObserver', RO)
  window.history.replaceState(null, '', '/')
  window.localStorage.setItem(`infall-tour:${ME.id}`, 'declined')
  window.localStorage.setItem(`infall-tour:${OTHER.id}`, 'declined')
  server = new FakeServer()
  server.members = [ME, OTHER]
  server.commit(
    [
      ops.createCard({ id: 'a', x: 0, y: 0, title: 'Axions' }),
      ops.addBlock({ id: 'b1', card: 'a', text: 'First paragraph', order: 'a' }),
      ops.addBlock({ id: 'v1', card: 'a', type: 'visual', title: 'Bloch sphere', text: '<p>one</p>', order: 'b' }),
      ops.addBlock({ id: 'r1', card: 'a', type: 'run', title: 'train.py', text: 'print(1)', order: 'c' }),
      ops.createSource({ id: 's1', title: 'A paper', url: 'https://example.org/p' }),
      ops.attach({ id: 'at1', card: 'a', source: 's1' }),
    ],
    OTHER.id,
  )
  who = ME
  log = []
  FakeSocket.all = []
  vi.stubGlobal('WebSocket', FakeSocket)
  vi.stubGlobal('fetch', async (path: string, init?: RequestInit) => {
    if (init?.method && init.method !== 'GET') log.push(path)
    if (path === '/api/me') return who ? answer(200, { member: who }) : answer(401, { error: { code: 'unauthorized', message: 'Sign in.' } })
    if (path === '/api/auth/logout') {
      who = null
      return answer(200, {})
    }
    return server.fetch(path, init)
  })
  commentsInternal.reset()
  membersStore.setState({ members: [ME, OTHER] })
  sessionStore.setState({ status: 'loading' }, true)
  render(<App />)
  await flush()
  await openPage()
})
afterEach(async () => {
  cleanup()
  await later()
  act(() => {
    toasts.signedOut()
    pagePanel.close()
    ui.reset()
    board.close()
    sessionStore.setState({ status: 'signed_out' }, true)
  })
  vi.unstubAllGlobals()
})

async function openPage() {
  await flush()
  const ws = FakeSocket.last()
  act(() => {
    ws.open()
    ws.receive({ type: 'subscribed', branch: 'main-id', seq: server.seq })
    pagePanel.open('a')
  })
  await flush()
}
const signIn = async (member: Member) => {
  who = member
  server.actor = member
  act(() => sessionStore.setState({ status: 'signed_in', member }, true))
  await openPage()
}
const row = (id: string) => within(screen.getByTestId(`block-${id}`))
const pressSignOut = async () => {
  fireEvent.click(screen.getByRole('button', { name: new RegExp(ME.name) }))
  fireEvent.click(screen.getByRole('menuitem', { name: 'Sign out' }))
  await later(20)
}
const question = () => screen.queryByRole('group', { name: /Sign out\?/ })
const signOutAnyway = async () => {
  fireEvent.click(within(question()!).getByRole('button', { name: 'Sign out' }))
  await later(20)
}

const half: [string, () => void][] = [
  ['a Visual', () => {
    fireEvent.click(row('v1').getByRole('button', { name: 'Edit' }))
    fireEvent.input(row('v1').getByRole('textbox', { name: 'Source' }), { target: { value: '<p>two</p>' } })
  }],
  ['a Run', () => {
    fireEvent.click(row('r1').getByRole('button', { name: 'Edit' }))
    fireEvent.input(row('r1').getByRole('textbox', { name: 'Code' }), { target: { value: 'print(2)' } })
  }],
  ['the Source form', () => {
    fireEvent.click(screen.getByRole('button', { name: 'Edit Source: A paper' }))
    fireEvent.change(screen.getByRole('textbox', { name: 'Authors' }), { target: { value: 'A. Author' } })
  }],
  ['a Comment', () => {
    fireEvent.change(screen.getByRole('combobox', { name: 'Start the thread' }), { target: { value: 'Half a thought' } })
  }],
  ['words a notice holds', () => {
    act(() => void toasts.show({ message: 'Not saved.', text: 'Rewritten' }))
  }],
]

describe('"Sign out" with something typed and not saved', () => {
  it.each(half)('%s: asks first; then nothing of it is kept, for anyone', async (_, type) => {
    type()
    await pressSignOut()
    expect(question()).toHaveTextContent('Sign out?Something you typed is not saved and will be lost.')
    expect(log).not.toContain('/api/auth/logout')
    await signOutAnyway()
    expect(screen.getByRole('heading', { name: 'Sign in to Infall' })).toBeInTheDocument()
    expect(useToasts.getState().items).toEqual([])
    expect(asks()).toBe(false)
    expect(await lost()).toBe(false)
    await signIn(OTHER)
    await later()
    expect(useToasts.getState().items).toEqual([])
    expect(screen.getByRole('combobox', { name: 'Start the thread' })).toHaveValue('')
  })

  it('"Stay" leaves everything as it was, and the keyboard on "Sign out"', async () => {
    half[0]![1]()
    await pressSignOut()
    expect(screen.getByRole('button', { name: 'Stay' })).toHaveFocus()
    fireEvent.click(screen.getByRole('button', { name: 'Stay' }))
    await later()
    expect(question()).toBeNull()
    expect(screen.getByRole('menuitem', { name: 'Sign out' })).toHaveFocus()
    expect(row('v1').getByRole('textbox', { name: 'Source' })).toHaveValue('<p>two</p>')
    expect(log).toEqual([])
  })

  it('an open Block is saved first, and nothing is asked', async () => {
    fireEvent.keyDown(row('b1').getByRole('group', { name: /Press Enter/ }), { key: 'Enter' })
    fireEvent.input(row('b1').getByRole('textbox', { name: 'Block 1, Markdown' }), { target: { value: 'Rewritten' } })
    await pressSignOut()
    expect(question()).toBeNull()
    expect(log).toEqual(['/api/branches/main-id/ops', '/api/auth/logout'])
    expect(server.entities.b1!.fields.text).toEqual({ Text: 'Rewritten' })
    expect(screen.getByRole('heading', { name: 'Sign in to Infall' })).toBeInTheDocument()
  })

  it('a Change not answered when the Member signs out all the same is not offered afterwards', async () => {
    let release!: () => void
    server.gate = new Promise<void>((done) => (release = done))
    fireEvent.keyDown(row('b1').getByRole('group', { name: /Press Enter/ }), { key: 'Enter' })
    const field = row('b1').getByRole('textbox', { name: 'Block 1, Markdown' })
    fireEvent.input(field, { target: { value: 'Rewritten' } })
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    try {
      fireEvent.click(screen.getByRole('button', { name: new RegExp(ME.name) }))
      fireEvent.click(screen.getByRole('menuitem', { name: 'Sign out' }))
      await act(async () => void (await vi.advanceTimersByTimeAsync(4_100)))
    } finally {
      vi.useRealTimers()
    }
    await signOutAnyway()
    expect(screen.getByRole('heading', { name: 'Sign in to Infall' })).toBeInTheDocument()
    expect(useToasts.getState().items).toEqual([])
    expect(asks()).toBe(false)
    const from = performance.now()
    expect(await lost()).toBe(false)
    expect(performance.now() - from).toBeLessThan(1_000) // that answer is not waited for
    await act(async () => release())
    await later()
    expect(useToasts.getState().items).toEqual([])
  })

  it('asks in Settings too', async () => {
    half[3]![1]()
    act(() => {
      window.history.pushState(null, '', '/settings/workspace')
      window.dispatchEvent(new PopStateEvent('popstate'))
    })
    await flush()
    const main = within(screen.getByRole('main'))
    fireEvent.click(main.getByRole('button', { name: 'Sign out' }))
    await later(20)
    expect(question()).toBeInTheDocument()
    fireEvent.click(main.getByRole('button', { name: 'Stay' }))
    await later()
    expect(main.getByRole('button', { name: 'Sign out' })).toHaveFocus()
    fireEvent.click(main.getByRole('button', { name: 'Sign out' }))
    await later(20)
    await signOutAnyway()
    expect(log).toEqual(['/api/auth/logout'])
    expect(asks()).toBe(false)
  })
})

it('the message being written to the AI is not shown to the next Member either', async () => {
  act(() => sidebarState.setDraft('A question of mine'))
  await pressSignOut()
  await signIn(OTHER)
  expect(useSidebarState.getState().draft).toBe('')
  act(() => sidebarState.setDraft('A question of theirs'))
  act(() => sessionStore.setState({ status: 'signed_out' }, true))
  await signIn(OTHER)
  expect(useSidebarState.getState().draft).toBe('A question of theirs')
  act(() => sessionStore.setState({ status: 'signed_out' }, true))
  await signIn(ME)
  expect(useSidebarState.getState().draft).toBe('')
})

it('a session that merely ended keeps the words for the same Member', async () => {
  half[0]![1]()
  act(() => sessionStore.setState({ status: 'signed_out' }, true))
  await later()
  expect(useToasts.getState().items.map((t) => t.text)).toEqual(['<p>two</p>'])
  expect(asks()).toBe(true)
})
