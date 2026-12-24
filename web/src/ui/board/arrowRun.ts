// A run of arrow presses on the same selection (docs/specs/undo.md decision 3). Like a drag, it moves the Cards and
// Frames at once on this screen only, and what it comes to is sent once, when it ends: one request and one step of
// Undo, however long a key is held.
import { whileLeaving } from '../../lib/http'
import { nudge, nudgeDelta } from './geometry'
import type { Positioned } from './geometry'
import { ui } from './uiStore'

/** A run ends this long after the last arrow key is let go. */
export const PAUSE_MS = 500
/**
 * And this long after the last press if no release is seen (a Mac tells of none while ⌘ is down). Longer than any
 * system waits before a held key starts to repeat.
 */
export const HELD_MS = 2500

type Run = { items: Positioned[]; send: (items: readonly Positioned[]) => void }

let run: Run | null = null
let timer: ReturnType<typeof setTimeout> | undefined

/** Anything that may be another action, or the last chance to send: another focus, a press, Back, the window closing. */
const ENDS = ['blur', 'pointerdown', 'popstate', 'pagehide', 'visibilitychange'] as const

const isArrow = (key: string) => nudgeDelta(key, false) !== null

function endIn(ms: number) {
  clearTimeout(timer)
  timer = setTimeout(() => end(), ms)
}
function onKeyDown(e: KeyboardEvent) {
  if (!isArrow(e.key) && e.key !== 'Shift') end()
}
function onKeyUp(e: KeyboardEvent) {
  if (isArrow(e.key)) endIn(PAUSE_MS)
}

// Capture, on the window: a run ends before anything else hears of what ended it.
function listen(on: boolean) {
  const set = on ? 'addEventListener' : 'removeEventListener'
  for (const type of ENDS) window[set](type, end, true)
  window[set]('keydown', onKeyDown as EventListener, true)
  window[set]('keyup', onKeyUp as EventListener, true)
}

/** Sends what the run came to. Does nothing when there is none. */
function end(e?: Event) {
  if (!run) return
  const { items, send } = run
  run = null
  clearTimeout(timer)
  listen(false)
  if (e?.type === 'pagehide' || e?.type === 'visibilitychange') whileLeaving(() => send(items))
  else send(items)
  ui.clearTransient(items.map((i) => i.id))
}

export const arrowRun = {
  /** One press: `items` are the selected Cards and Frames where the Board has them, `send` what sends their new places. */
  press(items: readonly Positioned[], by: { dx: number; dy: number }, send: Run['send']) {
    const before = run?.items
    if (before && (before.length !== items.length || before.some((b, i) => b.id !== items[i]?.id))) end()
    if (!run) listen(true)
    run = { items: nudge(run?.items ?? items, by), send }
    ui.setTransient(new Map(run.items.map(({ id, x, y }) => [id, { x, y }])))
    endIn(HELD_MS)
  },
  end: () => end(),
}
