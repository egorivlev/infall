// M18 (team-move.md, decision 4): an empty Team server greets its Admin with a choice — Start empty, or Bring in a
// Workspace file. When the desktop app is handing over a move to this server, the file is already there: one press.
import { useEffect, useEffectEvent, useRef, useState } from 'react'
import type { ChangeEvent } from 'react'
import { board, branches, comments, forYou, todos, useMembers, useSession, workspace } from '../../lib'
import type { ImportResult } from '../../lib'
import { desktopMove } from '../bridge'
import { errorCode, serverSentence } from './errorMessages'
import { initials } from './initials'
import { Link } from './Link'
import { formatSize, tooLargeLine, useFirstScreen } from './moved'
import type { ImportStage as Stage, WhyAsking } from './moved'
import { navigate } from './router'

/** After the file is in: the Board, its Branches, To-dos, Comments and mentions are fetched again. */
function reloadEverything() {
  void Promise.resolve(board.open('main')).catch(() => {})
  void Promise.resolve(branches.reload()).catch(() => {})
  void Promise.resolve(todos.reload()).catch(() => {})
  void Promise.resolve(comments.reloadCounts()).catch(() => {})
  void Promise.resolve(forYou.reload()).catch(() => {})
}

/** Waits between the questions after a lost answer, in ms. */
const CHECK_AFTER = [0, 1000, 2000, 4000, 8000, 16000]
/** How many answers in a row must say "still empty" before the file counts as not brought in. */
const EMPTY_ANSWERS = 3

export const LOST_AND_EMPTY = 'The connection was lost, and the Workspace was not brought in.'
export const UNANSWERED_AND_EMPTY = 'No answer came back, and the Workspace was not brought in.'

/** What is said while the server is asked, and when it cannot be. */
const ASKING: Record<WhyAsking, string> = {
  earlier: 'It was sent from this computer before.',
  connection: 'The connection was lost after the file was sent.',
  answer: 'No answer to the sent file could be read.',
  error: 'The server reported an error after the file was sent.',
}
const NOT_ASKED: Record<WhyAsking, string> = {
  earlier: 'was sent from this computer, and the server could not be asked whether it arrived.',
  connection: 'was sent, but the connection was lost and the server could not be asked whether it arrived.',
  answer: 'was sent, but no answer could be read and the server could not be asked whether it arrived.',
  error: 'was sent, but the server reported an error and could not be asked whether it is in.',
}

/** The sentence an app rejects with, or `otherwise`. */
function appSentence(e: unknown, otherwise: string): string {
  const sentence = e instanceof Error ? e.message : typeof e === 'string' ? e : ''
  return sentence.trim() || otherwise
}

/**
 * Asks until the Workspace is in, or has stayed empty; 'unknown' when the server cannot be asked. `over`: the server's
 * import has ended, so that its first answer is final.
 */
async function learnOutcome(over: boolean): Promise<ImportResult | 'empty' | 'unknown'> {
  let empty = 0
  for (const wait of CHECK_AFTER) {
    await new Promise((done) => setTimeout(done, wait))
    try {
      const result = await workspace.checkImport()
      if (result) return result
      if (over) return 'empty'
      empty++
    } catch {
      empty = 0
    }
  }
  return empty >= EMPTY_ANSWERS ? 'empty' : 'unknown'
}

/** For an app that rejects without a sentence. */
const NOT_READY = 'The desktop app could not prepare the Workspace from this computer.'

/** True when a failure after the file was sent does not say whether the Workspace is in. */
function outcomeUnknown(e: unknown): boolean {
  const { code, status } = (typeof e === 'object' && e !== null ? e : {}) as { code?: unknown; status?: unknown }
  if (code === 'aborted') return false
  if (code === 'network') return true
  if (typeof status !== 'number') return false
  // The server's own refusals and errors carry a code of its own (its 500: `ownError`). One without came from a proxy in
  // front of it (502 to 504, Cloudflare's 520 to 526), which may have passed the file on.
  const fromProxy = status >= 500 && (code === `http_${status}` || (status >= 502 && status <= 504))
  return fromProxy || (status >= 200 && status < 300)
}

/**
 * The server's own 5xx. Its import has ended, but it keeps the Workspace before it reads it back and lists the Members:
 * an error can come after that, so only asking tells.
 */
function ownError(e: unknown): boolean {
  const { status } = (typeof e === 'object' && e !== null ? e : {}) as { status?: unknown }
  return typeof status === 'number' && status >= 500 && !outcomeUnknown(e)
}

export function FirstScreen() {
  const session = useSession()
  const me = session.status === 'signed_in' ? session.member.id : ''
  const bringing = useFirstScreen((s) => s.bringing)
  const stage: Stage = bringing && bringing.by === me ? bringing.stage : { kind: 'choose' }
  const setStage = (next: Stage) => useFirstScreen.setState({ bringing: { by: me, stage: next } })
  const statusRef = useRef<HTMLParagraphElement>(null)
  const [handover, setHandover] = useState<{ name: string; size: number } | null>(null)
  // The desktop app's sentence when it could not make the file again; the move stays with it.
  const [unready, setUnready] = useState('')
  const [asked, setAsked] = useState(0)
  const moveRef = useRef<HTMLButtonElement>(null)
  const fileRef = useRef<HTMLInputElement>(null)
  const stop = useRef<AbortController | null>(null)
  const headingRef = useRef<HTMLHeadingElement>(null)
  const move = desktopMove()

  useEffect(() => {
    useFirstScreen.setState({ holding: true })
  }, [])
  useEffect(() => () => stop.current?.abort(), [])

  useEffect(() => {
    if (stage.kind === 'done' || stage.kind === 'failed' || stage.kind === 'unknown') headingRef.current?.focus({ preventScroll: true })
  }, [stage.kind])
  // "Stop" goes once the file is sent; if it had the keyboard, the words that say what happens now take it.
  const sent = stage.kind === 'checking' || (stage.kind === 'sending' && stage.total > 0 && stage.sent >= stage.total)
  useEffect(() => {
    if (sent && document.activeElement === document.body) statusRef.current?.focus({ preventScroll: true })
  }, [sent])

  async function succeed(result: ImportResult, fromDesktop: boolean) {
    if (fromDesktop) await move?.done({ ok: true }).catch(() => {})
    useFirstScreen.setState({ imported: true })
    setStage({ kind: 'done', result })
    reloadEverything()
  }

  async function fail(text: string, fromDesktop: boolean, advice?: string) {
    if (fromDesktop) await move?.done({ ok: false }).catch(() => {})
    setStage({ kind: 'failed', text, fromDesktop, advice })
  }

  // The app's own sentence; the offer goes, so that "Try again" asks the app what it holds first.
  async function notReady(e: unknown) {
    await move?.done({ ok: false }).catch(() => {})
    setHandover(null)
    setUnready(appSentence(e, NOT_READY))
    setStage({ kind: 'choose' })
  }

  // The answer was lost, or was an error: nothing is said, to the person or to the app, until the outcome is known.
  async function check(what: string, fromDesktop: boolean, why: WhyAsking, failure: string | null) {
    setStage({ kind: 'checking', what, why })
    const outcome = await learnOutcome(why === 'error')
    if (outcome === 'unknown') setStage({ kind: 'unknown', what, fromDesktop, why, failure })
    else if (outcome !== 'empty') await succeed(outcome, fromDesktop)
    else if (failure !== null) await fail(failure, fromDesktop)
    else setStage({ kind: 'choose' }) // sent by an earlier page and not in: offered again, the app is told nothing
  }

  // A move started in the desktop app: ask what it holds for this server, again after "Try again".
  const found = useEffectEvent((h: { name: string; size: number; sent?: boolean }) => {
    setHandover({ name: h.name, size: Number(h.size) || 0 })
    setUnready('')
    if (h.sent === true && stage.kind === 'choose') void check(h.name, true, 'earlier', null)
  })
  // "Try again" goes with the row it was in: the offer takes its place, and the keyboard.
  useEffect(() => {
    if (handover && asked > 0) moveRef.current?.focus({ preventScroll: true })
  }, [handover, asked])
  useEffect(() => {
    const bridge = desktopMove()
    if (!bridge) return
    let stale = false
    bridge.handover().then(
      (h) => {
        if (stale) return
        if (h && typeof h.name === 'string') found(h)
        else setUnready('')
      },
      (e: unknown) => {
        if (!stale) setUnready(appSentence(e, NOT_READY))
      },
    )
    return () => {
      stale = true
    }
  }, [asked])

  async function send(what: string, file: () => Promise<Blob | Uint8Array>, fromDesktop: boolean) {
    const control = new AbortController()
    stop.current = control
    let wasSent = false
    const progress = (sent: number, total: number) => {
      // The server has the whole file and finishes on its own: from here nothing in the page may abort.
      if (sent >= total) {
        wasSent = true
        if (stop.current === control) stop.current = null
      }
      setStage({ kind: 'sending', what, sent, total })
    }
    setStage({ kind: 'sending', what, sent: 0, total: 0 })
    try {
      // The app sends the file from disk when it and the server can. A stop can come too late for it, so its progress counts still.
      const size = handover?.size ?? 0
      const sent = fromDesktop && move?.send ? await workspace.importFromApp({ size, send: move.send }, { signal: control.signal, onProgress: (n, all) => progress(n, all || size) }) : null
      if (sent) return await succeed(sent, fromDesktop)
      let bytes: Blob | Uint8Array
      try {
        bytes = await file()
      } catch (e) {
        if (!fromDesktop) throw e
        return await notReady(e)
      }
      const total = bytes instanceof Uint8Array ? bytes.byteLength : bytes.size
      setStage({ kind: 'sending', what, sent: 0, total })
      const result = await workspace.importFile(bytes, {
        signal: control.signal,
        onProgress: (n, all) => {
          if (!control.signal.aborted) progress(n, all || total)
        },
      })
      await succeed(result, fromDesktop)
    } catch (e) {
      if (wasSent && ownError(e)) await check(what, fromDesktop, 'error', serverSentence(e))
      else if (wasSent && outcomeUnknown(e)) {
        const lost = (e as { code?: unknown }).code === 'network'
        await check(what, fromDesktop, lost ? 'connection' : 'answer', lost ? LOST_AND_EMPTY : UNANSWERED_AND_EMPTY)
      } else if ((e as { code?: unknown } | null)?.code === 'aborted') {
        if (fromDesktop) await move?.done({ ok: false }).catch(() => {})
        setStage({ kind: 'choose' })
      } else if (errorCode(e) === 'not_sent') await notReady(e)
      else if (fromDesktop && errorCode(e) === 'too_large') {
        const { size, limit } = ((e as { detail?: unknown }).detail ?? {}) as { size?: number; limit?: number }
        await fail(size !== undefined && limit !== undefined ? tooLargeLine(what, size, limit) : serverSentence(e), true, 'Then try again.')
      } else await fail(serverSentence(e), fromDesktop)
    } finally {
      if (stop.current === control) stop.current = null
    }
  }

  const onPick = (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0]
    e.target.value = '' // the same file can be picked again after a failure
    if (file) void send(file.name, async () => file, false)
  }

  const pick = () => fileRef.current?.click()
  const startEmpty = () => {
    useFirstScreen.setState({ holding: false, bringing: undefined })
    workspace.startEmpty()
  }
  const goOn = () => {
    useFirstScreen.setState({ holding: false, bringing: undefined })
    navigate('/')
  }

  const unclaimed = stage.kind === 'done' ? stage.result.members.filter((m) => !m.claimed) : []
  // Their colours, once the Members are read again after the import; until then a neutral disc.
  const colors = new Map(useMembers().map((m) => [m.id, m.color]))
  const percent = stage.kind === 'sending' && stage.total > 0 ? Math.min(100, Math.round((stage.sent / stage.total) * 100)) : null

  const host = window.location.host
  const where = (
    <p className="q-lab q-first__where">
      Team Workspace · <span className="q-mono">{host}</span>
    </p>
  )

  return (
    <div className="q-first" data-testid="first-screen">
      <div className="q-first__card">
        {stage.kind === 'done' ? (
          <>
            {where}
            <h1 className="q-title q-first__title" ref={headingRef} tabIndex={-1}>
              The Workspace is in
            </h1>
            <p className="q-first__text" role="status">
              {stage.result.you_were ? `Your earlier work as ${stage.result.you_were} is now yours.` : 'Your earlier work is now yours.'}
            </p>
            {unclaimed.length > 0 && (
              <section className="q-card q-first__names" aria-labelledby="q-first-names-h">
                <div>
                  <h2 className="q-first__names-h" id="q-first-names-h">
                    Names that came with the file
                  </h2>
                  <p className="q-first__line">Each person signs in by taking over their name. Invite them with their email, and their Changes and To-dos become theirs.</p>
                </div>
                <ul className="q-first__list">
                  {unclaimed.map((m) => (
                    <li key={m.id} className="q-first__name">
                      <span className="q-avatar q-first__avatar" style={{ background: colors.get(m.id) ?? 'var(--q-hover)' }} aria-hidden="true">
                        {initials(m.name)}
                      </span>
                      <span className="q-first__who">
                        {m.name} <span className="q-first__unclaimed">· not signed in yet</span>
                      </span>
                      <Link href={`/members?claim=${encodeURIComponent(m.id)}`} className="q-btn q-btn--sm q-btn--soft" aria-label={`Invite ${m.name}`} onClick={() => useFirstScreen.setState({ holding: false, bringing: undefined })}>
                        Invite
                      </Link>
                    </li>
                  ))}
                </ul>
              </section>
            )}
            <div className="q-first__actions">
              <button type="button" className="q-btn q-btn--primary q-btn--lg" onClick={goOn}>
                Open the Board
              </button>
            </div>
          </>
        ) : stage.kind === 'unknown' ? (
          <>
            {where}
            <h1 className="q-title q-first__title" ref={headingRef} tabIndex={-1}>
              Is the Workspace in?
            </h1>
            <p className="q-first__text" role="alert">
              {stage.what} {NOT_ASKED[stage.why]}
              {stage.fromDesktop ? ' The move stays open, and this computer’s copy is unchanged, until that is known.' : ''}
            </p>
            <div className="q-first__actions">
              <button type="button" className="q-btn q-btn--primary q-btn--lg" onClick={() => void check(stage.what, stage.fromDesktop, stage.why, stage.failure)}>
                Look again
              </button>
            </div>
          </>
        ) : (
          <>
            {where}
            <h1 className="q-title q-first__title" ref={headingRef} tabIndex={-1}>
              Set up this Team Workspace
            </h1>
            <p className="q-first__text">
              Nothing is here yet. Start with an empty Board, or bring in a Workspace you already have, from the desktop app or another server, as a Workspace file.
            </p>
            {stage.kind === 'sending' || stage.kind === 'checking' ? (
              <div className="q-card q-progress q-first__progress">
                <p className="q-progress__what q-first__sending" id="q-first-sending" ref={statusRef} tabIndex={-1}>
                  {stage.kind === 'checking' && stage.why === 'earlier' ? 'Looking for' : 'Bringing in'} {stage.what}…
                </p>
                <div
                  className={percent !== null && percent < 100 ? 'q-progress__bar' : 'q-progress__bar q-progress__bar--still'}
                  role="progressbar"
                  aria-labelledby="q-first-sending"
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={percent ?? undefined}
                  aria-valuetext={sent ? 'Sent; waiting for the server' : percent === null ? 'Starting' : `${percent} %`}
                >
                  {/* At 100 % the line is not left full: it becomes the still track, and the words say what happens. */}
                  {percent !== null && percent < 100 && <span className="q-progress__fill" style={{ width: `${percent}%` }} />}
                </div>
                <div className="q-progress__foot">
                  <span className="q-progress__said" role="status">
                    {stage.kind === 'checking'
                      ? `${ASKING[stage.why]} Asking the server whether it is in…`
                      : sent
                        ? 'Sent. The server is reading the file…'
                        : ''}
                  </span>
                  {!sent && (
                    <>
                      <span className="q-progress__said" aria-hidden="true">
                        {stage.kind === 'sending' && percent !== null ? `${formatSize(stage.sent)} of ${formatSize(stage.total)}` : '…'}
                      </span>
                      <button type="button" className="q-btn q-btn--sm q-btn--soft q-first__stop" onClick={() => stop.current?.abort()}>
                        Stop
                      </button>
                    </>
                  )}
                </div>
              </div>
            ) : (
              <>
                {/* One option per row: what it does, then one short button. Exactly one primary (M17, B2). */}
                <div className="q-card q-card--rows q-first__options">
                  {handover && (
                    <div className="q-first__option">
                      <div className="q-first__about">
                        <p className="q-first__name-of" id="q-first-move">
                          {handover.name}
                        </p>
                        <p className="q-first__line" id="q-first-move-line">
                          From this computer, {formatSize(handover.size)}. The move you started in the desktop app.
                        </p>
                      </div>
                      <button
                        ref={moveRef}
                        type="button"
                        className="q-btn q-btn--primary q-btn--lg"
                        aria-label={`Bring in ${handover.name} from this computer (${formatSize(handover.size)})`}
                        aria-describedby="q-first-move-line"
                        onClick={() => void send(handover.name, () => move!.file(), true)}
                      >
                        Bring in this Workspace
                      </button>
                    </div>
                  )}
                  {!handover && unready && (
                    <div className="q-first__option">
                      <div className="q-first__about">
                        <p className="q-first__name-of">The Workspace from this computer</p>
                        <p className="q-first__line" id="q-first-unready" role="alert">
                          {unready}
                        </p>
                      </div>
                      <button type="button" className="q-btn q-btn--soft q-btn--lg" aria-describedby="q-first-unready" onClick={() => setAsked((n) => n + 1)}>
                        Try again
                      </button>
                    </div>
                  )}
                  <div className="q-first__option">
                    <div className="q-first__about">
                      <p className="q-first__name-of">Bring in a Workspace file</p>
                      <p className="q-first__line" id="q-first-file-line">
                        A file ending in .infall, exported from the desktop app or from another Team server.
                      </p>
                    </div>
                    <button type="button" className={handover ? 'q-btn q-btn--soft q-btn--lg' : 'q-btn q-btn--primary q-btn--lg'} aria-describedby="q-first-file-line" onClick={pick}>
                      Bring in a Workspace file…
                    </button>
                  </div>
                  <div className="q-first__option">
                    <div className="q-first__about">
                      <p className="q-first__name-of">Start empty</p>
                      <p className="q-first__line" id="q-first-empty-line">
                        One empty Board on the Branch main.
                      </p>
                    </div>
                    <button type="button" className="q-btn q-btn--soft q-btn--lg" aria-describedby="q-first-empty-line" onClick={startEmpty}>
                      Start empty
                    </button>
                  </div>
                </div>
                <input ref={fileRef} type="file" className="q-sr" tabIndex={-1} aria-label="Workspace file" accept=".infall,application/octet-stream" onChange={onPick} />
                {stage.kind === 'failed' && (
                  <p className="q-error q-first__error" role="alert">
                    {/* The app handed the file over: there was no file to choose, so only trying again is offered. */}
                    {stage.text} {stage.advice ?? (stage.fromDesktop ? 'Try again, or bring in a Workspace file exported from the desktop app.' : 'Choose another file, or try again.')}
                  </p>
                )}
                <p className="q-hint">
                  A Workspace file brings every Branch, its history, Checkpoints, To-dos, Comments, Suggestions and, unless they were left out of it, the PDFs of Sources. Its Members come as names; you invite each person to take theirs over.
                </p>
              </>
            )}
          </>
        )}
      </div>
    </div>
  )
}
