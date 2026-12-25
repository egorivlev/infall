// Wire types shared with infall-server. Source of truth: docs/specs/api.md.
// `erasableSyntaxOnly` is on: no enums, no parameter properties.

export type Role = 'admin' | 'member' | 'guest'

export type Member = {
  id: string
  name: string
  role: Role
  color: string
  email?: string
  access_until?: number
  /** M18: false for a Member who arrived as a name in a Workspace file and cannot sign in yet ("not signed in yet"). Absent (older servers) means true. */
  claimed?: boolean
}

export type Invite = {
  id: string
  email: string
  role: Role
  access_until?: number
  expires_at: number
  created_by: string
  /** M18: the unclaimed Member whose name the person who accepts takes over. */
  claims?: string
}

export type Value = 'Null' | { Float: number } | { Text: string } | { Ref: string }
export type Kind = 'Card' | 'Frame' | 'Connection' | 'Block' | 'Source' | 'Attachment'
export type Fields = Record<string, Value>

export type Op =
  | { Create: { entity: string; kind: Kind; fields: Fields } }
  | { Set: { entity: string; field: string; value: Value } }
  | { Delete: { entity: string } }
  | { Undelete: { entity: string } }

export type Moment = { branch: string; seq: number }
export type Origin =
  | 'Edit'
  | { Restore: { batch: string; to_seq: number } }
  | { Merge: { batch: string; source: Moment } }
export type Change = { id: string; author: string; at: number; op: Op; origin: Origin }
export type Entity = { kind: Kind; fields: Fields; deleted: boolean }

export type BranchInfo = {
  id: string
  name: string
  seq: number
  parent?: Moment
  created_by?: string
  created_at?: number
  checkpoints: number
}

export type Checkpoint = { name: string; moment: Moment; author: string; at: number }

/** `last`: the id of the Change at `seq`, null when the Branch has none of its own. Left out for a Guest, and by a server from before 25 December 2026. */
export type BoardResponse = { branch: string; seq: number; last?: string | null; entities: Record<string, Entity> }
export type ChangesResponse = { seq: number; changes: Change[] }

export type ServerFrame =
  | { type: 'subscribed'; branch: string; seq: number }
  | { type: 'changes'; branch: string; seq: number; changes: Change[] }
  | { type: 'presence'; branch: string; members: string[] }
  | { type: 'error'; code: string; message: string }
  | { type: 'checkpoint'; branch: string; checkpoint: Checkpoint }
  | { type: 'branches'; branches: BranchInfo[] }
  | { type: 'editing'; branch: string; editors: { card: string; member: string; since: number }[] }
  | { type: 'todos'; todos: Todo[] }
  | { type: 'suggestions'; branch: string; suggestions: Suggestion[] }
  | { type: 'refresh'; branch: string; seq: number } // Guests only: fetch the Board again
  | { type: 'comments'; card: string } // M18: the thread of that Card changed (Members only)
  | { type: 'for_you'; count: number } // M18: your unseen mentions are now `count` (to that Member only)
export type ClientFrame =
  | { type: 'subscribe'; branch: string; after: number }
  | { type: 'editing'; card: string | null }

export const STATUSES = ['idea', 'reading', 'understood', 'open_question', 'dead_end'] as const
export type Status = (typeof STATUSES)[number]
export const CONNECTION_KINDS = ['related', 'directed', 'contradicts'] as const
export type ConnectionKind = (typeof CONNECTION_KINDS)[number]

// ---- View models: what the UI renders. Live entities only. ----

export const CARD_W = 224
export const CARD_H = 132

export type CardVM = {
  id: string
  title: string
  summary: string
  status: Status // unset on the wire means 'idea'
  x: number
  y: number
  w: number // unset on the wire means CARD_W
  h: number // unset on the wire means CARD_H
  blocks: number // visible Blocks in its Page (M4)
  sources: number // visible Sources attached (M4)
}

export type FrameVM = { id: string; title: string; x: number; y: number; w: number; h: number }

export type ConnectionVM = {
  id: string
  from: string
  to: string
  label: string
  kind: ConnectionKind // unset on the wire means 'related'
}

export type BoardStatus = 'idle' | 'loading' | 'live' | 'reconnecting' | 'error'

export type BoardSnapshot = {
  status: BoardStatus
  error?: string
  branch?: BranchInfo
  seq: number
  cards: CardVM[] // live Cards, ordered by id
  frames: FrameVM[] // live Frames, ordered by id
  connections: ConnectionVM[] // live Connections whose two Cards are both live, ordered by id
  presence: Member[] // Members connected to this Branch (resolved from ids), self included
  pending: number // optimistic ops not yet confirmed by the server
  readOnly: boolean // true for Guests, and (M18) in a Workspace moved to a Team server
  moved?: true // M18: set only in a moved Workspace (read-only, but a Member: History still reads)
}

export type SessionSnapshot =
  | { status: 'loading' }
  | { status: 'signed_out' }
  | { status: 'signed_in'; member: Member }

// ---- M2: History ----

/**
 * One Member's consecutive Changes on a Branch, made close together in time, read as one entry.
 * A way of reading history, not something recorded. A Restore or a Merge is always its own Activity.
 */
export type Activity = {
  id: string // stable: id of its first Change
  author: string // Member id
  kind: 'edit' | 'restore' | 'merge'
  fromSeq: number // moment before its first Change
  toSeq: number // moment after its last Change — "restore to here" means this
  startedAt: number // unix ms
  endedAt: number
  count: number // Changes in it
  lines: string[] // plain-word summary, at most 6, e.g. "Added Card Surface code basics", "Status: Threshold → Understood"
  checkpoints: Checkpoint[] // Checkpoints whose moment falls in (fromSeq, toSeq]
}

/** The Board as it was at an earlier moment. Same view models as the live Board. */
export type BoardPreview = {
  seq: number
  at: number | null // time of the last Change before this moment; null at seq 0
  cards: CardVM[]
  frames: FrameVM[]
  connections: ConnectionVM[]
}

export type HistorySnapshot = {
  status: 'idle' | 'loading' | 'ready' | 'error'
  error?: string
  branch?: BranchInfo
  head: number // Changes on this Branch
  activities: Activity[] // oldest first
  checkpoints: Checkpoint[] // ordered by moment, then name; includes Checkpoints at seq 0
  preview: BoardPreview | null // set by history.preview(seq)
}

// ---- M3: Merge ----

export type Side = 'Source' | 'Target'
export type ConflictKey = { entity: string; field: string | null }
export type Conflict =
  | { Field: { entity: string; field: string; base: Value; source: Value; target: Value } }
  | { EditVsDelete: { entity: string; deleted_on: Side } }
export type Decision = 'TakeSource' | 'TakeTarget' | { Custom: Value }
export type MergePlan = { source: Moment; target: Moment; base: Moment; auto: Op[]; conflicts: Conflict[] }

/** A choice for one Conflict, as the UI makes it. `custom` only where `ConflictVM.canEdit`. */
export type Choice = 'source' | 'target' | { custom: string }

/** One side of a Conflict, ready to show. */
export type ConflictSide = {
  text: string // the value in plain words: the text itself, a Status label, a Card title for a Connection end, "(empty)"; for edit vs delete: "Delete the Card" / "Keep the Card with its edits: title, summary"
  status?: Status // set when the field is a Card's status, so the UI can draw the glyph
  author?: string // Member id who last changed it on that Branch, when known
  at?: number // when, unix ms
}

export type ConflictVM = {
  id: string // stable key: `${entity}:${field ?? ''}`
  key: ConflictKey
  type: 'field' | 'edit_vs_delete'
  entityKind: Kind
  entityTitle: string // "Threshold ≈ 1%"; a Connection reads "A → B"; untitled reads "Untitled"
  field: string | null // wire field name
  headline: string // "Title changed on both", "Status changed on both", "Deleted on main, edited on try-QEC", "Deleted on try-QEC, brought back on main"
  source: ConflictSide
  target: ConflictSide
  canEdit: boolean // true for text fields (title, summary, label): a hand-written value is allowed
  choice: Choice | null
}

/** One line of the "Merges automatically" list. */
export type AutoLine = {
  kind: 'Card added' | 'Frame added' | 'Connection added' | 'Change' | 'Removed' | 'Brought back'
  what: string // "Union-find vs MWPM benchmark", "Lattice surgery CNOT · summary", "A → B · calibrates"
}

export type MergeSnapshot = {
  status: 'idle' | 'loading' | 'ready' | 'applying' | 'merged' | 'error'
  error?: string // plain sentence
  errorCode?: string // 'not_parent_and_child' | 'not_found' | 'network' | …
  source?: BranchInfo
  target?: BranchInfo
  auto: AutoLine[]
  autoSummary: string // "9 Changes · 3 Cards added, 4 other Changes, 2 Connections added"; "Nothing to merge automatically"
  layoutKept: number // entities whose position/size differs between the Branches and stays as the target has it
  conflicts: ConflictVM[]
  decided: number
  nothingToMerge: boolean // no automatic Changes and no Conflicts
  checkpointName: string // default "Before merging <source>", made unique against the target's Checkpoints
  replanned: boolean // true after a Branch changed under the review and the plan was recomputed; cleared by the next decide()
  result?: { seq: number; changes: number; checkpoint?: Checkpoint } // when status is 'merged'
}

// ---- M4: Pages, Sources, To-dos ----

export type BlockVM = {
  id: string
  card: string
  type: 'text' | 'visual' | 'run' // unset on the wire means 'text'
  text: string // Markdown for 'text'; HTML/JavaScript source for 'visual'; code for 'run'
  title: string // caption of a Visual, name of a Run; '' otherwise
  // set for 'run' (M8); `broken`: a result is stored but cannot be read. M19b: `lang` the language id (absent: Python),
  // `env` the environment the Run asks for (Python and Q#) — both as stored, absent when unset
  run?: { result: RunResult | null; broken: boolean; lang?: string; env?: string }
  order: string
  ai?: { model: string; pinnedBy: string; pinnedAt: number; reviewedBy?: string } // set when pinned from an AI Conversation (M7)
}

export type SourceVM = {
  id: string
  url: string
  doi: string
  title: string
  authors: string
  year: string
  note: string
  cards: string[] // ids of live Cards it is attached to
  /** M19: the SHA-256 of the Source's PDF (`pdf`); absent when it has none. The other three only with it. */
  pdf?: string
  pdfName?: string // `pdf_name`
  pdfSize?: number // `pdf_size`, bytes
  pdfPages?: number // `pdf_pages`; absent while unknown
}

/** A Source as attached to one Card. `attachment` is the Attachment entity to remove to detach. */
export type AttachedSource = SourceVM & { attachment: string }

/** Everything a Card expands into. */
export type PageVM = {
  card: CardVM | null // null when the Card is not live on this Board
  blocks: BlockVM[] // ascending `order`, ties by id
  sources: AttachedSource[] // ordered by year desc, then title
  connections: { id: string; other: CardVM; direction: 'out' | 'in' | 'none'; kind: ConnectionKind; label: string }[]
  editor: { member: Member | null; memberId: string; since: number } | null // someone ELSE holds the Page (soft lock); null if nobody or you
}

export type Todo = {
  id: string
  owner: string
  text: string
  done: boolean
  done_at?: number
  created_by: string
  created_at: number
  card?: { id: string; title: string; branch: string }
}

// ---- M5: AI access tokens and Suggestions ----

export type AccessToken = { id: string; name: string; created_at: number; last_used_at?: number }

/** M22 (api.md §23): a Card of a group Suggestion; `key` names it inside the group only. */
export type GroupCardFull = {
  key: string
  title: string
  summary?: string
  status?: Status
  text?: string
  visuals?: { title?: string; source: string }[]
}

/** M22: a Connection of a group; `from` and `to` are a key of the group or a live Card's id. */
export type GroupConnectionFull = { from: string; to: string; kind?: ConnectionKind; label?: string }

/** M22, kind group, as `GET /api/suggestions/{id}` sends it. */
export type GroupFull = { frame?: string; new_frame?: string; cards: GroupCardFull[]; connections: GroupConnectionFull[] }

/** M22: what the list and the `suggestions` frames carry of a group, without summaries, texts and Visuals. */
export type GroupOutline = {
  frame?: string
  new_frame?: string
  cards: { key: string; title: string; status?: Status }[]
  connections: GroupConnectionFull[]
}

export type Suggestion = {
  id: string
  branch: string
  kind: 'source' | 'connection' | 'card' | 'block' | 'group'
  card?: string // kind source: the Card to attach to; kind block: the Card whose Page it changes
  source?: { url?: string; doi?: string; title?: string; authors?: string; year?: string }
  connection?: { from: string; to: string; kind: ConnectionKind; label?: string }
  /** M20, kind card */
  new_card?: { title: string; summary?: string; status?: Status; frame?: string; text?: string; related_to?: string }
  /** M20, kind block: `target` is the Block it goes after (add) or whose text it replaces; `base` that text when suggested */
  block?: { action: 'add' | 'replace'; text: string; target?: string; base?: string; type?: 'visual'; title?: string }
  /** M22, kind group: in full only from `GET /api/suggestions/{id}` and the answers to accept and reject */
  group?: GroupFull
  /** M22, kind group: in the list and in `suggestions` frames, instead of `group` */
  group_outline?: GroupOutline
  reason: string
  created_by: string
  model?: string
  created_at: number
  state: 'pending' | 'accepted' | 'rejected'
  decided_by?: string
  decided_at?: number
  /** M21 (api.md §22): only its creator sees it, until they share it with the team */
  held?: true
}

/** A Suggestion ready to show, resolved against the open Board. */
export type SuggestionVM = {
  suggestion: Suggestion
  title: string // Source: its title, or "Untitled Source"; Connection: "A → B" (directed), "A — B" otherwise
  meta: string // Source: "Wang et al. · 2021 · arXiv:2007.14384"; Connection: the label, or the kind word
  target: string // "for Card: <title>" or "Board: <branch name>"
  cards: string[] // ids of the Cards involved that are live on the open Board
  stale: boolean // a Card it needs is not live on this Branch any more: cannot be accepted
  existingSource?: string // Source id already on this Branch with the same DOI/URL: accepting attaches it
  /** M20: why it is stale, in words to show; set whenever `stale` is */
  staleReason?: string
  /** M20, kind card: the title of the Frame it asked for, while that Frame is live */
  frame?: string
}

// ---- M7: the AI sidebar ----

export type AiEvent =
  | { type: 'delta'; text: string }
  | { type: 'tool'; name: string }
  | { type: 'done'; model?: string; session?: string }
  | { type: 'error'; message: string }

/** The bridge the desktop app puts on `window.infallDesktop` (docs/specs/desktop.md). Absent in a browser. */
export type InfallDesktop = {
  version: string
  claude: {
    status(): Promise<{ installed: boolean; version?: string }>
    send(
      request: { id: string; prompt: string; system: string; resume?: string; conversation?: string; tools: { url: string; token: string } },
      onEvent: (event: AiEvent) => void,
    ): Promise<void>
    cancel(id: string): Promise<void>
    // M21 (desktop.md): files and a folder for the Conversation `conversation` (1–64 characters of [A-Za-z0-9_-]).
    // Absent in an older app: check before calling.
    /** Copies a file the page has into the Conversation's folder; rejects with a sentence over a limit. */
    addFile?(conversation: string, file: { name: string; bytes: Uint8Array }): Promise<{ id: string; name: string; size: number }>
    removeFile?(conversation: string, id: string): Promise<void>
    /** The system's folder dialog; the folder's display name, never its path; null when cancelled. Replaces the earlier folder. */
    openFolder?(conversation: string): Promise<{ name: string } | null>
    closeFolder?(conversation: string): Promise<void>
    /** Deletes the Conversation's files and forgets its folder. */
    forget?(conversation: string): Promise<void>
  }
  runner?: InfallRunner // M8; absent in an older app
  /** M12: stops what is running, closes this window and shows the start screen. Absent in an older app: check before calling. */
  switchWorkspace?: () => Promise<void>
  /** M13: the system's save dialog, then the text written as UTF-8 (at most 20 MB); false when cancelled. Absent in an older app. */
  saveFile?: (file: { suggestedName: string; text: string }) => Promise<boolean>
  /** M18: the system's save dialog, then the bytes written as they are; false when cancelled. Absent in an older app. */
  saveBinaryFile?: (file: { suggestedName: string; bytes: Uint8Array }) => Promise<boolean>
  /**
   * M18 (team-move.md, Contract C): the pending move to this origin — its Workspace name and file size — or null. Only
   * on that origin. `sent`: the file was handed to a page that never told the outcome (absent in older apps). Rejects
   * with a sentence when the app could not make the file again; the move stays pending.
   */
  moveHandover?: () => Promise<{ name: string; size: number; sent?: boolean } | null>
  /** M18: the pending move's Workspace file, at most 512 MB: the way for a server without import tickets, or an app without `sendMove`. */
  moveFile?: () => Promise<Uint8Array>
  /** Since 25 December 2026: the app sends that file to this server itself, from disk. Absent in an older app. */
  sendMove?: SendMove
  /**
   * M18: the import answered (`ok`) or failed; ok marks the Local Workspace Moved and forgets the move. `cancel` with
   * ok false drops the pending move and its file (the Local Workspace stays as it was); an older app ignores it.
   */
  moveDone?: (result: { ok: boolean; cancel?: boolean }) => Promise<void>
  /** M19: hands a PDF to the system's own viewer (written to a private temp file first). Absent in an older app. */
  openExternally?: (file: { suggestedName: string; bytes: Uint8Array }) => Promise<void>
  /** M19 (Import BibTeX with files): the system's folder picker; a token for the picked folder, or null when cancelled. */
  pickFolder?: () => Promise<{ token: string; name: string } | null>
  /** M19: a PDF inside the folder `token` stands for (a path relative to it, or absolute inside it); rejects outside it, over 100 MB, or not a PDF. */
  readFileIn?: (token: string, path: string) => Promise<Uint8Array>
  /**
   * 0.9: whether the window is in fullscreen (macOS then hides the traffic lights). `current()` is synchronous, the
   * last known state; `subscribe` is called on every change and returns its unsubscribe. Absent in an older app.
   */
  fullscreen?: { current(): boolean; subscribe(fn: (on: boolean) => void): () => void }
  /**
   * 0.9: the interface scale as a factor (1 = 100 %), so that macOS centres the traffic lights in the top bar's first
   * row. The app clamps it to 0.8–1.5 and refuses a value that is not a finite number; it does nothing on Windows and
   * Linux. Absent in an older app: check before calling.
   */
  chromeScale?: (scale: number) => Promise<void>
}

export type AiModel = { id: string; name: string; context_length?: number }

/** What the server holds for the Member's OpenRouter path (api.md §14); `enabled: false` when it is off or could not be asked. */
export type AiOpenRouter = { enabled: boolean; key?: { last4: string; added_at: number }; model?: string }

/**
 * Which AI the sidebar would use right now, and why not if none. Every variant says whether this is the desktop
 * app and what the OpenRouter settings are, so the settings screen can show and remove a stored key in any state.
 */
export type AiSetup = (
  | { provider: 'claude-code'; label: string; version?: string } // desktop app, `claude` installed
  | { provider: 'openrouter'; label: string; model: string } // a key and a model are set
  | { provider: 'none'; reason: 'loading' | 'guest' | 'desktop_no_claude' | 'browser_no_key' | 'no_model' | 'server_off' }
) & {
  desktop: boolean // running inside the desktop app
  openrouter: AiOpenRouter
}

export type AiScope = { branch: string; branchName: string; card?: { id: string; title: string } }

export type AiMessage = {
  id: string
  role: 'user' | 'assistant'
  text: string // Markdown; grows while streaming
  at: number
  status: 'done' | 'streaming' | 'error' | 'stopped'
  error?: string // plain sentence when status is 'error'
  tools?: string[] // names of Infall tools the AI used in this answer, in order
  model?: string // what answered (assistant messages)
  scope?: AiScope // what the Member was looking at when they asked (user messages)
  pinned?: { card: string; cardTitle: string; block: string }[] // where this answer was pinned
}

export type AiConversation = { id: string; title: string; createdAt: number; updatedAt: number; messages: AiMessage[] }

export type AiSnapshot = {
  setup: AiSetup
  conversations: { id: string; title: string; updatedAt: number }[] // newest first; this Member, this device
  current: AiConversation | null
  busy: boolean // an answer is streaming
}

// ---- M8: Runs and the Runner ----

/** The captured output of a Run's last execution: the JSON held in a Run Block's `result` (api.md §15). */
export type RunResult = {
  v: 1
  by: string // Member id
  at: number // unix ms, when it ended
  code_sha256: string
  exit: number | null // null: stopped or killed
  stopped?: boolean
  duration_ms: number
  output: string
  output_truncated?: boolean
  figures: { png: string }[] // base64 PNG
  lang?: string // M19b: the language it was executed as; absent: Python
  env?: RunEnvRecord
}

/**
 * What executed a Run (api.md §15). M19: up to 32 `packages`; M19b: `runtime`, what a command Toolchain said its
 * version is (≤ 40 characters); `name`, the environment the Run asked for (1–60 characters), when it asked for one.
 */
export type RunEnvRecord = { python?: string; packages?: Record<string, string>; os?: string; arch?: string; runtime?: string; name?: string }

export type RunEvent =
  | { type: 'approval' }
  | { type: 'started' }
  | { type: 'output'; text: string }
  | {
      type: 'done'
      exit: number | null
      stopped: boolean
      duration_ms: number
      code_sha256: string
      output: string
      output_truncated: boolean
      figures: { png: string }[]
      lang?: string // M19b: always sent by an app that has `start`; absent: Python
      env: { python?: string; packages?: Record<string, string>; os?: string; arch?: string; runtime?: string }
    }
  | { type: 'error'; reason: RunErrorReason; message: string }
  | ({ type: 'stats' } & RunUsage) // M9; about once a second while the process runs; never sent by an M8 app

/** Why the Runner did not execute a Run. M19b adds `no_toolchain` (the language is not set up here) and `no_environment`. */
export type RunErrorReason = 'declined' | 'no_python' | 'no_toolchain' | 'no_environment' | 'busy' | 'failed'

/** What a Run is using right now, as the Runner measured it (docs/specs/desktop.md, M9). */
export type RunUsage = {
  cpu_percent: number // of the Run's own processes; 100 = one core fully busy
  cores: number // logical cores of this computer
  memory_bytes: number // resident memory of the Run's own processes
  memory_total_bytes: number // of this computer
  processes: number // how many processes the Run has
  gpu?: { percent: number; name?: string } // of the whole computer, not only the Run; absent when it cannot be read
  step?: string // what the code says it is doing, one line, ≤ 120 characters
  progress?: { done: number; total: number } // total > 0, 0 ≤ done ≤ total
}

/** The latest usage of the Run in flight, with what the lib derives from the samples so far. */
export type RunStats = RunUsage & {
  at: number // unix ms, when this sample arrived
  peak_memory_bytes: number // the largest memory_bytes seen in this execution
  eta_ms?: number // estimated time left; only while `progress` is moving
}

/** A language this device's Runner can execute now: its name and, when known, its version (desktop.md, M19b). */
export type RunnerLanguage = { name: string; version?: string }

/**
 * `window.infallDesktop.runner` (docs/specs/desktop.md, M8; "Environments and Toolchains — as built"). `start`,
 * `languages` and `environments` exist only in an app from M19b on; `run` executes Python in the default environment
 * and nothing else.
 */
export type InfallRunner = {
  status(): Promise<{ python?: { path: string; version: string }; folder?: string; languages?: Record<string, RunnerLanguage>; environments?: string[] }>
  configure(lang?: string): Promise<void>
  run(request: { id: string; code: string; title: string }, onEvent: (event: RunEvent) => void): Promise<void>
  start?(request: { id: string; code: string; title: string; lang?: string; env?: string }, onEvent: (event: RunEvent) => void): Promise<void>
  cancel(id: string): Promise<void>
}

/**
 * Whether this device can execute Runs, and why not. `languages` (M19b) is there only when the app can be asked for a
 * Run in a language other than Python — it has `runner.start` and its status lists languages; `environments` with it.
 */
export type RunnerSetup =
  | { available: false; reason: 'loading' | 'browser' | 'guest' | 'old_app' }
  | {
      available: true
      python?: { path: string; version: string }
      folder?: string
      languages?: Record<string, RunnerLanguage>
      environments?: string[]
    }

/** The one execution in flight in this window. */
export type RunLive = {
  block: string
  branch: string // id of the Branch it was started on
  state: 'approval' | 'running' | 'saving' // waiting for the Member in the app's window / executing / recording the result
  output: string // live output so far
  startedAt?: number // set once it is running
  stats?: RunStats // M9: the latest sample; absent before the first one and with an M8 app
  choosing?: true // M19: the Run asked for an environment this device has no answer for; its Runner window asks first
}

/** How the last execution in this window ended, until dismissed or the next one starts. */
export type RunOutcome = {
  block: string
  branch: string
  status: 'recorded' | 'declined' | 'failed' | 'unsaved'
  message?: string // plain sentence for 'failed' and 'unsaved'
  reason?: RunErrorReason // for 'failed' when the Runner said why
  unsaved?: RunResult // the result that could not be recorded; `runs.saveAgain()` retries
}

export type RunsSnapshot = { runner: RunnerSetup; live: RunLive | null; last: RunOutcome | null }

// ---- M12: Local Workspaces ----

/** Where this Workspace is kept (docs/specs/local.md, Contract B): on a team's server, or on this computer only. */
export type WorkspaceKind = 'team' | 'local'

/**
 * `GET /api/workspace`. `preset`: the Preset a Local Workspace was made from ("tutorial", "blank", …); null for a Team Workspace.
 * M18: `empty` — a Team server with nothing in it yet (only `main`, no Changes, Checkpoints, To-dos or Comments);
 * `readOnly` — this copy was moved to a Team server and refuses every write (403 `moved`); `movedTo` — where it went,
 * when the server says so (`moved_to`, NOT in Contract B: null when absent).
 */
export type WorkspaceInfo = { kind: WorkspaceKind; preset: string | null; empty: boolean; readOnly: boolean; movedTo: string | null }

/** What the UI knows about the Workspace. Until it is known (`status` not `'ready'`) it reads as a Team Workspace. */
export type WorkspaceSnapshot = WorkspaceInfo & { status: 'idle' | 'loading' | 'ready' }

// ---- M13: Look up (docs/specs/portability.md, Contract B) and saving a file in the desktop app (Contract D) ----

/** What Look up asks the server for: one DOI or one arXiv id. */
export type LookupQuery = { doi: string } | { arxiv: string }

/** The registry's details for a Source. `authors` in the Source field's form; '' where the registry has nothing. */
export type LookupResult = { title: string; authors: string; year: string; doi: string | null; url: string | null }

// ---- M15b: the Branch Graph (docs/specs/branch-graph.md; wire: docs/specs/api.md §18) ----

/** One Activity of a Branch as `GET /api/graph` gives it: the Changes `(from_seq, to_seq]`, without their contents. */
export type GraphActivity = {
  kind: 'edit' | 'merge' | 'restore'
  author: string // Member id
  from_seq: number
  to_seq: number
  started_at: number // unix ms, its first Change
  ended_at: number // its last Change
  source?: Moment // kind 'merge': the moment of the other Branch it brought in
  to?: number // kind 'restore': the moment of this Branch it returned to
}

export type GraphCheckpoint = { name: string; seq: number; author: string; at: number }

/** The shape of one Branch. `activities` are in order and cover `(0, seq]`. */
export type GraphBranch = {
  id: string
  name: string
  seq: number
  parent?: Moment // absent for main
  created_by?: string
  created_at?: number
  checkpoints: GraphCheckpoint[] // by seq, then name; seq 0 = at its own start
  activities: GraphActivity[]
}

/** `GET /api/graph`: main first, then by when each Branch was started. */
export type GraphResponse = { branches: GraphBranch[] }

/** A place on the drawn graph: a row (0 = the top, the newest) and a column (0 = main's). */
export type GraphPoint = { row: number; column: number }

/**
 * One row of the graph: one Activity (a dot), or — the last row — the start of the Workspace, main at seq 0.
 * Rows are newest first: by the time each Activity ended, never against a Branch's own order.
 */
export type GraphRow = {
  key: string // `<branch id>:<from_seq>:<to_seq>`, 'start' for the start row: the same while the Activity is unchanged
  kind: 'edit' | 'merge' | 'restore' | 'start'
  branch: string // Branch id (main for the start row)
  column: number
  index: number // in its Branch's `activities`; -1 for the start row
  activity: GraphActivity | null // null for the start row
  moment: Moment // where a Branch started from this dot starts: right after the Activity; the start row: main at 0
  checkpoints: GraphCheckpoint[] // the ◆ on this dot: its Branch's Checkpoints at `moment.seq` (start row: main's at 0)
  forks: string[] // ids of the Branches whose line leaves this dot (started from a moment it holds)
  source?: GraphPoint & { branch: string; seq: number } // kind 'merge': the dot holding the merged moment; absent when that Branch is unknown
}

/** One Branch's line. Its column is held from `forkRow` (bottom) up to `topRow`; no other line uses it in between. */
export type GraphLane = {
  branch: string // id
  name: string
  column: number
  parent?: string // parent Branch id; absent for main
  forkRow: number // where the line starts: the parent's dot holding the fork moment (main: the start row)
  forkExact: boolean // the fork moment is exactly the end of that dot (false: started partway through it)
  lastRow: number // its newest dot; forkRow when it has no Changes
  topRow: number // lastRow, or the row of the Merge into its parent that took its last dot (`endsIn`)
  endsIn?: number // that Merge's row: the line visibly ends in the parent there
  rows: number[] // the rows of its dots, top first
  startCheckpoints: GraphCheckpoint[] // Checkpoints at its own start (seq 0): drawn at (forkRow, column), its fork point
}

export type GraphEdge =
  // the line leaving the parent: from the parent's dot to the child's column on the same row
  | { kind: 'fork'; branch: string; from: GraphPoint; to: GraphPoint }
  // a Merge: from the dot holding the source moment to the Merge's dot (`branch` is the Branch merged into)
  | { kind: 'merge'; branch: string; from: GraphPoint; to: GraphPoint }

/** `layoutGraph(response)`: a pure function of the `/api/graph` response. */
export type GraphLayout = {
  columns: number // how many columns the graph needs: the most Branches being worked on at once
  rows: GraphRow[] // newest first; the last one is the start row
  lanes: GraphLane[] // in the response's order, main first
  edges: GraphEdge[] // forks (in lane order), then Merges (top first)
}

/** What the Branch Graph store holds. `layout` is `layoutGraph(graph)`, recomputed whenever `graph` changes. */
export type GraphSnapshot = {
  status: 'idle' | 'loading' | 'ready' | 'error'
  error?: string
  graph: GraphResponse | null // kept while a refetch runs and when one fails
  layout: GraphLayout | null
}

/** One line of "Show every Change": a Change in plain words. */
export type GraphChangeLine = { id: string; author: string; at: number; line: string }

// ---- M18: moving a Workspace (docs/specs/team-move.md, Contract B) ----

/**
 * The desktop app sends the file of its move with an import ticket (team-move.md, Contract C; api.md §19). Resolves with
 * the server's answer, whatever its status (`body` null when it could not be read). Rejects with a sentence when the file
 * did not go out whole, and with `sent: true` on the error when it did and no answer came. A stop after that is too late.
 */
export type SendMove = (options: {
  ticket: string
  onProgress?: (sent: number, total: number) => void
  signal?: AbortSignal
}) => Promise<{ status: number; body: unknown }>

/** `POST /api/workspace/import`'s answer: every Member the file brought, and the name the importing Admin's work had. */
export type ImportResult = { members: { id: string; name: string; claimed: boolean }[]; you_were: string }

/** `GET /api/workspace/export`: the Workspace file and the name the server gave it. */
export type ExportedFile = { name: string; bytes: Uint8Array }

// ---- M18: Comments and For you (outside versioning, like To-dos) ----

export type Comment = {
  id: string
  author: string // Member id
  text: string // at most 10 000 characters; inline Markdown and math as a Page's text block
  mentions: string[] // Member ids
  created_at: number
  edited_at: number | null
}

/** The thread of one Card. `card` need not be live on any Branch: a thread outlives its Card. */
export type ThreadSnapshot = {
  card: string
  status: 'idle' | 'loading' | 'ready' | 'error'
  error?: string
  resolved: boolean
  comments: Comment[] // oldest first
}

/** `GET /api/comments/counts`, per Card with a thread. */
export type CommentCount = { open: number; resolved: boolean }

export type ForYouItem = {
  comment: string
  card: string
  author: string
  at: number
  seen: boolean
  /** The Comment's first line as it reads now, plain text, at most 140 characters; `null`: the Comment was deleted;
   * absent from a server before 1.0. */
  snippet?: string | null
}

export type ForYouSnapshot = {
  status: 'idle' | 'loading' | 'ready' | 'error'
  items: ForYouItem[] // newest first, at most 200
  unseen: number
}
