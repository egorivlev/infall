// The page goes away (a reload, the tab or the window closing) with something typed and not sent: a Page against the
// real data layer and the fake server (ui/DESIGN.md, "Leaving the page").
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { board, lookupSource, ops } from '../../lib'
import { commentsInternal } from '../../lib/comments'
import { membersStore } from '../../lib/people'
import { sessionStore } from '../../lib/session-store'
import { FakeServer, FakeSocket, ME, OTHER, settle } from '../../lib/testing'
import type { Entities } from '../../lib/board-state'
import { workspaceStore } from '../../lib/workspace'
import { toasts } from '../board/toastStore'
import { pagePanel, usePagePanel } from '../bridge'
import { editLock } from './lock'
import { PagePanel } from './PagePanel'

// The desktop app's script is there before the page's own, so also before `unsent.ts` is read.
vi.hoisted(() => void ((globalThis as { infallDesktop?: unknown }).infallDesktop = {}))

let server: FakeServer
let ws: FakeSocket
const fetched = vi.fn<(path: string, init?: RequestInit) => Promise<Response>>()

const flush = () => act(async () => settle())
const later = () => act(() => new Promise<void>((done) => setTimeout(done, 5)))
/** The requests for Changes so far: the ops, and whether the request may outlive the page. */
const sent = () =>
  fetched.mock.calls
    .filter(([path]) => String(path).endsWith('/ops'))
    .map(([, init]) => ({ ops: (JSON.parse(String(init?.body)) as { ops: unknown[] }).ops, keepalive: init?.keepalive ?? false }))

/** Whether the browser would ask before leaving. */
const asks = () => {
  const e = new Event('beforeunload', { cancelable: true })
  act(() => void window.dispatchEvent(e))
  return e.defaultPrevented
}
const leave = async () => {
  act(() => void window.dispatchEvent(new Event('pagehide')))
  await flush()
}
const text = (id: string, field = 'text') => (server.entities[id]!.fields[field] as { Text?: string } | undefined)?.Text

beforeEach(async () => {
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
  FakeSocket.all = []
  fetched.mockReset()
  fetched.mockImplementation((path, init) => server.fetch(path, init))
  vi.stubGlobal('fetch', fetched)
  vi.stubGlobal('WebSocket', FakeSocket)
  sessionStore.setState({ status: 'signed_in', member: ME }, true)
  membersStore.setState({ members: [ME, OTHER] })
  commentsInternal.reset()
  await act(async () => board.open())
  ws = FakeSocket.last()
  act(() => {
    ws.open()
    ws.receive({ type: 'subscribed', branch: 'main-id', seq: server.seq })
  })
  act(() => usePagePanel.setState({ cardId: 'a', full: false }))
  await flush()
})
afterEach(async () => {
  cleanup()
  await later()
  act(() => {
    editLock.releaseNow()
    toasts.clear()
    pagePanel.close()
    board.close()
    sessionStore.setState({ status: 'signed_out' }, true)
  })
  vi.unstubAllGlobals()
})

const open = async () => {
  const shown = render(<PagePanel cardId="a" full={false} onClose={() => {}} />)
  await flush()
  return shown
}
const row = (id: string) => within(screen.getByTestId(`block-${id}`))
const editBlock = (value?: string) => {
  fireEvent.keyDown(row('b1').getByRole('group', { name: /Press Enter/ }), { key: 'Enter' })
  const field = row('b1').getByRole('textbox', { name: 'Block 1, Markdown' })
  if (value !== undefined) fireEvent.input(field, { target: { value } })
  return field
}

describe('an editor that is saved when it is left', () => {
  it('Block text: sent as the page goes, in a request that may outlive it, and nothing is asked', async () => {
    await open()
    editBlock('Rewritten')
    expect(asks()).toBe(false)
    expect(sent()).toEqual([])
    await leave()
    expect(sent()).toEqual([{ ops: [ops.setBlockText('b1', 'Rewritten')], keepalive: true }])
    expect(text('b1')).toBe('Rewritten')
  })

  it('the title', async () => {
    await open()
    fireEvent.click(screen.getByRole('button', { name: 'Axions' }))
    fireEvent.input(screen.getByRole('textbox', { name: 'Title' }), { target: { value: 'Axions and ALPs' } })
    expect(asks()).toBe(false)
    await leave()
    expect(sent()).toEqual([{ ops: [ops.setText('a', 'title', 'Axions and ALPs')], keepalive: true }])
  })

  it('opened and left without typing: nothing is sent, nothing is asked', async () => {
    await open()
    editBlock()
    expect(asks()).toBe(false)
    await leave()
    expect(sent()).toEqual([])
  })

  it('a new Block still empty goes with the page', async () => {
    await open()
    fireEvent.click(screen.getByRole('button', { name: 'Add block at the end' }))
    fireEvent.click(screen.getByRole('menuitem', { name: /Text/ }))
    await flush()
    const added = Object.keys(server.entities).find((id) => (server.entities as Entities)[id]!.kind === 'Block' && !['b1', 'v1', 'r1'].includes(id))!
    expect(screen.getByRole('textbox', { name: 'Block 4, Markdown' })).toBeInTheDocument()
    expect(asks()).toBe(false)
    await leave()
    expect(sent().at(-1)).toEqual({ ops: [ops.remove(added)], keepalive: true })
    expect(server.entities[added]!.deleted).toBe(true)
  })
})

describe('an editor that was emptied, to write it anew', () => {
  it('is not saved as empty: a Block with text is not deleted, and nothing is asked', async () => {
    await open()
    editBlock(' ')
    expect(asks()).toBe(false)
    await leave()
    expect(sent()).toEqual([])
    expect(text('b1')).toBe('First paragraph')
  })

  it('nor is a title, and what is typed then is saved', async () => {
    await open()
    fireEvent.click(screen.getByRole('button', { name: 'Axions' }))
    const title = screen.getByRole('textbox', { name: 'Title' })
    fireEvent.input(title, { target: { value: '' } })
    expect(asks()).toBe(false)
    await leave()
    expect(sent()).toEqual([])
    fireEvent.input(title, { target: { value: 'ALPs' } })
    await leave()
    expect(sent()).toEqual([{ ops: [ops.setText('a', 'title', 'ALPs')], keepalive: true }])
  })

  it('nor in the desktop app, where it is still open when the Member stays', async () => {
    await open()
    editBlock(' ')
    let said: { lost: boolean } | undefined
    await act(async () => void (said = await window.__infallUnsent!.leave()))
    expect(said).toEqual({ lost: false })
    expect(sent()).toEqual([])
    expect(row('b1').getByRole('textbox', { name: 'Block 1, Markdown' })).toHaveValue(' ')
  })

  it('left in the ordinary way, an emptied Block is removed as before', async () => {
    await open()
    const field = editBlock('')
    act(() => field.blur())
    await flush()
    expect(sent().map((r) => r.ops)).toEqual([[ops.remove('b1')]])
  })

  it('a Visual, a Run and the Source form with only a field emptied are not asked about', async () => {
    await open()
    fireEvent.click(row('v1').getByRole('button', { name: 'Edit' }))
    fireEvent.input(row('v1').getByRole('textbox', { name: 'Source' }), { target: { value: '' } })
    expect(asks()).toBe(false)
    fireEvent.click(row('r1').getByRole('button', { name: 'Edit' }))
    fireEvent.input(row('r1').getByRole('textbox', { name: 'Code' }), { target: { value: '' } })
    expect(asks()).toBe(false)
    fireEvent.click(screen.getByRole('button', { name: 'Edit Source: A paper' }))
    fireEvent.change(within(screen.getByRole('form', { name: 'Edit Source' })).getByLabelText('Title'), { target: { value: '' } })
    expect(asks()).toBe(false)
  })
})

describe('text that cannot go out with the page', () => {
  it('is asked about when it is larger than browsers send then', async () => {
    await open()
    editBlock('é'.repeat(32_000))
    expect(asks()).toBe(true)
  })

  it('is asked about while there is no connection', async () => {
    await open()
    editBlock('Rewritten')
    act(() => ws.drop())
    expect(asks()).toBe(true)
  })

  it('is asked about when the browser is offline', async () => {
    await open()
    editBlock('Rewritten')
    const offline = vi.spyOn(window.navigator, 'onLine', 'get').mockReturnValue(false)
    expect(asks()).toBe(true)
    // A Local Workspace is on this computer: it needs no network.
    act(() => workspaceStore.setState({ ...workspaceStore.getState(), kind: 'local' }, true))
    expect(asks()).toBe(false)
    act(() => workspaceStore.setState({ ...workspaceStore.getState(), kind: 'team' }, true))
    offline.mockReturnValue(true)
    expect(asks()).toBe(false)
    offline.mockRestore()
  })

  it('is asked about while an earlier Change is on its way', async () => {
    await open()
    let answer!: () => void
    server.gate = new Promise<void>((done) => (answer = done))
    act(() => void board.submit(ops.move('a', 40, 0)))
    editBlock('Rewritten')
    expect(asks()).toBe(true)
    await act(async () => answer())
    await flush()
    expect(asks()).toBe(false)
  })

  it('is asked about when it failed before', async () => {
    await open()
    server.failNext = { status: 500, code: 'internal' }
    fireEvent.keyDown(editBlock('Rewritten'), { key: 'Enter', metaKey: true })
    await flush()
    await later()
    expect(row('b1').getByRole('textbox', { name: 'Block 1, Markdown' })).toHaveValue('Rewritten')
    expect(asks()).toBe(true)
  })

  it('is asked about while an earlier Change is not answered, though the connection has brought it already', async () => {
    await open()
    let answer!: () => void
    server.responseGate = new Promise<void>((done) => (answer = done))
    act(() => void board.submit(ops.move('a', 40, 0)))
    await flush()
    act(() => ws.receive(server.lastPostFrame!))
    editBlock('Rewritten')
    expect(asks()).toBe(true) // it would wait for that answer
    await act(async () => answer())
    await flush()
    expect(asks()).toBe(false)
  })

  it('is asked about when it was sent and not answered yet', async () => {
    await open()
    let answer!: () => void
    server.gate = new Promise<void>((done) => (answer = done))
    fireEvent.keyDown(editBlock('Rewritten'), { key: 'Enter', metaKey: true })
    expect(asks()).toBe(true)
    await act(async () => answer())
    await flush()
    expect(asks()).toBe(false)
  })

  it('is asked about while a notice holds it, until that is dismissed', async () => {
    await open()
    act(() => void toasts.show({ message: 'What you were typing was not saved.', text: 'Rewritten' }))
    expect(asks()).toBe(true)
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }))
    expect(asks()).toBe(false)
  })
})

describe('an editor that is not saved when it is left', () => {
  it('a Visual: asked about once something was typed, and not sent', async () => {
    await open()
    fireEvent.click(row('v1').getByRole('button', { name: 'Edit' }))
    expect(asks()).toBe(false)
    fireEvent.input(row('v1').getByRole('textbox', { name: 'Source' }), { target: { value: '<p>two</p>' } })
    expect(asks()).toBe(true)
    await leave()
    expect(sent()).toEqual([])
    fireEvent.click(row('v1').getByRole('button', { name: 'Cancel' }))
    expect(asks()).toBe(false)
  })

  it('a Run', async () => {
    await open()
    fireEvent.click(row('r1').getByRole('button', { name: 'Edit' }))
    expect(asks()).toBe(false)
    fireEvent.change(row('r1').getByRole('textbox', { name: /Environment/ }), { target: { value: 'qrl' } })
    expect(asks()).toBe(true)
    fireEvent.click(row('r1').getByRole('button', { name: 'Cancel' }))
    expect(asks()).toBe(false)
  })

  it('the Source form', async () => {
    await open()
    fireEvent.click(screen.getByRole('button', { name: 'Edit Source: A paper' }))
    expect(asks()).toBe(false)
    fireEvent.change(screen.getByRole('textbox', { name: 'Authors' }), { target: { value: 'A. Author' } })
    expect(asks()).toBe(true)
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(asks()).toBe(false)
  })

  it('a Comment, also once its Page is closed; not once it was sent', async () => {
    const shown = await open()
    const box = screen.getByRole('combobox', { name: 'Start the thread' })
    fireEvent.change(box, { target: { value: '  ' } })
    expect(asks()).toBe(false)
    fireEvent.change(box, { target: { value: 'Half a thought' } })
    expect(asks()).toBe(true)
    shown.unmount()
    expect(asks()).toBe(true)
    await open()
    fireEvent.click(screen.getByRole('button', { name: 'Add Comment' }))
    await flush()
    expect(screen.getByText('Half a thought')).toBeInTheDocument()
    expect(asks()).toBe(false)
  })
})

describe('the desktop app, before it closes the window', () => {
  /** Calls `leave()`; `said()` is its answer so far. */
  const appLeaves = async () => {
    let said: { lost: boolean } | undefined
    const all = window.__infallUnsent!.leave().then((answer) => (said = answer))
    await flush()
    return { said: () => said, all: () => act(async () => void (await all)) }
  }
  const lost = async () => {
    const asked = await appLeaves()
    await asked.all()
    return asked.said()!.lost
  }
  const hold = () => {
    let go!: () => void
    const gate = new Promise<void>((done) => (go = done))
    return { gate, answer: () => act(async () => go()) }
  }

  it('nothing typed: nothing is lost, and nothing is sent', async () => {
    await open()
    editBlock()
    expect(await lost()).toBe(false)
    expect(sent()).toEqual([])
  })

  it('an open Block is saved, and the answer is waited for', async () => {
    await open()
    const server_ = hold()
    server.gate = server_.gate
    editBlock('Rewritten')
    const asked = await appLeaves()
    await later()
    expect(asked.said()).toBeUndefined()
    await server_.answer()
    await asked.all()
    expect(asked.said()).toEqual({ lost: false })
    expect(text('b1')).toBe('Rewritten')
    expect(screen.queryByRole('textbox', { name: 'Block 1, Markdown' })).toBeNull()
  })

  it('so is what a closing browser could not send: behind an earlier Change, and larger than 60 KB', async () => {
    await open()
    act(() => void board.submit(ops.move('a', 40, 0)))
    editBlock('é'.repeat(32_000))
    expect(await lost()).toBe(false)
    expect(text('b1')).toHaveLength(32_000)
  })

  it('a new Block still empty goes', async () => {
    await open()
    fireEvent.click(screen.getByRole('button', { name: 'Add block at the end' }))
    fireEvent.click(screen.getByRole('menuitem', { name: /Text/ }))
    expect(await lost()).toBe(false)
    expect(Object.values(server.entities as Entities).filter((e) => e.kind === 'Block' && !e.deleted)).toHaveLength(3)
  })

  it('what cannot be saved by leaving it is lost: it stays open with its words, and the rest is saved', async () => {
    await open()
    fireEvent.click(row('v1').getByRole('button', { name: 'Edit' }))
    fireEvent.input(row('v1').getByRole('textbox', { name: 'Source' }), { target: { value: '<p>two</p>' } })
    editBlock('Rewritten')
    expect(await lost()).toBe(true)
    expect(text('b1')).toBe('Rewritten')
    expect(row('v1').getByRole('textbox', { name: 'Source' })).toHaveValue('<p>two</p>')
    fireEvent.click(row('v1').getByRole('button', { name: 'Cancel' }))
    expect(await lost()).toBe(false)
  })

  it('a Comment being written is lost, one on its way is waited for', async () => {
    await open()
    fireEvent.change(screen.getByRole('combobox', { name: 'Start the thread' }), { target: { value: 'Half a thought' } })
    expect(await lost()).toBe(true)
    const server_ = hold()
    server.commentGate = server_.gate
    fireEvent.click(screen.getByRole('button', { name: 'Add Comment' }))
    const asked = await appLeaves()
    await later()
    expect(asked.said()).toBeUndefined()
    await server_.answer()
    await asked.all()
    expect(asked.said()).toEqual({ lost: false })
  })

  it('an edit the server does not take is lost, and is back in its editor; asked again, it is tried again', async () => {
    await open()
    server.failNext = { status: 500, code: 'internal' }
    editBlock('Rewritten')
    expect(await lost()).toBe(true)
    await later()
    expect(row('b1').getByRole('textbox', { name: 'Block 1, Markdown' })).toHaveValue('Rewritten')
    expect(await lost()).toBe(false)
    expect(text('b1')).toBe('Rewritten')
  })

  it('without a connection it is lost, and its editor is left as it is', async () => {
    await open()
    const field = editBlock('Rewritten')
    act(() => ws.drop())
    expect(await lost()).toBe(true)
    expect(field).toBeInTheDocument()
    expect(field).toHaveValue('Rewritten')
    expect(sent()).toEqual([])
  })

  it('without an answer it is lost after 4 seconds', async () => {
    await open()
    const server_ = hold()
    server.gate = server_.gate
    editBlock('Rewritten')
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    try {
      const asked = await appLeaves()
      await act(async () => void (await vi.advanceTimersByTimeAsync(3_900)))
      expect(asked.said()).toBeUndefined()
      await act(async () => void (await vi.advanceTimersByTimeAsync(600)))
      expect(asked.said()).toEqual({ lost: true })
      await server_.answer()
      await act(async () => void (await vi.advanceTimersByTimeAsync(10)))
      const again = await appLeaves()
      await act(async () => void (await vi.advanceTimersByTimeAsync(10)))
      expect(again.said()).toEqual({ lost: false })
    } finally {
      vi.useRealTimers()
    }
  })

  it('a paper being looked up is not waited for', async () => {
    const server_ = hold()
    server.lookupGate = server_.gate
    const asked = lookupSource({ doi: '10.1103/PhysRevA.52.R2493' }).catch(() => {})
    expect(await lost()).toBe(false)
    await server_.answer()
    await asked
  })
})
