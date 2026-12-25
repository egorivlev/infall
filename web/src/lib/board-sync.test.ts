import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createBoardSync } from './board-sync'
import { branchesStore } from './branches-store'
import { ApiError } from './http'
import { ops } from './ops'
import { membersStore } from './people'
import { sessionStore } from './session-store'
import { FakeServer, FakeSocket, FakeTimers, ME, OTHER, settle } from './testing'
import type { Op, ServerFrame } from './types'

/** Runs of the randomised test, and the first of them, so that many can be played in parts side by side. */
const SEEDS = Number(process.env.SYNC_SEEDS ?? 400)
const FIRST_SEED = Number(process.env.SYNC_FIRST ?? 1)

let server: FakeServer
let timers: FakeTimers
let sync: ReturnType<typeof createBoardSync>

const snap = () => sync.store.getState().snapshot
const posts = () => server.requests.filter((r) => r.method === 'POST')
const gets = (needle: string) => server.requests.filter((r) => r.method === 'GET' && r.path.includes(needle))

function deferred() {
  let release!: () => void
  const promise = new Promise<void>((r) => (release = r))
  return { promise, release }
}

async function openLive() {
  await sync.open()
  const ws = FakeSocket.last()
  ws.open()
  ws.receive({ type: 'subscribed', branch: server.branch.id, seq: server.seq })
  await settle()
  return ws
}

const card = (id: string): Op => ops.createCard({ id, x: 0, y: 0 })

beforeEach(() => {
  server = new FakeServer()
  timers = new FakeTimers()
  FakeSocket.all = []
  vi.stubGlobal('fetch', server.fetch)
  sessionStore.setState({ status: 'signed_in', member: ME }, true)
  membersStore.setState({ members: [] })
  branchesStore.setState({ branches: [] })
  sync = createBoardSync({
    WebSocketCtor: FakeSocket,
    setTimer: timers.set,
    clearTimer: timers.clear,
    socketUrl: () => 'ws://test/api/ws',
  })
})

afterEach(() => {
  sync.close()
  vi.unstubAllGlobals()
})

describe('open', () => {
  it('loads the Board and subscribes from the current seq', async () => {
    server.commit([card('a')], OTHER.id)
    await sync.open()
    expect(snap().status).toBe('loading')
    expect(snap().cards.map((c) => c.id)).toEqual(['a'])
    expect(snap().seq).toBe(1)
    expect(snap().branch?.name).toBe('main')
    const ws = FakeSocket.last()
    expect(ws.url).toBe('ws://test/api/ws')
    expect(ws.sent).toEqual([])
    ws.open()
    expect(ws.sent).toEqual([{ type: 'subscribe', branch: 'main-id', after: 1 }])
    ws.receive({ type: 'subscribed', branch: 'main-id', seq: 1 })
    expect(snap().status).toBe('live')
  })
  it('goes to error and rejects when the Board cannot be loaded', async () => {
    server.branch = { id: 'other', name: 'other', seq: 0, checkpoints: 0 }
    await expect(sync.open('main')).rejects.toMatchObject({ code: 'not_found' })
    expect(snap().status).toBe('error')
    expect(snap().error).toBeTruthy()
  })
  it('falls back to the name as the id when listing Branches is forbidden', async () => {
    const inner = server.fetch
    vi.stubGlobal('fetch', (path: string, init?: RequestInit) =>
      path === '/api/branches'
        ? Promise.resolve({
            ok: false,
            status: 403,
            text: async () => JSON.stringify({ error: { code: 'forbidden', message: 'x', detail: null } }),
          } as Response)
        : inner(path, init),
    )
    server.branch = { id: 'main', name: 'main', seq: 0, checkpoints: 0 }
    await sync.open()
    expect(snap().cards).toEqual([])
    expect(server.requests.some((r) => r.path === '/api/branches/main/board')).toBe(true)
  })
  it('resolves presence through the members store and drops unknown ids', async () => {
    const ws = await openLive()
    ws.receive({ type: 'presence', branch: 'main-id', members: ['me', 'other', 'ghost'] })
    await settle() // the unknown ids trigger one members reload
    expect(snap().presence).toEqual([ME, OTHER])
    expect(gets('/api/members')).toHaveLength(1)
    ws.receive({ type: 'presence', branch: 'main-id', members: ['me', 'ghost'] })
    await settle()
    expect(snap().presence).toEqual([ME])
    expect(gets('/api/members')).toHaveLength(1)
  })
})

describe('submit', () => {
  it('shows an optimistic change at once and confirms it', async () => {
    await openLive()
    const gate = deferred()
    server.gate = gate.promise
    const done = sync.submit([card('a')])
    expect(snap().cards.map((c) => c.id)).toEqual(['a'])
    expect(snap().pending).toBe(1)
    expect(snap().seq).toBe(0)
    gate.release()
    await done
    expect(snap().pending).toBe(0)
    expect(snap().seq).toBe(1)
    expect(snap().cards).toHaveLength(1)
    expect(posts()[0]?.body).toEqual({ ops: [card('a')] })
  })

  it('does not double-apply when the socket echo arrives before the response', async () => {
    const ws = await openLive()
    const respond = deferred()
    server.responseGate = respond.promise
    const done = sync.submit([card('a'), ops.setText('a', 'title', 'mine')])
    await settle()
    const echo = server.lastPostFrame
    if (!echo) throw new Error('post did not reach the server')
    ws.receive(echo)
    expect(snap().seq).toBe(2)
    expect(snap().pending).toBe(0)
    // someone else edits the title before our response arrives
    ws.receive(server.external([ops.setText('a', 'title', 'theirs')]))
    expect(snap().cards[0]?.title).toBe('theirs')
    respond.release()
    await done
    expect(snap().cards[0]?.title).toBe('theirs')
    expect(snap().seq).toBe(3)
    expect(gets('/changes')).toHaveLength(0)
    expect(gets('/board')).toHaveLength(1)
  })

  it('applies the response when it arrives first, then ignores the echo', async () => {
    const ws = await openLive()
    await sync.submit([card('a')])
    const before = snap()
    ws.receive(server.lastPostFrame!)
    expect(snap()).toBe(before)
  })

  it('rejects locally, with no request, an op the current view refuses', async () => {
    await openLive()
    await expect(sync.submit([ops.setStatus('nope', 'idea')])).rejects.toMatchObject({
      status: 409,
      code: 'rejected',
    })
    expect(posts()).toHaveLength(0)
    expect(snap().pending).toBe(0)
  })

  it('rolls back and rejects when the server refuses', async () => {
    await openLive()
    server.failNext = { status: 409, code: 'rejected' }
    const done = sync.submit([card('a')])
    expect(snap().cards).toHaveLength(1)
    const err = await done.catch((e: unknown) => e)
    expect(err).toBeInstanceOf(ApiError)
    expect(err).toMatchObject({ status: 409, code: 'rejected' })
    expect(snap().cards).toHaveLength(0)
    expect(snap().pending).toBe(0)
  })

  it('also rolls back on a network failure', async () => {
    await openLive()
    const inner = server.fetch
    vi.stubGlobal('fetch', (path: string, init?: RequestInit) =>
      init?.method === 'POST' ? Promise.reject(new TypeError('offline')) : inner(path, init),
    )
    await expect(sync.submit([card('a')])).rejects.toMatchObject({ status: 0, code: 'network' })
    expect(snap().cards).toHaveLength(0)
  })

  it('drops later batches that depended on a failed one', async () => {
    await openLive()
    const gate = deferred()
    server.gate = gate.promise
    server.failNext = { status: 500, code: 'internal' }
    const first = sync.submit([card('a')])
    const second = sync.submit([ops.setText('a', 'title', 'x')])
    const e1 = first.catch((e: unknown) => e)
    const e2 = second.catch((e: unknown) => e)
    gate.release()
    expect(await e1).toMatchObject({ code: 'internal' })
    expect(await e2).toMatchObject({ code: 'rejected' })
    expect(posts()).toHaveLength(1)
    expect(snap().cards).toHaveLength(0)
  })

  it('sends queued batches one at a time, in order', async () => {
    await openLive()
    const gate = deferred()
    server.gate = gate.promise
    const a = sync.submit([card('a')])
    const b = sync.submit([card('b')])
    const c = sync.submit([card('c')])
    await settle()
    expect(posts()).toHaveLength(1)
    expect(snap().pending).toBe(3)
    gate.release()
    await Promise.all([a, b, c])
    expect(posts().map((p) => (p.body as { ops: Op[] }).ops)).toEqual([[card('a')], [card('b')], [card('c')]])
    expect(snap().seq).toBe(3)
    expect(snap().pending).toBe(0)
  })

  it('merges a remote change that arrives while a local batch is pending', async () => {
    const ws = await openLive()
    await sync.submit([card('a')])
    const gate = deferred()
    server.gate = gate.promise
    const mine = sync.submit([ops.setText('a', 'title', 'mine')])
    await settle()
    ws.receive(server.external([ops.setText('a', 'title', 'theirs'), card('z')])) // seq 2, 3
    expect(snap().seq).toBe(3)
    expect(snap().cards.map((c) => c.id)).toEqual(['a', 'z'])
    expect(snap().cards[0]?.title).toBe('mine') // pending overlay on top of server truth
    gate.release()
    await mine
    expect(snap().cards[0]?.title).toBe('mine') // server order: ours was last
    expect(snap().seq).toBe(4)
    expect(snap().pending).toBe(0)
    // final state equals the server's
    expect(snap().cards.map((c) => [c.id, c.title])).toEqual([
      ['a', 'mine'],
      ['z', ''],
    ])
  })

  it('rejects a queued batch whose target a remote change removed', async () => {
    const ws = await openLive()
    await sync.submit([card('a')])
    const gate = deferred()
    server.gate = gate.promise
    const first = sync.submit([card('b')])
    const second = sync.submit([ops.setText('a', 'title', 'late')])
    const e2 = second.catch((e: unknown) => e)
    await settle()
    ws.receive(server.external([ops.remove('a')]))
    expect(await e2).toMatchObject({ code: 'rejected' })
    gate.release()
    await first
    expect(snap().cards.map((c) => c.id)).toEqual(['b'])
  })

  it('rejects submit for a Guest without sending anything', async () => {
    sessionStore.setState({ status: 'signed_in', member: { ...ME, role: 'guest' } }, true)
    await openLive()
    expect(snap().readOnly).toBe(true)
    await expect(sync.submit([card('a')])).rejects.toMatchObject({ status: 403, code: 'forbidden' })
    expect(posts()).toHaveLength(0)
    expect(snap().cards).toHaveLength(0)
  })

  it('rejects when the Board is not open', async () => {
    await expect(sync.submit([card('a')])).rejects.toMatchObject({ code: 'board_not_open' })
  })

  it('rejects pending batches on close', async () => {
    await openLive()
    server.gate = new Promise(() => {})
    const p = sync.submit([card('a')]).catch((e: unknown) => e)
    sync.close()
    expect(await p).toMatchObject({ code: 'closed' })
    expect(snap().status).toBe('idle')
    expect(snap().cards).toEqual([])
  })
})

describe('live updates', () => {
  it('applies a contiguous frame', async () => {
    const ws = await openLive()
    ws.receive(server.external([card('a')]))
    expect(snap().cards.map((c) => c.id)).toEqual(['a'])
    expect(snap().seq).toBe(1)
  })

  it('fetches the missing Changes when a frame leaves a gap', async () => {
    const ws = await openLive()
    server.commit([card('a')], OTHER.id) // frame never delivered
    ws.receive(server.external([card('b')]))
    await settle()
    expect(gets('/changes?after=0')).toHaveLength(1)
    expect(snap().cards.map((c) => c.id)).toEqual(['a', 'b'])
    expect(snap().seq).toBe(2)
  })

  it('reloads the whole Board when the catch-up fetch fails', async () => {
    const ws = await openLive()
    server.failChanges = true
    server.commit([card('a')], OTHER.id)
    ws.receive(server.external([card('b')]))
    await settle()
    expect(gets('/changes')).toHaveLength(1)
    expect(gets('/board')).toHaveLength(2)
    expect(snap().cards.map((c) => c.id)).toEqual(['a', 'b'])
    expect(snap().seq).toBe(2)
  })

  it('ignores a frame that is already applied', async () => {
    const ws = await openLive()
    const frame = server.external([card('a')])
    ws.receive(frame)
    const before = snap()
    ws.receive(frame)
    await settle()
    expect(snap()).toBe(before)
    expect(gets('/changes')).toHaveLength(0)
  })

  it('applies only the new tail of an overlapping frame', async () => {
    const ws = await openLive()
    const first = server.external([card('a')])
    ws.receive(first)
    const both = server.external([card('b')])
    if (both.type !== 'changes') throw new Error('x')
    ws.receive({ ...both, changes: [...(first.type === 'changes' ? first.changes : []), ...both.changes] })
    expect(snap().cards.map((c) => c.id)).toEqual(['a', 'b'])
    expect(snap().seq).toBe(2)
  })
})

describe('reconnecting', () => {
  it('goes reconnecting, backs off, and resubscribes with the current seq', async () => {
    const ws = await openLive()
    ws.receive(server.external([card('a')]))
    ws.receive({ type: 'presence', branch: 'main-id', members: ['me'] })
    ws.drop()
    expect(snap().status).toBe('reconnecting')
    expect(snap().presence).toEqual([])
    expect(timers.delays).toEqual([1000])

    timers.fireNext()
    const second = FakeSocket.last()
    expect(second).not.toBe(ws)
    second.drop() // never connected
    expect(timers.delays).toEqual([1000, 2000])

    timers.fireNext()
    const third = FakeSocket.last()
    third.open()
    expect(third.sent).toEqual([{ type: 'subscribe', branch: 'main-id', after: 1 }])
    third.receive({ type: 'subscribed', branch: 'main-id', seq: 1 })
    expect(snap().status).toBe('live')

    third.drop() // backoff restarted after a successful subscribe
    expect(timers.delays).toEqual([1000, 2000, 1000])
  })

  it('caps the backoff at 15 s', async () => {
    await openLive()
    FakeSocket.last().drop()
    for (let i = 0; i < 8; i++) {
      timers.fireNext()
      FakeSocket.last().drop()
    }
    expect(timers.delays).toEqual([1000, 2000, 4000, 8000, 15000, 15000, 15000, 15000, 15000])
  })

  it('catches up through the resubscribe frame', async () => {
    const ws = await openLive()
    ws.drop()
    server.commit([card('a')], OTHER.id)
    timers.fireNext()
    const next = FakeSocket.last()
    next.open()
    next.receive({ type: 'subscribed', branch: 'main-id', seq: 1 })
    next.receive(server.frameFor(server.log.slice(0)))
    expect(snap().cards.map((c) => c.id)).toEqual(['a'])
    expect(snap().status).toBe('live')
  })

  it('close cancels the reconnect timer and the socket', async () => {
    const ws = await openLive()
    ws.drop()
    sync.close()
    expect(timers.pending).toHaveLength(0)
    const live = await openLive()
    sync.close()
    expect(live.closed).toBe(true)
  })
})

/** Puts something between the layer and the fake server: `lost` paths fail as a dead network does, `held` answers wait. */
function wire() {
  const lost = new Set<string>()
  const held: { needle: string; until: Promise<void> }[] = []
  vi.stubGlobal('fetch', async (path: string, init?: RequestInit) => {
    const line = `${init?.method ?? 'GET'} ${path}`
    if ([...lost].some((needle) => line.includes(needle))) {
      server.requests.push({ method: init?.method ?? 'GET', path, body: undefined })
      throw new TypeError('offline')
    }
    const res = await server.fetch(path, init) // the server answers now…
    const at = held.findIndex((h) => line.includes(h.needle))
    if (at >= 0) await held.splice(at, 1)[0]!.until // …and the answer may take its time
    return res
  })
  return { lost, held }
}

/** The next socket, subscribed as the server does it: `subscribed`, then the Changes after what the layer has. */
async function subscribeAgain() {
  timers.fireNext()
  const next = FakeSocket.last()
  next.open()
  const sub = next.sent.at(-1)
  if (sub?.type !== 'subscribe') throw new Error('no subscribe')
  next.receive({ type: 'subscribed', branch: 'main-id', seq: server.seq })
  if (sub.after < server.seq) next.receive(server.frameFor(server.log.slice(sub.after)))
  return next
}

const ids = () => snap().cards.map((c) => c.id)
const titles = () => snap().cards.map((c) => [c.id, c.title])
/** What the interface shows is what the server has. */
function expectSynced() {
  expect(snap().status).toBe('live')
  expect(snap().seq).toBe(server.seq)
  expect(sync.internal.entities()).toEqual(server.entities)
  expect(timers.pending).toEqual([])
}
const settled = (p: Promise<unknown>) => p.then(() => 'taken' as const, (e: unknown) => e)

describe('a recovery that fails', () => {
  it('is not called live, and is tried again with the backoff until the missing Changes are in', async () => {
    const ws = await openLive()
    const net = wire()
    net.lost.add('/changes').add('/board')
    server.commit([card('a')], OTHER.id) // its frame never arrives
    ws.receive(server.external([card('b')]))
    await settle()
    expect(snap().status).toBe('reconnecting')
    expect(ids()).toEqual([])
    expect(timers.delays).toEqual([1000])
    timers.fireNext()
    await settle()
    expect(snap().status).toBe('reconnecting')
    expect(timers.delays).toEqual([1000, 2000])
    net.lost.clear()
    timers.fireNext()
    await settle()
    expect(ids()).toEqual(['a', 'b'])
    expectSynced()
    // the backoff starts over after a success
    net.lost.add('/changes').add('/board')
    server.commit([card('c')], OTHER.id)
    ws.receive(server.external([card('d')]))
    await settle()
    expect(timers.delays).toEqual([1000, 2000, 1000])
  })

  it('caps the backoff at 15 s', async () => {
    const ws = await openLive()
    wire().lost.add('/changes').add('/board')
    server.commit([card('a')], OTHER.id)
    ws.receive(server.external([card('b')]))
    await settle()
    for (let i = 0; i < 5; i++) {
      timers.fireNext()
      await settle()
    }
    expect(timers.delays).toEqual([1000, 2000, 4000, 8000, 15000, 15000])
  })

  it('takes the whole Board when Changes keep failing and the Board can be read again', async () => {
    const ws = await openLive()
    server.failChanges = true
    server.failBoard = 1
    server.commit([card('a')], OTHER.id)
    ws.receive(server.external([card('b')]))
    await settle()
    expect(snap().status).toBe('reconnecting')
    timers.fireNext()
    await settle()
    expectSynced()
  })

  it('tries again when Changes that do not apply here cannot be replaced by the Board', async () => {
    const ws = await openLive()
    const net = wire()
    net.lost.add('/board')
    const events: unknown[] = []
    sync.internal.listen((e) => events.push(e))
    ws.receive({ type: 'changes', branch: 'main-id', seq: 1, changes: [{ id: 'x', author: OTHER.id, at: 0, op: ops.remove('nope'), origin: 'Edit' }] })
    await settle()
    expect(snap().status).toBe('reconnecting')
    expect(events).toEqual([])
    server.commit([card('a')], OTHER.id)
    net.lost.clear()
    timers.fireNext()
    await settle()
    expectSynced()
  })

  it('sends and shows what the Member does meanwhile, and shows it once when the rest is in', async () => {
    const ws = await openLive()
    const net = wire()
    net.lost.add('/changes').add('GET /api/branches/main-id/board')
    server.commit([card('a')], OTHER.id)
    ws.receive(server.external([card('b')]))
    await settle()
    const first = settled(sync.submit([card('mine')]))
    const second = settled(sync.submit([ops.setText('mine', 'title', 'Mine')]))
    expect(titles()).toEqual([['mine', 'Mine']])
    await settle()
    // the server took both: they stay on the Board although the Changes before them are still missing
    expect(await first).toBe('taken')
    expect(await second).toBe('taken')
    expect(posts()).toHaveLength(2)
    expect(snap()).toMatchObject({ status: 'reconnecting', pending: 0 })
    expect(titles()).toEqual([['mine', 'Mine']])
    net.lost.clear()
    timers.fireNext()
    await settle()
    expect(titles()).toEqual([['a', ''], ['b', ''], ['mine', 'Mine']])
    expectSynced()
    expect(posts()).toHaveLength(2)
  })

  it('ends when the frames bring what was missing', async () => {
    const ws = await openLive()
    wire().lost.add('/changes').add('GET /api/branches/main-id/board')
    const late = server.external([card('a')])
    await sync.submit([card('mine')]) // the answer is ahead of that frame
    expect(snap().status).toBe('reconnecting')
    expect(ids()).toEqual(['mine'])
    ws.receive(late)
    ws.receive(server.lastPostFrame!)
    expect(ids()).toEqual(['a', 'mine'])
    expectSynced()
  })

  it('is left to the reconnect when the socket drops meanwhile', async () => {
    const ws = await openLive()
    const net = wire()
    net.lost.add('/changes').add('/board')
    server.commit([card('a')], OTHER.id)
    ws.receive(server.external([card('b')]))
    await settle()
    ws.drop()
    expect(timers.pending.map((t) => t.ms)).toEqual([1000]) // only the socket's own timer
    net.lost.clear()
    await subscribeAgain()
    await settle()
    expect(ids()).toEqual(['a', 'b'])
    expectSynced()
  })

  it('is not hurried by frames or edits while it waits, nor put off by them', async () => {
    const ws = await openLive()
    const net = wire()
    net.lost.add('/changes').add('GET /api/branches/main-id/board')
    server.commit([card('a')], OTHER.id)
    ws.receive(server.external([card('b')]))
    await settle()
    expect(timers.delays).toEqual([1000])
    const asked = gets('main-id').length
    for (const id of ['c', 'd', 'e', 'f', 'g']) {
      ws.receive(server.external([card(id)]))
      await settle()
    }
    await sync.submit([card('mine')])
    expect(gets('main-id')).toHaveLength(asked)
    expect(timers.delays).toEqual([1000])
    timers.fireNext()
    await settle()
    expect(timers.delays).toEqual([1000, 2000]) // the second failure, not the seventh
    net.lost.clear()
    timers.fireNext()
    await settle()
    expect(ids()).toEqual(['a', 'b', 'c', 'd', 'e', 'f', 'g', 'mine'])
    expectSynced()
  })

  it('does not ask for the whole Board when the frames brought what the failed request was for', async () => {
    const ws = await openLive()
    const events: unknown[] = []
    sync.internal.listen((e) => events.push(e))
    const inner = server.fetch
    const fails = deferred()
    let asked = 0
    vi.stubGlobal('fetch', async (path: string, init?: RequestInit) => {
      if (!path.includes('/changes')) return inner(path, init)
      asked++
      await fails.promise
      throw new TypeError('offline')
    })
    const first = server.external([card('a')])
    const second = server.external([card('b')])
    ws.receive(second)
    await settle()
    expect(asked).toBe(1)
    ws.receive(first)
    ws.receive(second)
    fails.release()
    await settle()
    expect(gets('/board')).toHaveLength(1)
    expect(events).toHaveLength(2)
    expectSynced()
  })

  it('leaves a whole Board aside that arrives when nothing is missing any more, also a newer one', async () => {
    const ws = await openLive()
    const events: unknown[] = []
    sync.internal.listen((e) => events.push(e.type === 'changes' ? e.changes.length : e.type))
    const net = wire()
    const answer = deferred()
    net.lost.add('/changes')
    net.held.push({ needle: '/board', until: answer.promise })
    const frames = [server.external([card('a')]), server.external([card('b')])]
    const third = server.external([card('c')])
    ws.receive(frames[1]!) // the Board is asked for, and answered as of 3
    await settle()
    ws.receive(frames[0]!)
    ws.receive(frames[1]!)
    answer.release()
    await settle()
    ws.receive(third)
    expect(events).toEqual([1, 1, 1]) // every Change seen: nothing for Undo to give up
    expectSynced()
  })

  it('of the Branch list holds back neither the Changes nor the edits', async () => {
    const ws = await openLive()
    ws.drop()
    const net = wire()
    const list = deferred()
    net.held.push({ needle: 'GET /api/branches', until: list.promise })
    const next = await subscribeAgain()
    await settle()
    const late = server.external([card('a')])
    const first = settled(sync.submit([card('b')])) // ahead of that frame: the Changes before it are asked for
    const second = settled(sync.submit([card('c')]))
    await settle()
    expect(posts()).toHaveLength(2)
    expect(ids()).toEqual(['a', 'b', 'c'])
    expect(await first).toBe('taken')
    expect(await second).toBe('taken')
    next.receive(late)
    list.release()
    await settle()
    expectSynced()
  })

  it.each(['close', 'switch', 'sign out'] as const)('stops for good on %s', async (how) => {
    const ws = await openLive()
    const net = wire()
    net.lost.add('/changes').add('GET /api/branches/main-id/board')
    server.commit([card('a')], OTHER.id)
    ws.receive(server.external([card('b')]))
    await settle()
    expect(timers.pending).toHaveLength(1)
    // …once while it waits, once while a request of it is on its way
    const answer = deferred()
    net.lost.clear()
    net.held.push({ needle: 'main-id/changes', until: answer.promise })
    timers.fireNext()
    await settle()
    server.fork('try', { branch: 'main-id', seq: 0 })
    if (how === 'close') sync.close()
    else if (how === 'switch') await sync.open('try')
    else sessionStore.setState({ status: 'signed_out' }, true)
    expect(timers.pending).toEqual([])
    const before = snap()
    answer.release()
    await settle()
    expect(snap()).toBe(before)
    expect(snap().cards).toEqual([])
    expect(timers.pending).toEqual([])
  })

  it('leaves no timer when the Board closes while it waits', async () => {
    const ws = await openLive()
    wire().lost.add('/changes').add('/board')
    server.commit([card('a')], OTHER.id)
    ws.receive(server.external([card('b')]))
    await settle()
    expect(timers.pending).toHaveLength(1)
    sync.close()
    expect(timers.pending).toEqual([])
  })

  it('covers the Branch list asked for after a reconnect', async () => {
    const ws = await openLive()
    const net = wire()
    ws.drop()
    server.checkpoint('while away', 0, OTHER.id)
    server.fork('idea', { branch: 'main-id', seq: 0 }, OTHER.id)
    net.lost.add('GET /api/branches')
    await subscribeAgain()
    await settle()
    expect(snap().status).toBe('reconnecting')
    net.lost.clear()
    timers.fireNext()
    await settle()
    expect(branchesStore.getState().branches.map((b) => b.name)).toEqual(['main', 'idea'])
    expect(snap().branch?.checkpoints).toBe(1)
    expectSynced()
  })
})

describe('a server put back from a backup', () => {
  /** Cards a, b and c, one Change each, the last two seen live here; then the connection drops. */
  async function openThenDrop() {
    server.commit([card('a')], OTHER.id)
    const ws = await openLive()
    ws.receive(server.external([card('b')]))
    ws.receive(server.external([card('c')]))
    expect(ids()).toEqual(['a', 'b', 'c'])
    ws.drop()
    return ws
  }

  it('is the truth when a new subscription finds it behind', async () => {
    await openThenDrop()
    server.putBack(1)
    const events: unknown[] = []
    sync.internal.listen((e) => events.push(e))
    const next = await subscribeAgain()
    expect(snap().status).toBe('reconnecting') // what is shown is known to be wrong
    await settle()
    expect(ids()).toEqual(['a'])
    expectSynced()
    expect(events).toEqual([{ type: 'rewound', seq: 1 }])
    // what comes next goes on from there, past the old number too
    for (const id of ['d', 'e', 'f']) next.receive(server.external([card(id)]))
    expect(ids()).toEqual(['a', 'd', 'e', 'f'])
    expectSynced()
  })

  it('is the truth on the first subscription as well', async () => {
    server.commit([card('a')], OTHER.id)
    server.commit([card('b')], OTHER.id)
    await sync.open()
    server.putBack(1)
    const ws = FakeSocket.last()
    ws.open()
    ws.receive({ type: 'subscribed', branch: 'main-id', seq: 1 })
    await settle()
    expect(ids()).toEqual(['a'])
    expectSynced()
  })

  it('stays known until its Board is in: nothing is put on the old one meanwhile, also not by a later connection', async () => {
    await openThenDrop()
    server.putBack(1)
    const net = wire()
    net.lost.add('/board')
    const next = await subscribeAgain()
    await settle()
    expect(snap().status).toBe('reconnecting')
    next.receive(server.external([card('d')]))
    next.receive(server.external([card('e')]))
    next.receive(server.external([card('f')])) // past the old number
    await settle()
    expect(ids()).toEqual(['a', 'b', 'c'])
    expect(snap().status).toBe('reconnecting')
    next.drop()
    await subscribeAgain() // the number is higher than ours now: it does not look behind any more
    await settle()
    expect(snap().status).toBe('reconnecting')
    net.lost.clear()
    timers.fireNext()
    await settle()
    expect(ids()).toEqual(['a', 'd', 'e', 'f'])
    expectSynced()
  })

  it('is noticed when it has reached the same number again with other Changes', async () => {
    await openThenDrop()
    server.putBack(1)
    server.commit([card('x')], OTHER.id)
    server.commit([card('y')], OTHER.id)
    await subscribeAgain()
    await settle()
    expect(ids()).toEqual(['a', 'x', 'y'])
    expectSynced()
  })

  it('is not behind again after its Board: what it gained while that was on its way is asked for', async () => {
    await openThenDrop()
    server.putBack(1)
    const net = wire()
    const slow = deferred()
    net.held.push({ needle: '/board', until: slow.promise })
    const next = await subscribeAgain() // its Board is asked for, and answered as of 1
    await settle()
    next.drop()
    server.commit([card('d')], OTHER.id) // nobody tells: 2 is still below the 3 we subscribe from
    await subscribeAgain()
    slow.release()
    await settle()
    expect(ids()).toEqual(['a', 'd'])
    expectSynced()
  })

  it('is not behind again either when it has just reached the number we subscribed from', async () => {
    await openThenDrop()
    server.putBack(1)
    const net = wire()
    const slow = deferred()
    net.held.push({ needle: '/board', until: slow.promise })
    const next = await subscribeAgain()
    await settle()
    next.drop()
    server.commit([card('d')], OTHER.id)
    server.commit([card('e')], OTHER.id)
    await subscribeAgain()
    slow.release()
    await settle()
    expect(ids()).toEqual(['a', 'd', 'e'])
    expectSynced()
  })

  it('is not behind again when its Board arrives between subscribing and the answer to that', async () => {
    await openThenDrop()
    server.putBack(1)
    const net = wire()
    const slow = deferred()
    net.held.push({ needle: '/board', until: slow.promise })
    const mine = settled(sync.submit([card('mine')])) // its answer shows the loss; the Board is answered as of 2
    await settle()
    timers.fireNext()
    const next = FakeSocket.last()
    next.open()
    expect(next.sent).toEqual([{ type: 'subscribe', branch: 'main-id', after: 3 }])
    slow.release()
    await settle()
    expect(await mine).toBe('taken')
    server.commit([card('d')], OTHER.id) // before the server gets to our `subscribe`: no Changes follow 3
    next.receive({ type: 'subscribed', branch: 'main-id', seq: 3 })
    await settle()
    expect(ids()).toEqual(['a', 'd', 'mine'])
    expectSynced()
  })

  it('is noticed when what it lost was learned over HTTP, after the connection dropped', async () => {
    await openThenDrop()
    await sync.submit([card('mine')]) // taken as Change 4 while the socket is down
    expect(snap().seq).toBe(4)
    server.putBack(3)
    server.commit([card('x')], OTHER.id)
    server.commit([card('y')], OTHER.id)
    await subscribeAgain()
    await settle()
    expect(ids()).toEqual(['a', 'b', 'c', 'x', 'y'])
    expectSynced()
  })

  it('is noticed when an edit was put on it over HTTP before the socket is back', async () => {
    await openThenDrop()
    server.putBack(1)
    server.commit([card('x')], OTHER.id)
    server.commit([card('y')], OTHER.id) // the same number again: the answer to an edit fits here
    await sync.submit([card('mine')])
    await subscribeAgain()
    await settle()
    expect(ids()).toEqual(['a', 'mine', 'x', 'y'])
    expectSynced()
  })

  it('is noticed by the answer to a Restore, a Merge or an accepted Suggestion', async () => {
    server.commit([card('a')], OTHER.id)
    server.commit([card('b')], OTHER.id)
    const ws = await openLive()
    ws.drop()
    server.putBack(1)
    const before = sync.internal.target()!
    const changes = server.commit([card('x'), card('y')], ME.id) // 1 + 2: past our 2, and it seems to overlap
    expect(sync.internal.confirm(before.token, server.seq, changes, before.asked)).toBe(true)
    await settle()
    expect(ids()).toEqual(['a', 'x', 'y'])
    await subscribeAgain()
    await settle()
    expectSynced()
  })

  it('makes such an answer worthless when it was asked for before', async () => {
    server.commit([card('a')], OTHER.id)
    const ws = await openLive()
    ws.receive(server.external([card('b')]))
    const before = sync.internal.target()!
    const changes = server.commit([card('old')], ME.id) // Change 3 of the server that is gone; its answer is slow
    ws.drop()
    server.putBack(1)
    server.commit([card('x')], OTHER.id)
    await subscribeAgain()
    await settle()
    expect(ids()).toEqual(['a', 'x'])
    expect(sync.internal.confirm(before.token, 3, changes, before.asked)).toBe(false) // it would fit by number
    await settle()
    expect(ids()).toEqual(['a', 'x'])
    expectSynced()
  })

  it('is noticed when it is past our number', async () => {
    await openThenDrop()
    server.putBack(2)
    for (const id of ['x', 'y', 'z']) server.commit([card(id)], OTHER.id)
    await subscribeAgain()
    await settle()
    expect(ids()).toEqual(['a', 'b', 'x', 'y', 'z'])
    expectSynced()
  })

  it('is asked about once per connection, for one Change, when nothing was lost', async () => {
    await openThenDrop()
    await subscribeAgain()
    expect(snap().status).toBe('live')
    await settle()
    expect(gets('/changes').map((r) => r.path)).toEqual(['/api/branches/main-id/changes?after=2&before=3'])
    expect(gets('/board')).toHaveLength(1)
    expectSynced()
  })

  it('keeps asking when that question cannot be answered', async () => {
    await openThenDrop()
    server.putBack(1)
    server.commit([card('x')], OTHER.id)
    server.commit([card('y')], OTHER.id)
    const net = wire()
    net.lost.add('/changes')
    await subscribeAgain()
    await settle()
    expect(snap().status).toBe('reconnecting')
    net.lost.clear()
    timers.fireNext()
    await settle()
    expect(ids()).toEqual(['a', 'x', 'y'])
    expectSynced()
  })

  it('is not an old Board answer that arrives late', async () => {
    const ws = await openLive()
    const net = wire()
    const events: unknown[] = []
    sync.internal.listen((e) => events.push(e))
    const answer = deferred()
    net.lost.add('/changes')
    net.held.push({ needle: '/board', until: answer.promise })
    const first = server.external([card('a')])
    const second = server.external([card('b')])
    ws.receive(second) // a gap: the Board is asked for, and answered as of 2
    await settle()
    expect(gets('/board')).toHaveLength(2)
    ws.receive(first)
    ws.receive(second)
    ws.receive(server.external([card('c')]))
    expect(ids()).toEqual(['a', 'b', 'c'])
    answer.release()
    await settle()
    expect(ids()).toEqual(['a', 'b', 'c'])
    expectSynced()
    expect(events.map((e) => (e as { type: string; seq: number }).seq)).toEqual([1, 2, 3])
    expect(gets('/board')).toHaveLength(2)
  })

  it('is not a `subscribed` overtaken by the answer to an edit', async () => {
    const ws = await openLive()
    ws.receive(server.external([card('a')]))
    ws.drop()
    timers.fireNext()
    const next = FakeSocket.last()
    next.open() // subscribes from 1; the server answers that
    await sync.submit([card('b')]) // and takes this right after, whose answer is here first
    expect(snap().seq).toBe(2)
    next.receive({ type: 'subscribed', branch: 'main-id', seq: 1 })
    expect(snap().status).toBe('live')
    next.receive(server.lastPostFrame!)
    await settle()
    expect(ids()).toEqual(['a', 'b'])
    expectSynced()
    expect(gets('/board')).toHaveLength(1)
  })

  it('takes the Board asked for after it was noticed, not one asked for before', async () => {
    const ws = await openLive()
    ws.receive(server.external([card('a')]))
    const net = wire()
    const answer = deferred()
    net.lost.add('/changes')
    net.held.push({ needle: '/board', until: answer.promise })
    server.commit([card('b')], OTHER.id)
    ws.receive(server.external([card('c')])) // a gap: the Board of the old server is on its way
    await settle()
    ws.drop()
    server.putBack(0)
    server.commit([card('new')], OTHER.id)
    net.lost.clear()
    await subscribeAgain()
    answer.release()
    await settle()
    expect(ids()).toEqual(['new'])
    expectSynced()
  })

  it('decides about the edits still being sent: sent on if they still apply, refused if not', async () => {
    server.commit([card('a')], OTHER.id)
    server.commit([card('b')], OTHER.id)
    const ws = await openLive()
    const gate = deferred()
    server.gate = gate.promise
    const onWire = settled(sync.submit([ops.setText('a', 'title', 'sent')]))
    const orphan = settled(sync.submit([ops.setText('b', 'title', 'its Card is gone')]))
    const fits = settled(sync.submit([card('mine')]))
    ws.drop()
    server.putBack(1)
    await subscribeAgain()
    await settle()
    expect(await orphan).toMatchObject({ status: 409, code: 'rejected' })
    expect(titles()).toEqual([['a', 'sent'], ['mine', '']])
    expect(snap().pending).toBe(2)
    gate.release()
    server.gate = null
    expect(await onWire).toBe('taken')
    expect(await fits).toBe('taken')
    expect(titles()).toEqual([['a', 'sent'], ['mine', '']])
    expect(snap().pending).toBe(0)
    expectSynced()
    expect(posts()).toHaveLength(2)
  })

  it('refuses an edit whose request died with the old server, also one already seen as a Change', async () => {
    const ws = await openLive()
    const dead = deferred()
    const inner = server.fetch
    vi.stubGlobal('fetch', async (path: string, init?: RequestInit) => {
      const res = await inner(path, init)
      if (init?.method !== 'POST') return res
      await dead.promise
      throw new TypeError('connection reset')
    })
    const mine = settled(sync.submit([card('mine')]))
    await settle()
    ws.receive(server.lastPostFrame!) // recorded, and seen here…
    expect(snap()).toMatchObject({ seq: 1, pending: 0 })
    ws.drop()
    server.putBack(0) // …and lost
    await subscribeAgain()
    await settle()
    expect(snap()).toMatchObject({ seq: 0, pending: 1 })
    expect(ids()).toEqual(['mine']) // not answered yet: shown as still being sent
    dead.release()
    expect(await mine).toMatchObject({ code: 'network' })
    expect(ids()).toEqual([])
    expectSynced()
  })

  it('refuses an edit it took and then lost before the answer arrived', async () => {
    const ws = await openLive()
    ws.receive(server.external([card('a')]))
    const respond = deferred()
    server.responseGate = respond.promise
    const mine = settled(sync.submit([ops.setText('a', 'title', 'mine')]))
    await settle()
    ws.drop()
    server.putBack(0)
    server.commit([card('z')], OTHER.id)
    await subscribeAgain()
    await settle()
    expect(ids()).toEqual(['z'])
    respond.release()
    expect(await mine).toMatchObject({ status: 409, code: 'lost' })
    await settle()
    expect(ids()).toEqual(['z'])
    expect(snap().pending).toBe(0)
    expectSynced()
  })

  describe('an edit answered after the loss was noticed', () => {
    /** `mine` was sent before; its answer is here after it, and which server gave it cannot be asked. */
    async function answeredInDoubt(taken: 'by the old server' | 'by the new one') {
      const ws = await openLive()
      ws.receive(server.external([card('a')]))
      ws.receive(server.external([card('b')]))
      const [ask, answer] = [deferred(), deferred()]
      const net = wire()
      if (taken === 'by the new one') server.gate = ask.promise
      net.held.push({ needle: 'POST ', until: answer.promise })
      const end = settled(sync.submit([card('mine')]))
      await settle()
      ws.drop()
      server.putBack(1)
      server.gate = null
      const next = await subscribeAgain()
      await settle()
      net.lost.add('/changes')
      ask.release()
      await settle()
      answer.release()
      await settle()
      return { net, next, end }
    }
    const isOpen = (p: Promise<unknown>) => Promise.race([p.then(() => false), settle().then(() => true)])

    it('stays pending until that is known: taken', async () => {
      const { net, end } = await answeredInDoubt('by the new one')
      expect(await isOpen(end)).toBe(true)
      expect(snap()).toMatchObject({ status: 'reconnecting', pending: 1 })
      expect(ids()).toEqual(['a', 'mine'])
      const later = settled(sync.submit([card('later')])) // not held back by it
      await settle()
      expect(await later).toBe('taken')
      net.lost.clear()
      timers.fireNext()
      await settle()
      expect(await end).toBe('taken')
      expect(ids()).toEqual(['a', 'later', 'mine'])
      expect(snap().pending).toBe(0)
      expectSynced()
    })

    it('stays pending until that is known: lost', async () => {
      const { net, end } = await answeredInDoubt('by the old server')
      expect(await isOpen(end)).toBe(true)
      const events: { type: string }[] = []
      sync.internal.listen((e) => events.push(e))
      net.lost.clear()
      timers.fireNext()
      await settle()
      expect(await end).toMatchObject({ status: 409, code: 'lost' })
      expect(ids()).toEqual(['a'])
      expect(events).toEqual([]) // only the edit is lost: the Board here was the server's already
      expectSynced()
    })

    it('ends as closed with the Board', async () => {
      const { end } = await answeredInDoubt('by the new one')
      sync.close()
      expect(await end).toMatchObject({ code: 'closed' })
      expect(timers.pending).toEqual([])
    })

    it('ends as lost when the Branch turns out to be gone', async () => {
      const { next, end } = await answeredInDoubt('by the new one')
      next.receive({ type: 'error', code: 'not_found', message: 'There is no such Branch.' })
      expect(await end).toMatchObject({ code: 'lost' })
    })

    it('ends as lost when the Branch was gone already', async () => {
      const ws = await openLive()
      const answer = deferred()
      wire().held.push({ needle: 'POST ', until: answer.promise })
      const end = settled(sync.submit([card('mine')]))
      await settle()
      ws.drop()
      timers.fireNext()
      FakeSocket.last().open()
      FakeSocket.last().receive({ type: 'error', code: 'not_found', message: 'There is no such Branch.' })
      answer.release()
      expect(await end).toMatchObject({ code: 'lost' })
    })
  })

  it('keeps an edit that the server now there took, however the loss was noticed', async () => {
    await openThenDrop()
    server.putBack(1)
    for (const id of ['x', 'y']) server.commit([card(id)], OTHER.id) // the same number again
    const net = wire()
    const answer = deferred()
    net.held.push({ needle: 'before=3', until: answer.promise })
    const next = await subscribeAgain()
    server.commit([card('z')], OTHER.id) // its frame is late
    const mine = settled(sync.submit([card('mine')])) // answered while the question is still on its way
    await settle()
    answer.release()
    expect(await mine).toBe('taken')
    await settle()
    expect(ids()).toEqual(['a', 'mine', 'x', 'y', 'z'])
    next.receive(server.frameFor(server.log.slice(3)))
    expectSynced()
  })

  it('is noticed by the answer to an edit sent before the socket is back', async () => {
    await openThenDrop()
    server.putBack(1)
    const events: { type: string }[] = []
    sync.internal.listen((e) => events.push(e))
    await sync.submit([card('m1'), card('m2'), card('m3')]) // answered with 4, one more than we had
    expect(ids()).toEqual(['a', 'm1', 'm2', 'm3'])
    expect(snap().seq).toBe(4)
    expect(events.map((e) => e.type)).toEqual(['rewound'])
    await subscribeAgain()
    await settle()
    expectSynced()
  })

  it('keeps an edit it took on the Board while its Board cannot be read', async () => {
    await openThenDrop()
    server.putBack(1)
    const net = wire()
    net.lost.add('/board')
    await subscribeAgain()
    await settle()
    await sync.submit([card('mine')])
    expect(ids()).toEqual(['a', 'b', 'c', 'mine'])
    net.lost.clear()
    timers.fireNext()
    await settle()
    expect(ids()).toEqual(['a', 'mine'])
    expectSynced()
  })

  it('takes its Branches and Checkpoints with it', async () => {
    server.fork('idea', { branch: 'main-id', seq: 0 })
    server.commit([card('a')], OTHER.id)
    const ws = await openLive()
    ws.receive(server.external([card('b')]))
    ws.receive(server.checkpointFrame(server.checkpoint('kept', 1)))
    ws.receive(server.checkpointFrame(server.checkpoint('gone', 2)))
    expect(snap().branch?.checkpoints).toBe(2)
    ws.drop()
    server.putBack(1)
    server.all = server.all.filter((b) => b.info.name !== 'idea')
    const net = wire()
    net.lost.add('GET /api/branches')
    await subscribeAgain()
    await settle()
    net.lost.clear()
    while (timers.pending.length > 0) {
      timers.fireNext() // the Board, and then the list
      await settle()
    }
    expect(branchesStore.getState().branches.map((b) => b.name)).toEqual(['main'])
    expect(snap().branch).toMatchObject({ seq: 1, checkpoints: 1 })
    expectSynced()
  })

  it('may not have the open Branch any more: said as an error, edits refused, the Branch list fetched until it is in', async () => {
    server.fork('idea', { branch: 'main-id', seq: 0 })
    await sync.open('idea')
    const ws = FakeSocket.last()
    ws.open()
    ws.receive({ type: 'subscribed', branch: 'idea-id', seq: 0 })
    ws.receive(server.external([card('a')], OTHER.id, 'idea'))
    await settle()
    ws.drop()
    server.all = server.all.filter((b) => b.info.name !== 'idea')
    const net = wire()
    net.lost.add('GET /api/branches')
    const events: { type: string }[] = []
    sync.internal.listen((e) => events.push(e))
    timers.fireNext()
    const next = FakeSocket.last()
    next.open()
    next.receive({ type: 'error', code: 'not_found', message: 'There is no such Branch.' })
    await settle()
    expect(snap()).toMatchObject({ status: 'error', error: 'There is no such Branch.' })
    expect(next.closed).toBe(true)
    expect(events.map((e) => e.type)).toEqual(['rewound'])
    expect(timers.pending).toHaveLength(1) // the Branch list
    expect(await settled(sync.submit([card('b')]))).toMatchObject({ status: 404 })
    net.lost.clear()
    timers.fireNext()
    await settle()
    expect(branchesStore.getState().branches.map((b) => b.name)).toEqual(['main'])
    expect(snap().status).toBe('error')
    expect(timers.pending).toEqual([])
  })

  describe('and has reached our number, when this window has seen no Change since it loaded the Board', () => {
    const boards = () => gets('main-id/board').length

    /** Cards a and b in the Board as loaded, nothing seen live; then the connection drops. */
    async function loadThenDrop() {
      server.commit([card('a')], OTHER.id)
      server.commit([card('b')], OTHER.id)
      const ws = await openLive()
      ws.drop()
    }

    it.each([
      ['the same number again', 1],
      ['more', 3],
    ])('is noticed by the last Change the Board named: %s', async (_, others) => {
      await loadThenDrop()
      server.putBack(1)
      for (let i = 0; i < others; i++) server.commit([card(`x${i}`)], OTHER.id)
      const events: { type: string }[] = []
      sync.internal.listen((e) => events.push(e))
      await subscribeAgain()
      await settle()
      expect(ids()).toEqual(['a', ...Array.from({ length: others }, (_, i) => `x${i}`)])
      expectSynced()
      expect(events.at(-1)).toEqual({ type: 'rewound', seq: 1 + others })
    })

    it('costs one question for one Change per reconnect when nothing was lost, and none on opening', async () => {
      server.commit([card('a')], OTHER.id)
      server.commit([card('b')], OTHER.id)
      const ws = await openLive()
      expect(gets('/changes')).toHaveLength(0)
      ws.drop()
      await subscribeAgain()
      expect(snap().status).toBe('live')
      await settle()
      expect(gets('/changes').map((r) => r.path)).toEqual(['/api/branches/main-id/changes?after=1&before=2'])
      expect(boards()).toBe(1)
      expectSynced()
    })

    it('is noticed when an edit was put on it before the socket is back', async () => {
      await loadThenDrop()
      server.putBack(1)
      server.commit([card('x')], OTHER.id)
      await sync.submit([card('mine')]) // Change 3: it fits here by number
      await subscribeAgain()
      await settle()
      expect(ids()).toEqual(['a', 'mine', 'x'])
      expectSynced()
    })

    it('is noticed when the first connections after the Board failed', async () => {
      server.commit([card('a')], OTHER.id)
      server.commit([card('b')], OTHER.id)
      await sync.open()
      FakeSocket.last().drop()
      server.putBack(1)
      server.commit([card('x')], OTHER.id)
      await subscribeAgain()
      await settle()
      expect(ids()).toEqual(['a', 'x'])
      expectSynced()
    })

    it('is noticed after a whole Board was fetched on the way', async () => {
      const ws = await openLive()
      server.failChanges = true
      server.commit([card('a')], OTHER.id)
      ws.receive(server.external([card('b')])) // a gap: the Board is taken whole
      await settle()
      expect(boards()).toBe(2)
      server.failChanges = false
      ws.drop()
      server.putBack(0)
      server.commit([card('x')], OTHER.id)
      server.commit([card('y')], OTHER.id)
      await subscribeAgain()
      await settle()
      expect(ids()).toEqual(['x', 'y'])
      expectSynced()
    })

    it('is noticed again after a first loss', async () => {
      await loadThenDrop()
      server.putBack(1)
      const ws = await subscribeAgain()
      await settle()
      expect(ids()).toEqual(['a'])
      ws.drop()
      server.putBack(0)
      server.commit([card('x')], OTHER.id)
      await subscribeAgain()
      await settle()
      expect(ids()).toEqual(['x'])
      expectSynced()
    })

    it('a Branch without a Change of its own has nothing to lose: nothing is asked', async () => {
      const ws = await openLive()
      ws.drop()
      await subscribeAgain()
      await settle()
      expect(gets('/changes')).toHaveLength(0)
      expectSynced()
    })

    it('stays as it was with a server that does not name the last Change', async () => {
      server.oldBoard = true
      await loadThenDrop()
      await subscribeAgain()
      await settle()
      expect(gets('/changes')).toHaveLength(0)
      expect(boards()).toBe(1)
      expectSynced()
      // what was seen live is still known by its id
      FakeSocket.last().receive(server.external([card('c')]))
      FakeSocket.last().drop()
      server.putBack(2)
      server.commit([card('x')], OTHER.id)
      await subscribeAgain()
      await settle()
      expect(ids()).toEqual(['a', 'b', 'x'])
      expectSynced()
    })
  })

  describe('and answers an edit while the browser still believes the old connection open', () => {
    /** Cards a and b here; the server is another one with as many Changes, and nobody has told. */
    async function deaf() {
      server.commit([card('a')], OTHER.id)
      const ws = await openLive()
      ws.receive(server.external([card('b')]))
      server.putBack(1)
      server.commit([card('x')], OTHER.id)
      return ws
    }

    it('is noticed when that connection ends', async () => {
      const ws = await deaf()
      await sync.submit([card('m1')]) // Change 3: it follows on by number
      await sync.submit([card('m2')])
      ws.drop()
      await subscribeAgain()
      await settle()
      expect(ids()).toEqual(['a', 'm1', 'm2', 'x'])
      expectSynced()
      // one request for all of it: the Change before the first edit, up to the last
      expect(gets('/changes').map((r) => r.path)).toEqual(['/api/branches/main-id/changes?after=1&before=4'])
    })

    it('is noticed after a Restore, a Merge or an accepted Suggestion as well', async () => {
      const ws = await deaf()
      const before = sync.internal.target()!
      const changes = server.commit([card('y')], ME.id)
      expect(sync.internal.confirm(before.token, server.seq, changes, before.asked)).toBe(true)
      ws.drop()
      await subscribeAgain()
      await settle()
      expect(ids()).toEqual(['a', 'x', 'y'])
      expectSynced()
    })

    it('costs nothing once the connection has brought the edit: the server at its other end took it', async () => {
      const ws = await openLive()
      for (const id of ['a', 'b', 'c']) {
        await sync.submit([card(id)])
        ws.receive(server.lastPostFrame!)
      }
      ws.drop()
      await subscribeAgain()
      await settle()
      expect(gets('/changes').map((r) => r.path)).toEqual(['/api/branches/main-id/changes?after=2&before=3'])
      expectSynced()
    })

    it('is told from an edit whose frame was only late', async () => {
      const ws = await openLive()
      ws.receive(server.external([card('a')]))
      await sync.submit([card('b')])
      ws.drop() // before its frame
      await subscribeAgain()
      expect(snap().status).toBe('live')
      await settle()
      expect(gets('/changes').map((r) => r.path)).toEqual(['/api/branches/main-id/changes?after=0&before=2'])
      expect(gets('main-id/board')).toHaveLength(1)
      expectSynced()
    })
  })

  describe('is not one that only dropped twice', () => {
    it('with an edit answered between the drops, and nothing getting through at first', async () => {
      server.commit([card('a')], OTHER.id)
      const ws = await openLive()
      const events: string[] = []
      sync.internal.listen((e) => events.push(e.type))
      const slow = deferred()
      server.gate = slow.promise
      const mine = settled(sync.submit([ops.setText('a', 'title', 'mine')])) // sent on the first connection
      ws.drop()
      const next = await subscribeAgain()
      await settle()
      const net = wire()
      net.lost.add('/changes')
      slow.release() // taken and answered on the second; its frame is still on its way
      expect(await mine).toBe('taken')
      await settle()
      next.drop() // when that goes too
      net.lost.clear()
      server.requests = []
      await subscribeAgain()
      await settle()
      expectSynced()
      expect(events).toEqual(['changes']) // the edit: nothing was lost, so Undo keeps its lists
      expect(gets('/board')).toHaveLength(0)
      expect(gets('/changes').map((r) => r.path)).toEqual(['/api/branches/main-id/changes?after=0&before=2'])
    })
  })

  describe('and an answer of the one before it arrives after the new connection', () => {
    it('a whole Board is asked about, though it fits by number', async () => {
      await openThenDrop()
      server.putBack(1)
      server.commit([card('old')], OTHER.id)
      const answer = deferred()
      wire().held.push({ needle: 'main-id/board', until: answer.promise })
      const next = await subscribeAgain() // behind: its Board is asked for, and answered as of 2
      await settle()
      next.drop()
      server.putBack(1)
      server.commit([card('x')], OTHER.id) // two Changes again
      await subscribeAgain()
      answer.release()
      await settle()
      expect(ids()).toEqual(['a', 'x'])
      expectSynced()
    })

    it('a whole Board does not hide what the connection has told of since', async () => {
      await openThenDrop()
      const answer = deferred()
      const net = wire()
      const inner = globalThis.fetch
      net.held.push({ needle: 'main-id/board', until: answer.promise })
      vi.stubGlobal('fetch', async (path: string, init?: RequestInit) => {
        if (!path.endsWith('/changes?after=2')) return inner(path, init)
        vi.stubGlobal('fetch', inner)
        server.putBack(1) // while the Changes before that edit are asked for
        server.commit([card('x')], OTHER.id)
        throw new TypeError('connection reset')
      })
      server.commit([card('d')], OTHER.id)
      const mine = settled(sync.submit([card('mine')])) // Change 5: 4 is missing here, and then the Board is asked for
      await settle()
      for (const id of ['y', 'z', 'v', 'w']) server.commit([card(id)], OTHER.id)
      await subscribeAgain() // 6 Changes, the last three as frames
      answer.release() // the Board as of 2
      await settle()
      await mine
      expect(ids()).toEqual(['a', 'v', 'w', 'x', 'y', 'z'])
      expectSynced()
    })

    it('a yes to whether it has our last Change does not count for the new one', async () => {
      await openThenDrop()
      const answer = deferred()
      wire().held.push({ needle: 'before=3', until: answer.promise })
      const next = await subscribeAgain()
      await settle()
      next.drop()
      server.putBack(1)
      server.commit([card('x')], OTHER.id)
      server.commit([card('y')], OTHER.id)
      await sync.submit([card('mine')]) // Change 4: it fits here by number
      answer.release()
      await settle()
      await subscribeAgain()
      await settle()
      expect(ids()).toEqual(['a', 'mine', 'x', 'y'])
      expectSynced()
    })
  })

  it('may lack the open Branch when a recovery asks: not asked for ever', async () => {
    server.fork('idea', { branch: 'main-id', seq: 0 })
    await sync.open('idea')
    const ws = FakeSocket.last()
    ws.open()
    ws.receive({ type: 'subscribed', branch: 'idea-id', seq: 0 })
    server.commit([card('a')], OTHER.id, 'idea')
    const frame = server.external([card('b')], OTHER.id, 'idea')
    server.all = server.all.filter((b) => b.info.name !== 'idea')
    ws.receive(frame)
    await settle()
    expect(snap().status).toBe('error')
    expect(ws.closed).toBe(true)
    expect(timers.pending).toEqual([])
    expect(branchesStore.getState().branches.map((b) => b.name)).toEqual(['main'])
  })
})

describe('randomised: drops, lost answers and servers put back', () => {
  /** Every other run has no server put back: there nothing may ever look like one. */
  const safe = (seed: number) => seed % 2 === 0

  /** Plays one run and says what happened, so that a failing seed can be read. */
  async function run(seed: number): Promise<string[]> {
    let state = seed * 2654435761
    const rnd = (n: number) => {
      state = (Math.imul(state ^ (state >>> 15), 2246822519) + 0x9e3779b9) | 0
      return (state >>> 0) % n
    }
    const story: string[] = []
    let putBacks = 0
    let falseLosses = 0
    sync.internal.listen((e) => {
      if (e.type !== 'rewound' || putBacks > 0) return
      falseLosses++
      story.push('*** taken for a server put back')
    })
    // The network: an answer is lost, late or in time, also one of a server that has gone away since.
    let down = 0
    let calm = true // while the Board opens
    let dying: (() => void)[] = []
    vi.stubGlobal('fetch', async (path: string, init?: RequestInit) => {
      if (rnd(100) < down) throw new TypeError('offline')
      const before = server.seq
      const res = await server.fetch(path, init)
      if (server.seq > before) broadcast(server.lastPostFrame!)
      if (calm || rnd(3) > 0) return res
      return new Promise<Response>((ok, no) => {
        dying.push(() => (rnd(2) ? ok(res) : no(new TypeError('reset'))))
      })
    })
    const release = (all: boolean) => {
      const some = dying
      dying = []
      for (const go of some) {
        if (all || rnd(2)) go()
        else dying.push(go)
      }
    }
    // The socket: frames arrive in order, some time after they are sent.
    let line: ServerFrame[] = []
    let connected = false
    let cut = false // the server at the other end is gone, and the browser has not noticed
    const deliver = (n: number) => {
      for (const f of line.splice(0, n)) FakeSocket.last().receive(f)
    }
    const drop = () => {
      line = []
      connected = false
      cut = false
      FakeSocket.last().drop()
    }
    const connect = () => {
      while (!connected) {
        timers.fireNext()
        const ws = FakeSocket.last()
        if (ws.sent.length > 0 || ws.closed) continue // it was another timer
        ws.open()
        const sub = ws.sent.at(-1)
        if (sub?.type !== 'subscribe') continue
        connected = true
        line = [{ type: 'subscribed', branch: 'main-id', seq: server.seq }]
        if (sub.after < server.seq) line.push(server.frameFor(server.log.slice(sub.after)))
      }
    }
    const broadcast = (f: ServerFrame) => {
      if (connected && !cut) line.push(f)
    }
    for (let i = rnd(3); i >= 0; i--) server.commit([card(`first${i}`)], OTHER.id)
    await openLive()
    calm = false
    connected = true
    const ends: Promise<unknown>[] = []
    let n = 0
    for (let step = 0; step < 30; step++) {
      const what = rnd(10)
      if (what < 3) {
        broadcast(server.external([card(`t${seed}-${n++}`)]))
        story.push(`theirs ${server.seq}`)
      } else if (what < 5) {
        ends.push(settled(sync.submit([card(`m${seed}-${n++}`)])))
        await settle()
        story.push(`mine ${server.seq}`)
      } else if (what === 5) {
        deliver(1 + rnd(3))
        story.push('frames')
      } else if (what === 6) {
        release(false)
        story.push('answers')
      } else if (what === 7) {
        if (connected && FakeSocket.last().sent.length > 0) drop()
        else if (!connected) connect()
        story.push(connected ? 'connected' : 'dropped')
      } else if (what === 8) {
        down = [0, 0, 50, 100][rnd(4)]!
        story.push(`down ${down}`)
      } else if (server.seq > 0 && !safe(seed)) {
        putBacks++
        if (connected && rnd(3) === 0) cut = true
        else if (connected) drop()
        if (rnd(3) > 0) release(true)
        const to = rnd(server.seq + 1)
        server.putBack(to)
        for (let i = rnd(4); i > 0; i--) server.commit([card(`t${seed}-${n++}`)], OTHER.id)
        story.push(`put back to ${to}, now ${server.seq}${cut ? ', not noticed' : ''}`)
      }
      await settle()
    }
    // Everything works again: whatever was missed comes in.
    down = 0
    const before = server.seq
    if (cut) drop()
    if (!connected) connect()
    for (let i = 0; i < 40; i++) {
      release(true)
      await settle()
      deliver(line.length)
      await settle()
      if (timers.pending.length > 0) timers.fireNext()
      await settle()
    }
    story.push(`end ${before} → ${server.seq}`)
    // Every edit has ended, and what is shown is what the server has.
    const open = await Promise.race([Promise.all(ends).then(() => 0), settle().then(() => 1)])
    if (open) story.push('an edit never ended')
    if (snap().status !== 'live') story.push(`status ${snap().status}`)
    if (snap().pending !== 0) story.push(`pending ${snap().pending}`)
    if (timers.pending.length > 0) story.push('a timer is left')
    const [shown, real] = [Object.keys(sync.internal.entities()).sort().join(), Object.keys(server.entities).sort().join()]
    const wrong = falseLosses > 0 || open || snap().status !== 'live' || snap().pending !== 0 || timers.pending.length > 0 || shown !== real || snap().seq !== server.seq
    return wrong ? [`seed ${seed}`, ...story, `shown ${snap().seq}: ${shown}`, `server ${server.seq}: ${real}`] : []
  }

  it('the window ends up with the server’s Board, every edit has an end, and no timer is left', async () => {
    const wrong: string[][] = []
    for (let seed = FIRST_SEED; seed < FIRST_SEED + SEEDS && wrong.length < 3; seed++) {
      sync.close()
      server = new FakeServer()
      FakeSocket.all = []
      timers.pending = []
      sync = createBoardSync({ WebSocketCtor: FakeSocket, setTimer: timers.set, clearTimer: timers.clear, socketUrl: () => 'ws://test/api/ws' })
      const failed = await run(seed)
      if (failed.length > 0) wrong.push(failed)
    }
    expect(wrong).toEqual([])
  }, Math.max(30_000, SEEDS * 10)) // a busy computer is no failure
})

describe('snapshot identity', () => {
  it('is stable when an irrelevant store update happens', async () => {
    const ws = await openLive()
    await sync.submit([card('a')])
    ws.receive({ type: 'presence', branch: 'main-id', members: ['me'] })
    const before = snap()
    membersStore.setState({ members: [OTHER] }) // does not change who is present
    sessionStore.setState({ status: 'signed_in', member: { ...ME } }, true) // same role, new object
    expect(snap().cards).toBe(before.cards)
    expect(snap().frames).toBe(before.frames)
    expect(snap().connections).toBe(before.connections)
  })

  it('keeps untouched arrays when only one kind changes', async () => {
    const ws = await openLive()
    await sync.submit([card('a'), ops.createFrame({ id: 'f', x: 0, y: 0, w: 5, h: 5 })])
    const before = snap()
    ws.receive(server.external([ops.setText('a', 'title', 'x')]))
    expect(snap().cards).not.toBe(before.cards)
    expect(snap().frames).toBe(before.frames)
  })

  it('does not notify subscribers for a duplicate frame', async () => {
    const ws = await openLive()
    const frame = server.external([card('a')])
    ws.receive(frame)
    const listener = vi.fn()
    const off = sync.store.subscribe(listener)
    ws.receive(frame)
    off()
    expect(listener).not.toHaveBeenCalled()
  })
})

describe('session end', () => {
  it('closes the Board when the session turns signed_out', async () => {
    const ws = await openLive()
    sessionStore.setState({ status: 'signed_out' }, true)
    expect(snap().status).toBe('idle')
    expect(ws.closed).toBe(true)
  })
})
