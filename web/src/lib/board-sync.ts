// The Board store: server truth (`confirmed` + `seq`) plus a queue of optimistic batches.
// What the UI sees is `confirmed` with the pending batches re-applied on top.
// A Guest (api.md §13) has no Changes: its Board comes whole, without deleted entities, and is fetched again
// whenever the socket says `refresh`.
// Whatever this window misses is fetched by `recover`, until it is in; a server put back from a backup is noticed by
// the rule at `ask` (CONTRACT.md, "Never behind while it says Synced").
import { useStore } from 'zustand'
import { createStore } from 'zustand/vanilla'
import type { Editors, Entities, PageIndex, SnapshotParts } from './board-state'
import { applyOps, EMPTY_INDEX, EMPTY_PAGE, toPage, toPageIndex, toSnapshotParts } from './board-state'
import { branchesStore, setBranches } from './branches-store'
import { ApiError, MOVED_SENTENCE, request } from './http'
import { membersStore, members as membersApi } from './people'
import { sessionStore } from './session-store'
import { findSourceIn } from './sources'
import { setTodos, todos as todosApi } from './todos'
import { workspaceStore } from './workspace'
import type {
  BoardResponse,
  BoardSnapshot,
  BoardStatus,
  BranchInfo,
  Change,
  ChangesResponse,
  Checkpoint,
  ClientFrame,
  Member,
  Op,
  PageVM,
  ServerFrame,
  SourceVM,
  Suggestion,
} from './types'

export type SocketLike = {
  send(data: string): void
  close(): void
  onopen: (() => void) | null
  onmessage: ((ev: { data: unknown }) => void) | null
  onclose: (() => void) | null
  onerror: (() => void) | null
}

export type BoardSyncOptions = {
  WebSocketCtor?: new (url: string) => SocketLike
  setTimer?: (fn: () => void, ms: number) => unknown
  clearTimer?: (handle: unknown) => void
  socketUrl?: () => string
}

type Batch = {
  ops: Op[]
  resolve: (r: ChangesResponse) => void
  reject: (e: unknown) => void
  inflight: boolean
  echoed: boolean // its Changes already arrived over the socket; hidden from the overlay
}

/** A batch the server took whose Changes `confirmed` does not hold yet: what is before them is still missing. */
type Landed = { ops: Op[]; seq: number }

/** A batch answered after a loss was noticed: whether the server that is there now took it is still to be asked. */
type Unsure = { batch: Batch; answer: ChangesResponse; id: string }

/** A Change known here, by its place in the Branch. */
type Known = { readonly seq: number; readonly id: string }

/** What was known when a request was sent (see `ask`). */
export type Asked = { told: number; losses: number; links: number }

type Applied = 'applied' | 'stale' | 'gap' | 'bad'

/**
 * What the Board layer tells History (internal, not part of the UI surface).
 * `changes`: Changes the server confirmed, each exactly once and in order; `seq` is the head after them, so
 * `seq - changes.length` is the head before. An empty list with a higher `seq` means the Board was refetched
 * and the Changes in between were never seen here.
 * `rewound`: the server no longer has all the Changes told of before (it was put back from a backup), or no longer
 * has the Branch: the Board was taken as the server has it, at `seq`, and nothing told before can be relied on.
 */
export type SyncEvent =
  | { type: 'changes'; seq: number; changes: Change[] }
  | { type: 'rewound'; seq: number }
  | { type: 'checkpoint'; checkpoint: Checkpoint }

/**
 * What the Board layer tells the Suggestions of the open Branch (internal). `opened`: a Board is loaded;
 * `reconnected`: the socket is subscribed again after a drop, so frames may have been missed; `closed`: the Board
 * closed or is switching Branch; `suggestions`: the server's list for the open Branch, from its frame.
 */
export type BoardEvent =
  | { type: 'opened' }
  | { type: 'reconnected' }
  | { type: 'closed' }
  | { type: 'suggestions'; suggestions: Suggestion[] }
  | { type: 'comments'; card: string } // M18: the `comments` frame (any Branch: Comments are outside versioning)
  | { type: 'for_you'; count: number } // M18: the `for_you` frame

/**
 * Told of every batch `submit` takes, at the moment it is taken (internal; Undo records its steps here): the ops,
 * the Board as the UI saw it just before (`before`, optimistic edits included) and just after. What it returns is
 * called once when the batch settles: with the server's answer — the batch's own Changes and the head after them —
 * or with null when it was refused, dropped or the Board closed.
 */
export type BatchObserver = (batch: {
  ops: readonly Op[]
  before: Entities
  after: Entities
  branch: string
  token: number
}) => ((result: ChangesResponse | null) => void) | void

const MAX_OPS = 200
const BACKOFF_START = 1000
const BACKOFF_CAP = 15000
/** How soon after the Board its first connection is taken to have followed it at once, in ms. */
const AT_ONCE = 5000
const NO_ITEMS: never[] = []
const NO_EDITORS: Editors = new Map()

type Claim = { card: string; member: string; since: number }
/** What the hooks read: the Board, and beside it what Pages are made of (a Page edit leaves `snapshot` alone). */
export type BoardState = { snapshot: BoardSnapshot; pages: PageIndex; editors: Editors }

function defaultSocketUrl(): string {
  const { protocol, host } = globalThis.location
  return `${protocol === 'https:' ? 'wss:' : 'ws:'}//${host}/api/ws`
}

function sameItems<T>(a: readonly T[], b: readonly T[]): boolean {
  return a.length === b.length && a.every((x, i) => x === b[i])
}

function sameSnapshot(a: BoardSnapshot, b: BoardSnapshot): boolean {
  const ka = Object.keys(a) as (keyof BoardSnapshot)[]
  const kb = Object.keys(b)
  return ka.length === kb.length && ka.every((k) => Object.is(a[k], b[k]))
}

const IDLE: BoardSnapshot = {
  status: 'idle',
  seq: 0,
  cards: NO_ITEMS,
  frames: NO_ITEMS,
  connections: NO_ITEMS,
  presence: NO_ITEMS,
  pending: 0,
  readOnly: false,
}

export function createBoardSync(options: BoardSyncOptions = {}) {
  const store = createStore<BoardState>(() => ({ snapshot: IDLE, pages: EMPTY_INDEX, editors: NO_EDITORS }))

  const setTimer = options.setTimer ?? ((fn, ms) => globalThis.setTimeout(fn, ms))
  const clearTimer = options.clearTimer ?? ((h) => globalThis.clearTimeout(h as number))
  const socketUrl = options.socketUrl ?? defaultSocketUrl
  const createSocket = (url: string): SocketLike => {
    const Ctor = options.WebSocketCtor ?? (globalThis.WebSocket as unknown as new (u: string) => SocketLike)
    return new Ctor(url)
  }

  let gen = 0 // bumped by open() and close(); async work from an older generation is dropped
  let loaded = false
  let status: BoardStatus = 'idle'
  let error: string | undefined
  let branch: BranchInfo | undefined
  let branchId = ''
  let confirmed: Entities = {}
  let seq = 0
  let queue: Batch[] = []
  let presenceIds: string[] = []
  let presence: Member[] = NO_ITEMS
  let parts: SnapshotParts = { cards: NO_ITEMS, frames: NO_ITEMS, connections: NO_ITEMS }
  let index: PageIndex = EMPTY_INDEX
  let view: Entities = confirmed
  let dirty = true
  let claims: Claim[] = [] // who holds which Page on this Branch, as the server last said
  let editors: Editors = NO_EDITORS // the same, without our own claim and with Members resolved
  let editing: string | null = null // the Card whose Page we claim
  let subscribed = false // the current socket has confirmed the subscription
  const pageCache = new Map<string, { cards: unknown; connections: unknown; index: PageIndex; editors: Editors; page: PageVM }>()
  let socket: SocketLike | null = null
  let timer: unknown = null
  let attempt = 0
  let told = 0 // the highest head of this Branch the server has told of; above `seq` while Changes are missing here
  let misfit = false // Changes came that do not apply here: only the Board helps
  let headId: string | null = null // the id of the Change at `seq`; null when there is none, or an older server did not name it
  // Changes the server may have lost since they were the last one known here, until it shows that it has them: by id,
  // so each once, and in no order. Raised again, one gets a new object: an answer settles only what it was asked for.
  const doubts = new Map<string, Known>()
  let unproven: { seq: number; id: string; next: string }[] = [] // the last Change known here when an answer over HTTP put `next` on it, until the connection brings `next` too
  let lost = false // the server no longer has what `confirmed` holds: its Board is to replace it
  let losses = 0 // how often that was noticed; tells what was asked before from what was asked after
  let noBranch = false // the server no longer has the open Branch
  let recount = false // since a loss, Checkpoints can have gone too: take the server's count as it is
  let links = 0 // how many connections have been subscribed; tells what was asked before the present one
  let heard = 0 // the highest head the present connection has told of
  let subscribing = { told: 0, losses: 0, links: 0, lost: false } // what was known when the current socket subscribed
  let landed: Landed[] = []
  let unsure: Unsure[] = []
  let unsubscribe: (() => void)[] = []
  const reloadTried = new Set<string>()
  const checkpointNames = new Set<string>() // Checkpoints of the open Branch met so far, for counting each once
  const listeners = new Set<(e: SyncEvent) => void>()
  const watchers = new Set<(e: BoardEvent) => void>()
  const observers = new Set<BatchObserver>()
  let wasLive = false // the socket has been subscribed at least once since open()
  let openedAt = 0 // when the Board came in
  let openedFor: string | null = null // the Member a Board was opened for before: their To-dos are shown already

  function emit(e: SyncEvent) {
    for (const fn of [...listeners]) fn(e)
  }

  function tell(e: BoardEvent) {
    for (const fn of [...watchers]) fn(e)
  }

  // A Guest: the Guest's path through the socket and the Board (api.md §13).
  const readOnly = () => {
    const s = sessionStore.getState()
    return s.status === 'signed_in' && s.member.role === 'guest'
  }
  // M18: a Local Workspace moved to a Team server refuses every write; a Member there reads as a Member otherwise.
  const moved = () => workspaceStore.getState().readOnly
  const base = () => `/api/branches/${encodeURIComponent(branchId)}`

  function resolvePresence(): Member[] {
    const list = membersStore.getState().members
    const s = sessionStore.getState()
    const out: Member[] = []
    for (const id of presenceIds) {
      const m = list.find((x) => x.id === id) ?? (s.status === 'signed_in' && s.member.id === id ? s.member : undefined)
      if (m) out.push(m)
    }
    return sameItems(presence, out) ? presence : out
  }

  function resolveEditors(): Editors {
    const list = membersStore.getState().members
    const s = sessionStore.getState()
    const me = s.status === 'signed_in' ? s.member.id : ''
    const out: Editors = new Map()
    let same = true
    for (const c of claims) {
      if (c.member === me || out.has(c.card)) continue
      const member = list.find((m) => m.id === c.member) ?? null
      const before = editors.get(c.card)
      const kept = before && before.member === member && before.memberId === c.member && before.since === c.since
      if (!kept) same = false
      out.set(c.card, kept ? before : { member, memberId: c.member, since: c.since })
    }
    if (out.size === 0) return NO_EDITORS
    return same && out.size === editors.size ? editors : out
  }

  // Asks for the Member list once per id we have no name for.
  function meet(ids: string[]) {
    const unknown = ids.filter((id) => !membersStore.getState().members.some((m) => m.id === id) && !reloadTried.has(id))
    if (unknown.length === 0 || readOnly()) return
    unknown.forEach((id) => reloadTried.add(id))
    membersApi.reload().catch(() => {})
  }

  // `confirmed`, and on it what the server has taken already, or may have.
  function taken(): Entities {
    let v = confirmed
    for (const l of [...landed, ...unsure.map((u) => u.batch)]) {
      const r = applyOps(v, l.ops)
      if (r.ok) v = r.entities
    }
    return v
  }

  function recomputeView() {
    let v = taken()
    for (const b of queue) {
      if (b.echoed) continue
      const r = applyOps(v, b.ops)
      if (r.ok) v = r.entities // a batch that no longer applies is skipped
    }
    view = v
    parts = toSnapshotParts(view, parts)
    index = toPageIndex(view, index)
    dirty = false
  }

  function rebuild() {
    if (dirty) recomputeView()
    if (branch && branch.seq !== seq) branch = { ...branch, seq }
    presence = resolvePresence()
    const next: BoardSnapshot = {
      status,
      seq,
      cards: parts.cards,
      frames: parts.frames,
      connections: parts.connections,
      presence,
      pending: [...unsure.map((u) => u.batch), ...queue].reduce((n, b) => (b.echoed ? n : n + b.ops.length), 0),
      readOnly: readOnly() || moved(),
    }
    if (error !== undefined) next.error = error
    if (branch) next.branch = branch
    if (moved()) next.moved = true
    editors = resolveEditors()
    const prev = store.getState()
    const snapshot = sameSnapshot(prev.snapshot, next) ? prev.snapshot : next
    if (snapshot !== prev.snapshot || index !== prev.pages || editors !== prev.editors) {
      store.setState({ snapshot, pages: index, editors })
    }
  }

  function currentView(): Entities {
    if (dirty) recomputeView()
    return view
  }

  // Drops queued (not yet sent) batches that can no longer apply on top of what precedes them.
  function prune() {
    let v = taken()
    const keep: Batch[] = []
    for (const b of queue) {
      if (b.echoed) {
        keep.push(b)
        continue
      }
      const r = applyOps(v, b.ops)
      if (r.ok) {
        v = r.entities
        keep.push(b)
      } else if (b.inflight) {
        keep.push(b) // already on the wire: the server decides
      } else {
        b.reject(new ApiError(409, 'rejected', r.rejection.message, r.rejection))
      }
    }
    queue = keep
    dirty = true
  }

  function markEcho(fresh: Change[]) {
    const head = queue[0]
    const s = sessionStore.getState()
    if (!head || !head.inflight || head.echoed || s.status !== 'signed_in') return
    const mine = fresh.map((c) => (c.author === s.member.id ? JSON.stringify(c.op) : null))
    const want = head.ops.map((o) => JSON.stringify(o))
    for (let i = 0; i + want.length <= mine.length; i++) {
      if (want.every((w, j) => mine[i + j] === w)) {
        head.echoed = true
        return
      }
    }
  }

  // ---- a server that lost Changes ----

  // What was known when a request was sent. Changes are only ever added to a Branch, so an answer gives a head at
  // least as high as any head the server told of before it was asked. A lower one means that the server was put back
  // from a backup. The comparison is with what was known when asking, never with now: an answer overtaken on its way
  // by newer Changes is merely old.
  const ask = (): Asked => ({ told, losses, links })
  const isBehind = (asked: Asked, head: number) => asked.losses === losses && head < asked.told

  const lostError = () => new ApiError(409, 'lost', 'The server was put back to an earlier copy.')

  // The last Change known here is to be asked about: a connection ended or begins, or an edit was put on it without
  // one, and the server may be another. (On opening it is not: the first connection follows the Board at once.)
  // One being asked about now is asked about again: the server that answers may be gone since.
  function question() {
    if (headId !== null) doubt({ seq, id: headId })
  }

  function doubt({ seq, id }: Known) {
    if (!lost) doubts.set(id, { seq, id })
  }

  // What was just taken was asked for before the present connection was made, so an older server may have given it: it
  // is asked about like what was known then, and it may lack what the connection has told of.
  function questionOlder(asked: Asked) {
    if (!subscribed || asked.links === links) return
    told = Math.max(told, heard)
    question()
    if (boardMissing()) void recovery.now()
  }

  // The server's Branch is not the one this window holds. Until its Board is in (`recover`) nothing is put on ours.
  function lose() {
    lost = true
    losses++
    told = 0
    doubts.clear()
    unproven = []
    landed = [] // taken by the server and gone with the rest
    const open = unsure
    unsure = []
    dirty = true
    recount = true
    if (status === 'live') status = 'reconnecting'
    rebuild()
    for (const u of open) u.batch.reject(lostError()) // whichever server took it is gone
  }

  // The Branch itself is not there any more: what is shown stays, as an error, and edits are refused by the server.
  function gone(message: string) {
    noBranch = true
    status = 'error'
    error = message
    stopSocket()
    lose()
    emit({ type: 'rewound', seq })
    owe(refreshBranches)
  }

  // The connection brought these Changes, so the server at its other end has them and all before them. The browser can
  // take a dead connection for an open one: an edit answered meanwhile is then another server's, and never comes here.
  function prove(endSeq: number, changes: Change[]) {
    const start = endSeq - changes.length
    unproven = unproven.filter((u) => changes[u.seq - start]?.id !== u.next)
  }

  // Applies server Changes ending at `endSeq` to `confirmed`. Does not rebuild (unless they show a loss).
  function applyIncoming(endSeq: number, changes: Change[], framed = false): Applied {
    const start = endSeq - changes.length
    // The Change at our head is among them under another id: the same number, but not the same Changes.
    const same = changes[seq - 1 - start]
    if (!lost && same && headId !== null && same.id !== headId) lose()
    told = Math.max(told, endSeq)
    if (lost) return 'gap'
    if (endSeq <= seq) return 'stale'
    if (start > seq) return 'gap'
    const fresh = start < seq ? changes.slice(seq - start) : changes
    const r = applyOps(confirmed, fresh.map((c) => c.op))
    misfit = !r.ok
    if (!r.ok) return 'bad'
    if (!framed && start === seq) {
      // They only fit by number: nothing here showed that this server has our last Change.
      if (!subscribed) question()
      else if (headId !== null) unproven.push({ seq, id: headId, next: fresh[0]!.id })
    }
    confirmed = r.entities
    seq = endSeq
    headId = fresh[fresh.length - 1]!.id
    landed = landed.filter((l) => l.seq > seq)
    markEcho(fresh)
    prune()
    emit({ type: 'changes', seq, changes: fresh })
    return 'applied'
  }

  // Replaces `confirmed` with the server's Board.
  function takeBoard(b: BoardResponse) {
    const rewound = lost
    const jumped = b.seq > seq
    if (b.last !== undefined) headId = b.last
    else if (rewound || b.seq !== seq) headId = null
    confirmed = b.entities
    seq = b.seq
    told = readOnly() ? seq : Math.max(told, seq)
    misfit = false
    landed = landed.filter((l) => l.seq > seq)
    if (rewound) {
      lost = false
      for (const x of queue) x.echoed = false // the Changes seen for it may be gone: shown until it is answered
    }
    prune()
    rebuild()
    if (rewound) emit({ type: 'rewound', seq })
    else if (jumped) emit({ type: 'changes', seq, changes: [] })
    if (recount) owe(refreshBranches)
  }

  // Takes the Changes a request made, from its answer. 'unsure': a loss was noticed since it was sent, so the server
  // that made them may be the one that is gone.
  function takeAnswer(asked: Asked, endSeq: number, changes: Change[]): Applied | 'unsure' {
    if (isBehind(asked, endSeq - changes.length)) lose() // the server put them below what it had
    else if (asked.losses !== losses) return 'unsure'
    const res = applyIncoming(endSeq, changes)
    if (res === 'applied') questionOlder(asked)
    return res
  }

  // ---- Branch info ----

  // Takes the newest facts about the open Branch from the Branch list. Checkpoints only ever grow (but for a loss:
  // `recount`).
  function adoptBranchInfo() {
    if (!branch) return
    const fresh = branchesStore.getState().branches.find((b) => b.id === branchId)
    if (!fresh) return
    const next: BranchInfo = { ...fresh, seq, checkpoints: Math.max(fresh.checkpoints ?? 0, branch.checkpoints) }
    if (JSON.stringify(next) !== JSON.stringify(branch)) branch = next
  }

  async function refreshBranches(): Promise<void> {
    const g = gen
    const asked = losses
    let list: { branches: BranchInfo[] }
    try {
      list = await request<{ branches: BranchInfo[] }>('GET', '/api/branches')
    } catch (e) {
      if (e instanceof ApiError && e.status === 403) return // not allowed to list Branches, as in open()
      throw e
    }
    if (g !== gen) return
    if (recount && asked === losses && branch) {
      recount = false
      checkpointNames.clear()
      branch = { ...branch, checkpoints: 0 }
    }
    setBranches(list.branches) // the store subscription adopts it…
    adoptBranchInfo() // …unless the list is the one already there
  }

  // Counts Checkpoints of the open Branch, each name once, and tells History about the new ones.
  // `full` means `list` is every Checkpoint the Branch had when it was fetched.
  function noteCheckpoints(list: readonly Checkpoint[], full: boolean) {
    if (!branch) return
    const fresh = list.filter((c) => !checkpointNames.has(c.name))
    fresh.forEach((c) => checkpointNames.add(c.name))
    const count = full ? Math.max(branch.checkpoints, checkpointNames.size) : branch.checkpoints + fresh.length
    if (count !== branch.checkpoints) branch = { ...branch, checkpoints: count }
    rebuild()
    if (!full) for (const c of fresh) emit({ type: 'checkpoint', checkpoint: c })
  }

  // ---- recovery: fetching what this window misses ----

  const boardMissing = () => lost || doubts.size > 0 || unsure.length > 0 || seq < told

  // Work that is tried until it succeeds. One at a time: asked for again while it runs, it runs exactly once more
  // afterwards. A failure keeps the old state, shows `reconnecting` and tries again with the socket's backoff, for as
  // long as the socket is subscribed (a new subscription starts what is due again). Its promises never reject: they
  // end with the first try, whatever came of it. `needed` is asked after a failure: whether it still matters.
  function untilDone(work: (g: number) => Promise<void>, needed: (failure: unknown) => boolean) {
    let running: Promise<void> | null = null
    let again = false
    let waiting: unknown = null // the next try
    let failures = 0
    const self = {
      due: false, // asked for, and not done yet
      pause() {
        if (waiting !== null) clearTimer(waiting)
        waiting = null
      },
      settle() {
        self.pause()
        failures = 0
      },
      running: () => running !== null,
      reset() {
        self.settle()
        self.due = false
        running = null
        again = false
      },
      now(): Promise<void> {
        self.due = true
        if (running) {
          again = true
          return running
        }
        self.pause()
        const g = gen
        const run = async () => {
          try {
            do {
              again = false
              await work(g)
              if (g !== gen) return
              self.due = again
              failures = 0
              caughtUp()
              rebuild()
            } while (again)
          } catch (e) {
            if (g !== gen || !loaded) return
            if (!needed(e)) {
              self.due = false
              caughtUp() // the frames brought it meanwhile
            } else if (subscribed || noBranch) {
              // (With the Branch gone there is no socket to wait for: the Branch list is still fetched.)
              if (!noBranch) status = 'reconnecting'
              const delay = Math.min(BACKOFF_START * 2 ** failures, BACKOFF_CAP)
              failures++
              waiting = setTimer(() => {
                waiting = null
                void self.now()
              }, delay)
            }
            rebuild()
          } finally {
            if (g === gen) running = null
          }
        }
        running = run()
        return running
      },
      /** Now, unless a retry is waiting: what comes meanwhile neither hurries it nor counts as a failure. */
      soon(): Promise<void> {
        return waiting !== null ? Promise.resolve() : self.now()
      },
    }
    return self
  }

  // The Board: for a Guest whole; for a Member the Changes, or else whole.
  const recovery = untilDone(fetchMissing, () => readOnly() || boardMissing())
  // What else to fetch again: the Branch list, what History shows, and what is outside versioning (To-dos,
  // Suggestions, Comments, For you). Each for itself, so none waits for another.
  const owed = new Map<() => Promise<void>, ReturnType<typeof untilDone>>()
  let gathering = false // a new subscription is being told of: what is owed for it starts once, when all of it is known

  // The server itself says no (the Member became a Guest, say): asking again would not change that.
  const refused = (e: unknown) => e instanceof ApiError && (e.code === 'forbidden' || e.code === 'not_found')

  function owedFor(fetchAgain: () => Promise<void>) {
    let job = owed.get(fetchAgain)
    if (!job) owed.set(fetchAgain, (job = untilDone(fetchAgain, (e) => !refused(e))))
    return job
  }

  function owe(fetchAgain: () => Promise<void>) {
    const job = owedFor(fetchAgain)
    if (gathering) job.due = true
    else void job.soon()
  }

  function pauseRetries() {
    recovery.pause()
    for (const job of owed.values()) job.pause()
  }

  // Called when something arrived. (A Guest is told nothing it could compare: `refresh` says fetch.)
  function caughtUp() {
    if (boardMissing()) return
    recovery.settle()
    if ([...owed.values()].some((job) => job.due)) return
    if (subscribed && status === 'reconnecting') status = 'live'
  }

  // One round for the Board. Rejects when something could not be fetched.
  async function fetchMissing(g: number): Promise<void> {
    if (readOnly()) return fetchBoard(g) // a Guest may not read Changes
    if (noBranch) return
    try {
      await settleDoubts(g)
      if (g !== gen) return
      const had = seq >= told || (!lost && !misfit && (await fetchChanges(g)))
      if (g !== gen) return
      if (lost || (!had && seq < told)) await fetchBoard(g)
      if (g !== gen) return
      await settleUnsure(g)
    } catch (e) {
      if (g !== gen || !(e instanceof ApiError) || e.code !== 'not_found') throw e
      gone(e.message)
    }
  }

  // Whether the server has these Changes where they were, in whatever order they are given. Ids are never used twice.
  async function holds(known: readonly Known[]): Promise<boolean> {
    const places = known.map((k) => k.seq)
    const from = Math.min(...places) - 1
    const to = Math.max(...places)
    try {
      const r = await request<ChangesResponse>('GET', `${base()}/changes?after=${from}&before=${to}`)
      return known.every((k) => r.changes[k.seq - 1 - from]?.id === k.id)
    } catch (e) {
      if (e instanceof ApiError && e.status === 400) return false // it does not have that many
      throw e
    }
  }

  // While the connection was down the server may have been put back and have reached our number again, or passed it,
  // with other Changes. The last ones known here must still be where they were.
  async function settleDoubts(g: number): Promise<void> {
    while (doubts.size > 0) {
      const asked = losses
      const known = [...doubts.values()]
      const there = await holds(known)
      if (g !== gen) return
      if (asked !== losses) continue
      for (const k of known) if (doubts.get(k.id) === k) doubts.delete(k.id)
      if (!there) lose()
    }
  }

  // Whether the server that is there now took these batches. If not, only they are lost.
  async function settleUnsure(g: number): Promise<void> {
    while (unsure.length > 0) {
      const u = unsure[0]!
      const there = await holds([{ seq: u.answer.seq, id: u.id }])
      if (g !== gen) return
      if (unsure[0] !== u) continue
      unsure = unsure.slice(1)
      if (there) {
        told = Math.max(told, u.answer.seq)
        if (seq < told) {
          landed.push({ ops: u.batch.ops, seq: u.answer.seq })
          void recovery.now() // once more, for the Changes
        }
      }
      prune()
      rebuild()
      if (there) u.batch.resolve(u.answer)
      else u.batch.reject(lostError())
    }
  }

  // The Changes after ours, and our last one with them when its id is known: `applyIncoming` sees whether it is still
  // the same. False when they could not be had or do not fit: the Board is needed.
  async function fetchChanges(g: number): Promise<boolean> {
    const asked = ask()
    let r: ChangesResponse
    try {
      r = await request<ChangesResponse>('GET', `${base()}/changes?after=${headId === null ? seq : seq - 1}`)
    } catch {
      return false
    }
    if (g !== gen || asked.losses !== losses) return false
    if (isBehind(asked, r.seq)) lose()
    const res = applyIncoming(r.seq, r.changes)
    if (res === 'applied') questionOlder(asked)
    rebuild()
    return res === 'applied' || res === 'stale'
  }

  async function fetchBoard(g: number): Promise<void> {
    const asked = ask()
    const b = await request<BoardResponse>('GET', `${base()}/board`)
    if (g !== gen) return
    if (!readOnly()) {
      if (asked.losses !== losses) return // asked before a loss was noticed, so maybe answered before it: ask again
      if (isBehind(asked, b.seq)) lose()
      // Overtaken on its way by newer Changes, or by the frames with those that were missing: they are worth more than
      // a Board, whose Changes are never seen here.
      if (!lost && (b.seq < seq || seq >= told)) return
    }
    takeBoard(b)
    questionOlder(asked)
  }

  function onChanges(endSeq: number, changes: Change[]) {
    heard = Math.max(heard, endSeq)
    prove(endSeq, changes)
    const res = applyIncoming(endSeq, changes, true)
    if (res === 'applied') {
      caughtUp()
      rebuild()
    } else if (res !== 'stale') void recovery.soon()
  }

  function pump() {
    const b = queue[0]
    if (!b || b.inflight) return
    b.inflight = true
    const g = gen
    const asked = ask()
    request<ChangesResponse>('POST', `${base()}/ops`, { ops: b.ops }).then(
      async (r) => {
        if (g !== gen) return
        const res = takeAnswer(asked, r.seq, r.changes)
        const since = losses
        // What is before it first, so that whoever waits for this batch sees a whole Board (Undo checks against it).
        if (res === 'gap' || res === 'bad') await recovery.soon()
        if (g !== gen) return
        queue = queue.filter((x) => x !== b)
        const own = r.changes[r.changes.length - 1]
        const open = (res === 'unsure' || since !== losses) && own !== undefined
        if (open && !noBranch) unsure.push({ batch: b, answer: r, id: own.id })
        // Taken, but what is before it could not be fetched yet: it stays on the Board until that is in.
        else if (!open && (lost || seq < r.seq)) landed.push({ ops: b.ops, seq: r.seq })
        prune()
        rebuild()
        if (!open) b.resolve(r)
        else if (noBranch) b.reject(lostError())
        else void recovery.soon()
        pump()
      },
      (e: unknown) => {
        if (g !== gen) return
        queue = queue.filter((x) => x !== b)
        prune()
        rebuild()
        b.reject(e)
        pump()
      },
    )
  }

  // ---- socket ----

  function send(frame: ClientFrame) {
    socket?.send(JSON.stringify(frame))
  }

  // The connection made as soon as the Board was in. One that comes later, because others failed before it or it took
  // long (a server that restarts), is like one after a drop: what was asked for on opening is old by then.
  const isFirst = () => !wasLive && attempt === 0 && Date.now() - openedAt < AT_ONCE

  // A Guest's socket: `subscribed`, `refresh`, `error` — anything else is not for a Guest and is ignored.
  function handleGuestFrame(f: ServerFrame) {
    if (f.type === 'subscribed') {
      const first = isFirst()
      attempt = 0
      status = 'live'
      error = undefined
      subscribed = true
      // What happened while we were away is not told: fetch the Board again.
      if (!first) {
        tell({ type: 'reconnected' })
        void recovery.now()
      }
      wasLive = true
      rebuild()
    } else if (f.type === 'refresh') {
      if (loaded && (f.branch === branchId || f.branch === branch?.name)) void recovery.now()
    } else if (f.type === 'error') {
      status = 'error'
      error = f.message
      stopSocket()
      rebuild()
    }
  }

  function handleFrame(f: ServerFrame) {
    if (readOnly()) return handleGuestFrame(f)
    switch (f.type) {
      case 'subscribed': {
        const first = isFirst()
        attempt = 0
        status = 'live'
        error = undefined
        subscribed = true
        links++
        heard = f.seq
        if (isBehind(subscribing, f.seq)) lose()
        if (lost) status = 'reconnecting' // what is shown is known to be wrong
        // We subscribed from a number of the server that is gone. Below it, or at it, no Changes follow that would say
        // how far this one is, and a Board on its way, or here since, may be older.
        if (lost || subscribing.lost || subscribing.losses !== losses) told = Math.max(told, f.seq)
        if (!first || doubts.size > 0) question()
        // Frames sent while we were away (but for Changes) are not repeated: ask again.
        if (!first || lost) {
          gathering = true
          try {
            owe(refreshBranches)
            owe(todosApi.reload)
            tell({ type: 'reconnected' })
          } finally {
            gathering = false
          }
        }
        wasLive = true
        // A claim does not outlive its connection: make it again on the new one.
        if (editing !== null) send({ type: 'editing', card: editing })
        if (boardMissing()) void recovery.now()
        // (What was asked for on opening and is still on its way is not asked for twice.)
        for (const job of [...owed.values()]) if (job.due && !(first && job.running())) void job.now()
        rebuild()
        break
      }
      case 'changes':
        if (f.branch === branchId || f.branch === branch?.name) onChanges(f.seq, f.changes)
        break
      case 'presence':
        if (f.branch === branchId || f.branch === branch?.name) {
          presenceIds = f.members
          meet(f.members)
          rebuild()
        }
        break
      case 'error':
        if (f.code === 'not_found') {
          gone(f.message)
          break
        }
        status = 'error'
        error = f.message
        stopSocket()
        rebuild()
        break
      case 'checkpoint':
        if (f.branch === branchId || f.branch === branch?.name) noteCheckpoints([f.checkpoint], false)
        break
      case 'branches':
        setBranches(f.branches)
        break
      case 'editing':
        if (f.branch === branchId || f.branch === branch?.name) {
          claims = f.editors
          meet(f.editors.map((e) => e.member))
          rebuild()
        }
        break
      case 'todos':
        setTodos(f.todos)
        break
      case 'suggestions':
        if (loaded && (f.branch === branchId || f.branch === branch?.name)) tell({ type: 'suggestions', suggestions: f.suggestions })
        break
      case 'refresh':
        break // for Guests only: a Member has the Changes themselves
      case 'comments':
        if (typeof f.card === 'string') tell({ type: 'comments', card: f.card })
        break
      case 'for_you':
        if (typeof f.count === 'number' && Number.isFinite(f.count)) tell({ type: 'for_you', count: f.count })
        break
      default:
        break // a frame type this build does not know
    }
  }

  function stopSocket() {
    pauseRetries()
    if (timer !== null) {
      clearTimer(timer)
      timer = null
    }
    if (socket) {
      const s = socket
      socket = null
      s.onopen = s.onmessage = s.onclose = s.onerror = null
      s.close()
    }
    presenceIds = []
    claims = []
    subscribed = false
  }

  function connect() {
    const ws = createSocket(socketUrl())
    socket = ws
    subscribed = false
    ws.onopen = () => {
      if (socket !== ws) return
      subscribing = { ...ask(), lost }
      send({ type: 'subscribe', branch: branchId, after: seq })
    }
    ws.onmessage = (ev) => {
      if (socket !== ws || typeof ev.data !== 'string') return
      let f: unknown
      try {
        f = JSON.parse(ev.data)
      } catch {
        return
      }
      if (typeof f === 'object' && f !== null && 'type' in f) handleFrame(f as ServerFrame)
    }
    ws.onclose = () => {
      if (socket !== ws) return
      socket = null
      presenceIds = []
      claims = []
      if (subscribed) {
        unproven.forEach(doubt)
        question()
      }
      unproven = []
      subscribed = false
      pauseRetries() // the next subscription brings what is missing, or asks for it
      status = 'reconnecting'
      const delay = Math.min(BACKOFF_START * 2 ** attempt, BACKOFF_CAP)
      attempt++
      timer = setTimer(() => {
        timer = null
        connect()
      }, delay)
      rebuild()
    }
    ws.onerror = () => {} // a close always follows
  }

  // ---- lifecycle ----

  function teardown() {
    if (editing !== null && subscribed) send({ type: 'editing', card: null }) // closing the socket ends it too
    stopSocket()
    unsubscribe.forEach((u) => u())
    unsubscribe = []
    const rest = [...unsure.map((u) => u.batch), ...queue]
    unsure = []
    queue = []
    for (const b of rest) b.reject(new ApiError(0, 'closed', 'The Board was closed.'))
  }

  function reset() {
    loaded = false
    status = 'idle'
    error = undefined
    branch = undefined
    branchId = ''
    confirmed = {}
    seq = 0
    queue = []
    presenceIds = []
    attempt = 0
    recovery.reset()
    for (const job of owed.values()) job.reset()
    owed.clear()
    told = 0
    misfit = false
    headId = null
    doubts.clear()
    unproven = []
    lost = false
    noBranch = false
    recount = false
    landed = []
    unsure = []
    reloadTried.clear()
    checkpointNames.clear()
    wasLive = false
    editing = null
    pageCache.clear()
    dirty = true
    tell({ type: 'closed' })
  }

  function close() {
    gen++
    teardown()
    reset()
    rebuild()
  }

  async function open(branchName = 'main'): Promise<void> {
    gen++
    teardown()
    reset()
    const g = gen
    status = 'loading'
    rebuild()
    unsubscribe = [
      membersStore.subscribe(() => rebuild()),
      sessionStore.subscribe((s) => {
        if (s.status === 'signed_out') {
          openedFor = null
          close()
        } else rebuild()
      }),
      branchesStore.subscribe(() => {
        adoptBranchInfo()
        rebuild()
      }),
      // M18: the Workspace turning out to be moved makes the Board read-only at once.
      workspaceStore.subscribe((w, before) => {
        if (w.readOnly === before.readOnly) return
        if (w.readOnly) stopEditing()
        rebuild()
      }),
    ]
    try {
      let info: BranchInfo | undefined
      try {
        const list = await request<{ branches: BranchInfo[] }>('GET', '/api/branches')
        if (g !== gen) return
        setBranches(list.branches)
        info = list.branches.find((b) => b.name === branchName) ?? list.branches.find((b) => b.id === branchName)
        if (!info) throw new ApiError(404, 'not_found', `No Branch named ${branchName}.`)
      } catch (e) {
        // Some roles may not be allowed to list Branches; fall back to the name as the id.
        if (!(e instanceof ApiError) || (e.status !== 403 && e.code !== 'forbidden')) throw e
        info = { id: branchName, name: branchName, seq: 0, checkpoints: 0 }
      }
      if (g !== gen) return
      branchId = info.id
      const b = await request<BoardResponse>('GET', `${base()}/board`)
      if (g !== gen) return
      branch = { ...info, checkpoints: info.checkpoints ?? 0 }
      confirmed = b.entities
      seq = b.seq
      headId = b.last ?? null
      told = seq
      loaded = true
      dirty = true
      openedAt = Date.now()
      rebuild()
      connect()
      if (!readOnly()) {
        // The first list in this session is asked for once. One shown already may have missed frames, while no
        // connection was up or between those of two Branches: it is owed.
        const s = sessionStore.getState()
        const me = s.status === 'signed_in' ? s.member.id : null
        if (me !== null && me === openedFor) owe(todosApi.reload)
        else void todosApi.reload().catch(() => {})
        openedFor = me
      }
      tell({ type: 'opened' })
    } catch (e) {
      if (g !== gen) return
      status = 'error'
      error = e instanceof Error ? e.message : String(e)
      rebuild()
      throw e
    }
  }

  async function submit(opsIn: Op[]): Promise<void> {
    if (readOnly()) throw new ApiError(403, 'forbidden', 'Guests cannot edit the Board.')
    if (moved()) throw new ApiError(403, 'moved', MOVED_SENTENCE)
    if (!loaded) throw new ApiError(400, 'board_not_open', 'The Board is not open.')
    if (opsIn.length === 0) return
    if (opsIn.length > MAX_OPS) throw new ApiError(400, 'bad_request', `At most ${MAX_OPS} operations per batch.`)
    const before = currentView()
    const r = applyOps(before, opsIn)
    if (!r.ok) throw new ApiError(409, 'rejected', r.rejection.message, r.rejection)
    const told: ((result: ChangesResponse | null) => void)[] = []
    for (const fn of [...observers]) {
      const settle = fn({ ops: opsIn, before, after: r.entities, branch: branchId, token: gen })
      if (settle) told.push(settle)
    }
    await new Promise<void>((resolve, reject) => {
      queue.push({
        ops: [...opsIn],
        resolve: (answer) => {
          for (const fn of told) fn(answer)
          resolve()
        },
        reject: (e) => {
          for (const fn of told) fn(null)
          reject(e)
        },
        inflight: false,
        echoed: false,
      })
      dirty = true
      rebuild()
      pump()
    })
  }

  // ---- Pages ----

  // The Page of a Card as the Board shows it now. The same object comes back until something in it changes.
  function page(cardId: string | null): PageVM {
    if (cardId === null || !loaded) return EMPTY_PAGE
    if (dirty) recomputeView()
    const hit = pageCache.get(cardId)
    const { cards, connections } = parts
    if (hit && hit.cards === cards && hit.connections === connections && hit.index === index && hit.editors === editors) {
      return hit.page
    }
    const next = toPage(cardId, parts, index, editors, hit?.page)
    pageCache.set(cardId, { cards, connections, index, editors, page: next })
    return next
  }

  function sources(): SourceVM[] {
    if (dirty) recomputeView()
    return index.sources
  }

  function findSource(input: { url?: string; doi?: string }): SourceVM | undefined {
    return findSourceIn(sources(), input)
  }

  // Claims the soft lock on a Card's Page. Kept until stopEditing(), close() or a Branch switch; Guests never claim.
  function startEditing(cardId: string) {
    if (!loaded || readOnly() || moved() || editing === cardId) return
    editing = cardId
    if (subscribed) send({ type: 'editing', card: cardId })
  }

  function stopEditing() {
    if (editing === null) return
    editing = null
    if (subscribed) send({ type: 'editing', card: null })
  }

  // ---- for History and Branches (internal) ----

  // The Branch that is loaded now, and a token that stops being valid when the Board closes or switches. `asked` is
  // for `confirm`: what is known now, before a request is sent. `last` is the id of the Change at `seq`, null when
  // there is none or it is not known.
  function target(): { id: string; seq: number; last: string | null; token: number; asked: Asked } | null {
    return loaded ? { id: branchId, seq, last: headId, token: gen, asked: ask() } : null
  }

  // Changes the server confirmed by another route (a Restore answered over HTTP). `endSeq` is the head after them;
  // `asked` is `target()`'s from before the request was sent (left out when the Board was not open then). False when
  // they were left aside: the Board is another one, or a loss was noticed since, so the server that made them may be
  // gone; if it is not, the socket brings them.
  function confirm(token: number, endSeq: number, changes: Change[], asked: Asked = { ...ask(), told: 0 }): boolean {
    if (token !== gen || !loaded) return false
    const res = takeAnswer(asked, endSeq, changes)
    if (res === 'unsure') return false
    if (res === 'applied') caughtUp()
    else if (res !== 'stale') void recovery.soon()
    rebuild()
    return true
  }

  function checkpoints(token: number, list: readonly Checkpoint[], full: boolean) {
    if (token === gen && loaded) noteCheckpoints(list, full)
  }

  // Something else to fetch again while this Board is open (History's Checkpoints after a reconnect, its Changes after
  // a loss; Suggestions, Comments): tried until it succeeds or the server refuses it, and `status` says so.
  // `fetchAgain` rejects when it failed; the same function is owed once.
  function alsoFetch(token: number, fetchAgain: () => Promise<void>) {
    if (token === gen && loaded) owe(fetchAgain)
  }

  function listen(fn: (e: SyncEvent) => void): () => void {
    listeners.add(fn)
    return () => {
      listeners.delete(fn)
    }
  }

  function watch(fn: (e: BoardEvent) => void): () => void {
    watchers.add(fn)
    return () => {
      watchers.delete(fn)
    }
  }

  function observe(fn: BatchObserver): () => void {
    observers.add(fn)
    return () => {
      observers.delete(fn)
    }
  }

  // The Board as the UI sees it now — optimistic edits included, deleted things too.
  function entities(): Entities {
    return currentView()
  }

  return {
    store,
    open,
    close,
    submit,
    page,
    sources,
    findSource,
    startEditing,
    stopEditing,
    internal: { target, confirm, checkpoints, owe: alsoFetch, listen, watch, observe, entities },
  }
}

export type BoardSync = ReturnType<typeof createBoardSync>

export const sync = createBoardSync()

export const board = { open: sync.open, close: sync.close, submit: sync.submit }

export function useBoard(): BoardSnapshot {
  return useStore(sync.store, (s) => s.snapshot)
}
