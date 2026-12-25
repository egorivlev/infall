// M18: Comments and For you against the fake server, through the real Board layer's socket.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { sync } from './board-sync'
import { comments, commentsInternal, forYou, MAX_COMMENT } from './comments'
import { newId } from './ops'
import { membersStore } from './people'
import { sessionStore } from './session-store'
import { FakeServer, FakeSocket, GUEST, ME, OTHER, settle } from './testing'
import { workspaceStore } from './workspace'

let server: FakeServer
const state = () => commentsInternal.store.getState()
const thread = (card: string) => state().threads[card]
const asked = (path: string) => server.requests.filter((r) => r.method === 'GET' && r.path === path).length

async function openLive() {
  await sync.open()
  const ws = FakeSocket.last()
  ws.open()
  ws.receive({ type: 'subscribed', branch: server.branch.id, seq: server.seq })
  await settle()
  return ws
}

beforeEach(() => {
  server = new FakeServer()
  FakeSocket.all = []
  vi.stubGlobal('fetch', server.fetch)
  vi.stubGlobal('WebSocket', FakeSocket)
  sessionStore.setState({ status: 'signed_out' }, true)
  sessionStore.setState({ status: 'signed_in', member: ME }, true)
  membersStore.setState({ members: [ME, OTHER] })
  commentsInternal.reset()
  server.now = 1000
})

afterEach(() => {
  sync.close()
  sessionStore.setState({ status: 'signed_out' }, true)
  vi.unstubAllGlobals()
})

describe('the counts for badges', () => {
  it('are one request when the Board opens, and one more per comments frame — never one per Card', async () => {
    server.addComment('c1', 'First', [], OTHER.id)
    server.addComment('c1', 'Second', [], OTHER.id)
    server.addComment('c2', 'Elsewhere', [], OTHER.id)
    const ws = await openLive()
    expect(asked('/api/comments/counts')).toBe(1)
    expect(state().counts).toEqual({ c1: { open: 2, resolved: false }, c2: { open: 1, resolved: false } })
    const c2 = state().counts.c2
    server.addComment('c1', 'Third', [], OTHER.id)
    ws.receive(server.commentsFrame('c1'))
    await settle()
    expect(asked('/api/comments/counts')).toBe(2)
    expect(state().counts.c1).toEqual({ open: 3, resolved: false })
    expect(state().counts.c2).toBe(c2) // unchanged badges keep their object: those Cards do not re-render
    expect(server.requests.some((r) => r.path.startsWith('/api/cards/'))).toBe(false)
  })

  it('a Guest never asks', async () => {
    sessionStore.setState({ status: 'signed_in', member: GUEST }, true)
    server.actor = GUEST
    await openLive()
    expect(asked('/api/comments/counts')).toBe(0)
    expect(asked('/api/for-you')).toBe(0)
  })
})

describe('a thread', () => {
  it('loads when watched, and follows its frame while watched', async () => {
    const ws = await openLive()
    server.addComment('c1', 'Is the bound tight?', [], OTHER.id)
    const stop = comments.watch('c1')
    expect(thread('c1')?.status).toBe('loading')
    await settle()
    expect(thread('c1')).toMatchObject({ status: 'ready', resolved: false })
    expect(thread('c1')!.comments.map((c) => c.text)).toEqual(['Is the bound tight?'])
    const first = thread('c1')!.comments[0]
    server.addComment('c1', 'It is.', [], OTHER.id)
    ws.receive(server.commentsFrame('c1'))
    await settle()
    expect(thread('c1')!.comments.map((c) => c.text)).toEqual(['Is the bound tight?', 'It is.'])
    expect(thread('c1')!.comments[0]).toBe(first)
    stop()
    const before = server.requests.length
    ws.receive(server.commentsFrame('c1'))
    await settle()
    expect(server.requests.slice(before).filter((r) => r.path.startsWith('/api/cards/'))).toEqual([])
  })

  it('posts with the mentions, edits, resolves, reopens and deletes', async () => {
    await openLive()
    comments.watch('c1')
    await settle()
    const posted = await comments.post('c1', '  @Other look at this  ', [OTHER.id, OTHER.id])
    expect(server.requests.find((r) => r.method === 'POST' && r.path === '/api/cards/c1/comments')?.body).toEqual({ text: '@Other look at this', mentions: [OTHER.id] })
    expect(thread('c1')!.comments).toEqual([posted])
    server.now = 2000
    await comments.edit(posted.id, 'Look again', [])
    expect(thread('c1')!.comments[0]).toMatchObject({ text: 'Look again', edited_at: 2000 })
    await comments.setResolved('c1', true)
    expect(thread('c1')!.resolved).toBe(true)
    expect(server.resolved.c1).toBe(true)
    await comments.setResolved('c1', false)
    expect(thread('c1')!.resolved).toBe(false)
    await comments.remove(posted.id)
    expect(thread('c1')!.comments).toEqual([])
    await settle()
    expect(state().counts.c1).toBeUndefined()
  })

  it('one whose answer was lost, posted again with its id, is there once', async () => {
    server.commentLost = true
    const id = newId()
    await expect(comments.post('c1', 'Once', [], id)).rejects.toMatchObject({ code: 'network' })
    await expect(comments.post('c1', 'Once', [], id)).resolves.toMatchObject({ id, text: 'Once' })
    expect(server.comments.map((c) => c.id)).toEqual([id])
    expect(commentsInternal.store.getState().threads.c1?.comments).toHaveLength(1)
  })

  it('a thread outlives its Card: any Card id is asked for as it is', async () => {
    await openLive()
    server.addComment('gone-card', 'Kept', [], OTHER.id)
    comments.watch('gone-card')
    await settle()
    expect(thread('gone-card')!.comments.map((c) => c.text)).toEqual(['Kept'])
  })

  it('refuses locally: empty, too long, Guests', async () => {
    await openLive()
    await expect(comments.post('c1', '   ')).rejects.toMatchObject({ status: 400 })
    await expect(comments.post('c1', 'x'.repeat(MAX_COMMENT + 1))).rejects.toMatchObject({ status: 400 })
    await expect(comments.post('c1', 'x'.repeat(MAX_COMMENT))).resolves.toBeTruthy()
    sessionStore.setState({ status: 'signed_in', member: GUEST }, true)
    await expect(comments.post('c1', 'hi')).rejects.toMatchObject({ status: 403, code: 'forbidden' })
  })

  it('passes on the server’s refusal (someone else’s Comment)', async () => {
    await openLive()
    const theirs = server.addComment('c1', 'Mine', [], OTHER.id)
    comments.watch('c1')
    await settle()
    await expect(comments.edit(theirs.id, 'Changed')).rejects.toMatchObject({ status: 403 })
    expect(thread('c1')!.comments[0]!.text).toBe('Mine')
  })

  it('in a moved Workspace every write is refused without asking', async () => {
    await openLive()
    workspaceStore.setState({ ...workspaceStore.getState(), readOnly: true }, true)
    const before = server.requests.length
    await expect(comments.post('c1', 'hi')).rejects.toMatchObject({ status: 403, code: 'moved' })
    await expect(comments.setResolved('c1', true)).rejects.toMatchObject({ code: 'moved' })
    expect(server.requests.length).toBe(before)
    workspaceStore.setState({ ...workspaceStore.getState(), readOnly: false }, true)
  })
})

describe('For you', () => {
  it('loads with the Board; a for_you frame with more brings the new mention once, for the notice', async () => {
    server.addComment('c1', 'Old @Me', [ME.id], OTHER.id)
    const ws = await openLive()
    expect(state().forYou).toMatchObject({ status: 'ready', unseen: 1 })
    const told: string[] = []
    const off = forYou.onMention((i) => told.push(i.comment))
    server.now = 5000
    const fresh = server.addComment('c2', 'New @Me', [ME.id], OTHER.id)
    ws.receive(server.forYouFrame())
    await settle()
    expect(state().forYou.items.map((i) => i.comment)).toEqual([fresh.id, state().forYou.items[1]!.comment])
    expect(state().forYou.unseen).toBe(2)
    expect(told).toEqual([fresh.id])
    off()
  })

  it('keeps the snippet as given: text, null for a deleted Comment, absent from an older server', async () => {
    server.now = 1
    const a = server.addComment('c1', 'a', [ME.id], OTHER.id)
    server.now = 2
    const b = server.addComment('c1', 'b', [ME.id], OTHER.id)
    server.now = 3
    server.addComment('c1', 'c', [ME.id], OTHER.id)
    const real = server.forYouOf.bind(server)
    server.forYouOf = (member) =>
      real(member).map((i) => (i.comment === a.id ? { ...i, snippet: null } : i.comment === b.id ? { ...i, snippet: 7 as unknown as string } : i))
    await openLive()
    expect(state().forYou.items.map((i) => i.snippet)).toEqual(['c', undefined, null])
    expect('snippet' in state().forYou.items[1]!).toBe(false)
  })

  it('seen marks that one and every older one, at once', async () => {
    server.now = 1
    const a = server.addComment('c1', 'a', [ME.id], OTHER.id)
    server.now = 2
    const b = server.addComment('c1', 'b', [ME.id], OTHER.id)
    server.now = 3
    const c = server.addComment('c2', 'c', [ME.id], OTHER.id)
    await openLive()
    expect(state().forYou.items.map((i) => i.comment)).toEqual([c.id, b.id, a.id])
    const seeing = forYou.seen(b.id)
    expect(state().forYou.items.map((i) => i.seen)).toEqual([false, true, true])
    expect(state().forYou.unseen).toBe(1)
    await seeing
    expect(server.requests.at(-1)).toMatchObject({ method: 'POST', path: '/api/for-you/seen', body: { up_to: b.id } })
    expect(server.forYouOf().map((i) => i.seen)).toEqual([false, true, true])
  })

  it('a failed seen takes the marks back', async () => {
    server.addComment('c1', 'a', [ME.id], OTHER.id)
    await openLive()
    const id = state().forYou.items[0]!.comment
    server.commentFail = { status: 500, code: 'internal' }
    await expect(forYou.seen(id)).rejects.toMatchObject({ status: 500 })
    expect(state().forYou.unseen).toBe(1)
  })

  it('is forgotten when the session changes hands', async () => {
    server.addComment('c1', 'a', [ME.id], OTHER.id)
    await openLive()
    expect(state().forYou.unseen).toBe(1)
    sessionStore.setState({ status: 'signed_in', member: OTHER }, true)
    expect(state().forYou).toEqual({ status: 'idle', items: [], unseen: 0 })
    expect(state().counts).toEqual({})
  })
})

describe('after a reconnect that could not bring them', () => {
  let down: string[] = [] // paths that fail
  const status = () => sync.store.getState().snapshot.status

  async function reconnect(ws: FakeSocket) {
    ws.drop()
    await vi.advanceTimersByTimeAsync(1000)
    const next = FakeSocket.last()
    next.open()
    next.receive({ type: 'subscribed', branch: server.branch.id, seq: server.seq })
    await settle()
    return next
  }

  beforeEach(() => {
    vi.useFakeTimers()
    down = []
    vi.stubGlobal('fetch', async (path: string, init?: RequestInit) => {
      const res = await server.fetch(path, init)
      if (down.includes(path)) throw new Error('down')
      return res
    })
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  it('the counts, For you and the open thread are tried again until they are in, each for itself, and the state says so', async () => {
    server.addComment('c1', 'First', [], OTHER.id)
    const ws = await openLive()
    const stop = comments.watch('c1')
    await settle()
    const told: string[] = []
    const off = forYou.onMention((i) => told.push(i.comment))
    down = ['/api/comments/counts', '/api/for-you', '/api/cards/c1/comments']
    server.now = 5000
    const mention = server.addComment('c1', 'While away @Me', [ME.id], OTHER.id)
    await reconnect(ws)
    expect(status()).toBe('reconnecting')
    expect(thread('c1')).toMatchObject({ status: 'ready' }) // what was there stays
    expect(thread('c1')!.comments).toHaveLength(1)
    expect(vi.getTimerCount()).toBe(3)
    down = ['/api/for-you']
    await vi.advanceTimersByTimeAsync(1000)
    expect(state().counts.c1).toEqual({ open: 2, resolved: false })
    expect(thread('c1')!.comments).toHaveLength(2)
    expect(told).toEqual([])
    expect(status()).toBe('reconnecting')
    expect(vi.getTimerCount()).toBe(1)
    down = []
    await vi.advanceTimersByTimeAsync(2000)
    expect(state().forYou).toMatchObject({ status: 'ready', unseen: 1 })
    expect(told).toEqual([mention.id]) // the notice comes with it
    expect(status()).toBe('live')
    expect(vi.getTimerCount()).toBe(0)
    expect(['/api/comments/counts', '/api/for-you', '/api/cards/c1/comments'].map(asked)).toEqual([3, 4, 3])
    off()
    stop()
  })

  it('so are those a frame says are new', async () => {
    const ws = await openLive()
    comments.watch('c1')
    await settle()
    down = ['/api/comments/counts', '/api/for-you', '/api/cards/c1/comments']
    server.addComment('c1', 'New @Me', [ME.id], OTHER.id)
    ws.receive(server.commentsFrame('c1'))
    ws.receive(server.forYouFrame())
    await settle()
    expect(status()).toBe('reconnecting')
    down = []
    await vi.advanceTimersByTimeAsync(1000)
    expect(state().counts.c1).toEqual({ open: 1, resolved: false })
    expect(thread('c1')!.comments).toHaveLength(1)
    expect(state().forYou.items).toHaveLength(1)
    expect(status()).toBe('live')
  })

  /** Opens another Branch while they are owed, or while the connection is down, and brings its connection up. */
  async function openOther() {
    await sync.open('try')
    await settle()
    const next = FakeSocket.last()
    next.open()
    next.receive({ type: 'subscribed', branch: 'try-id', seq: 0 })
    await settle()
  }
  it.each(['they are still owed', 'the connection is down'] as const)('another Branch opened while %s: they are not forgotten', async (when) => {
    server.fork('try', { branch: 'main-id', seq: 0 })
    server.addComment('c1', 'First', [], OTHER.id)
    const ws = await openLive()
    comments.watch('c1')
    await settle()
    const told: string[] = []
    const off = forYou.onMention((i) => told.push(i.comment))
    down = ['/api/comments/counts', '/api/for-you', '/api/cards/c1/comments']
    server.now = 5000
    const mention = server.addComment('c1', 'While away @Me', [ME.id], OTHER.id)
    if (when === 'they are still owed') await reconnect(ws)
    else ws.drop()
    await openOther()
    expect(status()).toBe('reconnecting') // what is shown is from before
    down = []
    await vi.advanceTimersByTimeAsync(2000)
    expect(state().counts.c1).toEqual({ open: 2, resolved: false })
    expect(thread('c1')!.comments).toHaveLength(2)
    expect(state().forYou).toMatchObject({ status: 'ready', unseen: 1 })
    expect(told).toEqual([mention.id])
    expect(status()).toBe('live')
    expect(vi.getTimerCount()).toBe(0)
    off()
  })
  it('another Branch opened as usual asks for each once', async () => {
    server.fork('try', { branch: 'main-id', seq: 0 })
    await openLive()
    const before = ['/api/comments/counts', '/api/for-you'].map(asked)
    await openOther()
    expect(['/api/comments/counts', '/api/for-you'].map(asked)).toEqual(before.map((n) => n + 1))
    expect(status()).toBe('live')
  })
  it('are refetched when the first connection after opening failed', async () => {
    await sync.open()
    await settle()
    server.addComment('c1', 'Meanwhile @Me', [ME.id], OTHER.id)
    await reconnect(FakeSocket.last())
    expect(state().counts.c1).toEqual({ open: 1, resolved: false })
    expect(state().forYou.unseen).toBe(1)
  })

  it('a thread nobody looks at any more is not asked for', async () => {
    const ws = await openLive()
    const stop = comments.watch('c1')
    await settle()
    down = ['/api/cards/c1/comments']
    await reconnect(ws)
    expect(status()).toBe('reconnecting')
    stop()
    const before = asked('/api/cards/c1/comments')
    await vi.advanceTimersByTimeAsync(1000)
    expect(asked('/api/cards/c1/comments')).toBe(before)
    expect(status()).toBe('live')
    expect(vi.getTimerCount()).toBe(0)
  })

  it.each(['close', 'sign out'] as const)('nothing is left running on %s', async (how) => {
    const ws = await openLive()
    comments.watch('c1')
    await settle()
    down = ['/api/comments/counts', '/api/for-you', '/api/cards/c1/comments']
    await reconnect(ws)
    expect(vi.getTimerCount()).toBe(3)
    if (how === 'close') sync.close()
    else sessionStore.setState({ status: 'signed_out' }, true)
    expect(vi.getTimerCount()).toBe(0)
    const before = server.requests.length
    await vi.advanceTimersByTimeAsync(60_000)
    expect(server.requests).toHaveLength(before)
  })

  it('what comes while one is asked for is asked for once more after it, not beside it', async () => {
    const ws = await openLive()
    let release!: () => void
    const slow = new Promise<void>((r) => (release = r))
    let open = 0
    let most = 0
    vi.stubGlobal('fetch', async (path: string, init?: RequestInit) => {
      if (path !== '/api/comments/counts') return server.fetch(path, init)
      most = Math.max(most, ++open)
      const res = await server.fetch(path, init)
      await slow
      open--
      return res
    })
    const before = asked('/api/comments/counts')
    for (const text of ['one', 'two', 'three']) {
      server.addComment('c1', text, [], OTHER.id)
      ws.receive(server.commentsFrame('c1'))
    }
    await settle()
    release()
    await settle()
    expect(asked('/api/comments/counts')).toBe(before + 2)
    expect(state().counts.c1).toEqual({ open: 3, resolved: false })
    // nor beside one the interface asks for itself
    server.addComment('c1', 'four', [], OTHER.id)
    const own = comments.reloadCounts()
    ws.receive(server.commentsFrame('c1'))
    await own
    await settle()
    expect(most).toBe(1)
    expect(state().counts.c1).toEqual({ open: 4, resolved: false })
  })
})

describe('a Comment the server took although the session ended meanwhile', () => {
  it('is said to be in, and is not put into the next session’s thread', async () => {
    let answer!: () => void
    server.commentGate = new Promise<void>((done) => (answer = done))
    const posted = comments.post('c1', 'Once')
    await settle()
    sessionStore.setState({ status: 'signed_out' }, true)
    sessionStore.setState({ status: 'signed_in', member: ME }, true)
    answer()
    expect((await posted).text).toBe('Once')
    expect(commentsInternal.store.getState().threads.c1?.comments ?? []).toEqual([])
  })
})
