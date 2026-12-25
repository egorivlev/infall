// Everything typed in this window that nothing has been sent of, in one place, for the moment the page goes away: a
// reload, the tab or the window closing (DESIGN.md, "Leaving the page"). An editor that is saved when it is left is
// saved then too, by a request that may outlive the page. The browser asks before leaving only when words would be
// lost: they are not saved that way, or cannot go out in time. The desktop app's window gets no such moment, so the app
// asks here before it closes it (`leave`): the same editors, the same words, and time for the answers.
import { useLayoutEffect, useRef } from 'react'
import { sync } from '../lib/board-sync'
import { fitsWhileLeaving, whileLeaving, writesUnderWay } from '../lib/http'
import { sessionStore } from '../lib/session-store'
import { workspaceStore } from '../lib/workspace'
import { arrowRun } from './board/arrowRun'
import { useToasts } from './board/toastStore'
import { offerUnsentBridge } from './bridge'

export type Unsent = {
  /**
   * What was typed and not sent; null when nothing was. Blank when something was only emptied, as one does to write it
   * anew: leaving the page then neither asks nor saves that, so it never deletes what was there.
   */
  words: () => string | null
  /** Ends the editor as leaving it does. Without it, leaving the page does not send the words. */
  send?: () => void
  /** Sending them failed before. */
  failed?: () => boolean
}

const held = new Set<Unsent>()
const unsent = () => [...held].filter((h) => h.words()?.trim())

// Batches of Changes the server has not answered, whoever sent them. The Board's own count (`pending`) leaves out one
// the connection has brought already, and the next still waits for its answer.
let unanswered = 0
let refused = 0 // how many were not taken, ever
const waiting = new Set<() => void>()
sync.internal.observe(() => {
  unanswered++
  return (answer) => {
    unanswered--
    if (answer === null) refused++
    for (const look of [...waiting]) look()
  }
})

function connected(): boolean {
  // A Local Workspace is served on this computer: it needs no network.
  const reachable = navigator.onLine || workspaceStore.getState().kind === 'local'
  return reachable && sync.store.getState().snapshot.status === 'live'
}

/** Ends every editor that is saved when it is left, but for one that was emptied. */
function endEditors() {
  const typed = unsent()
  // These have nothing to save, but a new Block that is still empty goes with its editor.
  const untouched = [...held].filter((h) => h.words() === null)
  for (const h of [...typed, ...untouched]) h.send?.()
}

let mayGo = false // the desktop app has asked already, and closes the window now

window.addEventListener('beforeunload', (e) => {
  if (mayGo) return
  const typed = unsent()
  const only = typed[0]
  if (!only) return
  // Changes are sent one at a time, each after the answer to the one before: the second of two would never go, nor
  // would one behind a Change still on its way.
  const goes = typed.length === 1 && only.send && !only.failed?.() && connected() && unanswered === 0
  if (goes && fitsWhileLeaving(only.words()!)) return
  e.preventDefault()
  e.returnValue = true // for browsers from before preventDefault() was enough
})

window.addEventListener('pagehide', () => whileLeaving(endEditors))

// ---- the desktop app ----

/** How long the server may take to answer before the app is told that something would be lost. */
const ANSWER_MS = 4000

/** Until the server has answered everything under way, and the editors have taken note; false when it takes too long. */
function allAnswered(): Promise<boolean> {
  return new Promise((done) => {
    let quiet: ReturnType<typeof setTimeout> | undefined
    const settle = (answered: boolean) => {
      clearTimeout(quiet)
      clearTimeout(late)
      waiting.delete(look)
      stop()
      done(answered)
    }
    const look = () => {
      clearTimeout(quiet)
      // An answer may be followed by the next request, or by what an editor does about it.
      if (unanswered === 0 && writesUnderWay.getState() === 0) quiet = setTimeout(() => settle(true))
    }
    const late = setTimeout(() => settle(false), ANSWER_MS)
    const stop = writesUnderWay.subscribe(look)
    waiting.add(look)
    look()
  })
}

async function end(): Promise<{ lost: boolean }> {
  try {
    // Signed out, nothing is saved any more. A session that merely ended may have left words.
    if (sessionStore.getState().status === 'signed_out') return { lost: unsent().length > 0 }
    const before = refused
    // Without a connection nothing would be saved: the editors stay as they are.
    if (connected()) {
      arrowRun.end()
      endEditors()
    }
    const answered = await allAnswered()
    return { lost: !answered || refused > before || arrowRun.waiting() || unsent().length > 0 }
  } catch {
    return { lost: true }
  }
}

let leaving: ReturnType<typeof end> | null = null
/** Before the window closes (`UnsentBridge`) or the Member signs out. Asked again meanwhile, it gives the same answer. */
export const leave = () => (leaving ??= end().finally(() => (leaving = null)))
offerUnsentBridge({ leave, go: () => void (mayGo = true) })

/** Counts `words` in, until the function it returns is called. */
export function holdUnsent(words: Unsent): () => void {
  held.add(words)
  return () => void held.delete(words)
}

/** The same for an editor, for as long as it is on screen. */
export function useUnsent(words: Unsent): void {
  const latest = useRef(words)
  useLayoutEffect(() => {
    latest.current = words
  })
  const sends = words.send !== undefined
  useLayoutEffect(
    () =>
      holdUnsent({
        words: () => latest.current.words(),
        send: sends ? () => latest.current.send?.() : undefined,
        failed: () => latest.current.failed?.() ?? false,
      }),
    [sends],
  )
}

// Words that could not be saved and are offered for copying: nothing else holds them.
holdUnsent({
  words: () =>
    useToasts
      .getState()
      .items.flatMap((t) => t.text ?? [])
      .join('\n\n') || null,
})
