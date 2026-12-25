// Every Board edit goes through here: board.submit with the failure toast, and delete with Undo.
// Each call is one gesture, so one step of Undo (docs/specs/undo.md decision 3).
import { ApiError, board, ops, undo } from '../../lib'
import type { GestureOptions, Kind, Op } from '../../lib'
import { holdUnsent } from '../unsent'
import { arrowRun } from './arrowRun'
import { toasts } from './toastStore'
import { showUndoNote } from './undoActions'

export const FAILURE_MESSAGE = 'That Change could not be applied — the Board was updated meanwhile.'
export const UNDO_MS = 6000
export const UNREACHABLE_MESSAGE = 'Infall could not reach the server, so that Change was not saved.'
export const CLOSED_MESSAGE = 'The Board was closed before the server answered, so that Change may not have been saved.'
export const NOT_SAVED_MESSAGE = 'That Change was not saved.'
export const BACK_LINE = 'What you typed is back in the editor.'
export const BELOW_LINE = 'What you typed is below.'
export const UNSENT_MESSAGE = `What you were typing was not saved. ${BELOW_LINE}`

/** For an editor closed because the Page turned read-only under it; `holder` is who holds the soft lock, when one does. */
export function lockedMessage(holder?: string): string {
  const reason = holder ? `${holder} is editing this Page now` : 'This Page is read-only now'
  return `${reason}, so what you were typing was not saved. ${BELOW_LINE}`
}

/** Words a Member typed, carried with the submit that sends them so that a failure never loses them. */
export type Typed = {
  /** Which field they were typed into, e.g. `title:<card id>`. */
  field: string
  /** What to offer for copying when the editor cannot be opened again. */
  text: string
  /**
   * Opens the editor again with exactly what was typed. False when it cannot: the thing is gone, may not be edited,
   * or is being edited again (what is being typed now is never overwritten).
   */
  restore: () => boolean
}

/** What went wrong, in plain words. */
function describeFailure(e: unknown): string {
  if (!(e instanceof ApiError)) return `${NOT_SAVED_MESSAGE} Try again in a moment.`
  if (e.code === 'network') return UNREACHABLE_MESSAGE
  if (e.code === 'rejected') return FAILURE_MESSAGE
  if (e.code === 'closed') return CLOSED_MESSAGE
  const why = /^Request failed \(\d+\)\.$/.test(e.message) ? '' : e.message
  return `${NOT_SAVED_MESSAGE} ${why || 'Try again in a moment.'}`
}

// The newest submit of each field: an older one that fails does not put its words back over newer ones.
const newest = new Map<string, number>()
let tickets = 0

/** For a failure that is known before the screen has caught up with the rolled-back Board. */
const afterRender = () => new Promise<void>((done) => setTimeout(done))

/** Words about to be offered: an editor drawn again and then closed at once asks twice for the same ones. */
const waiting = new Map<string, (() => string | null)[]>()

/**
 * For an editor that went away without finishing. `why` is asked once the screen has caught up: the sentence to show
 * with the words, or null when there is nothing to say (the editor was only drawn again).
 */
export function offerUnsent(text: string, why: () => string | null): void {
  if (text.trim() === '') return
  const asked = waiting.get(text)
  if (asked) return void asked.push(why)
  const reasons = [why]
  const same = toasts.sameMember()
  waiting.set(text, reasons)
  void afterRender().then(() => {
    waiting.delete(text)
    if (!same()) return
    const message = reasons.map((reason) => reason()).find((m) => m !== null)
    if (message) toasts.show({ message, text })
  })
}

/**
 * The same for an editor that is simply gone, whether what it edited still exists or not: nothing else holds its
 * words. `editor` is its element, still in the document when it was only drawn again.
 */
export function offerIfGone(editor: Element, text: string): void {
  offerUnsent(text, () => (editor.isConnected ? null : UNSENT_MESSAGE))
}

export type Removal = { id: string; kind: Kind }

function plural(n: number, one: string) {
  return `${n} ${one}${n === 1 ? '' : 's'}`
}

/** "Deleted 2 Cards and 1 Connection." */
export function describeRemoval(items: readonly Removal[]): string {
  const n = (k: Kind) => items.filter((i) => i.kind === k).length
  const parts = [
    n('Card') && plural(n('Card'), 'Card'),
    n('Frame') && plural(n('Frame'), 'Frame'),
    n('Connection') && plural(n('Connection'), 'Connection'),
    n('Block') && plural(n('Block'), 'block'),
    n('Source') && plural(n('Source'), 'Source'),
  ].filter((p): p is string => Boolean(p))
  const list = parts.length > 1 ? `${parts.slice(0, -1).join(', ')} and ${parts[parts.length - 1]}` : (parts[0] ?? '')
  return `Deleted ${list}.`
}

const MAX_BATCH = 200 // the sync layer's limit per submit

/**
 * Sends one gesture. `step` says how it stands in Undo: a `key` for a thing just added (`new:<id>`) lets the text
 * typed into it right after `join` that step, so adding a Card and naming it is one step. `typed` is the words the
 * batch carries, when a Member typed them.
 */
async function submit(batch: Op[], step?: GestureOptions, typed?: Typed): Promise<boolean> {
  if (batch.length === 0) return true
  arrowRun.end() // what the arrow keys did came before this, in the requests and in the steps
  const ticket = ++tickets
  if (typed) newest.set(typed.field, ticket)
  const answered = typed && holdUnsent({ words: () => typed.text }) // on their way: not known to have arrived
  const same = toasts.sameMember()
  try {
    // Large gestures (moving or deleting 100+ items) are split; every part is applied locally at once, and all of
    // them are one step.
    const parts = undo.gesture(() => {
      const sent: Promise<void>[] = []
      for (let i = 0; i < batch.length; i += MAX_BATCH) sent.push(board.submit(batch.slice(i, i + MAX_BATCH)))
      return sent
    }, step)
    await Promise.all(parts)
    return true
  } catch (e) {
    const closed = e instanceof ApiError && e.code === 'closed'
    if (closed && !typed) return false // the Board was closed; nothing to report
    const message = describeFailure(e)
    const title = e instanceof Error ? e.message : String(e)
    if (!typed) {
      toasts.show({ message, title })
      return false
    }
    await afterRender()
    if (!same()) return false // signed out: nothing typed is kept
    if (!closed && newest.get(typed.field) === ticket && typed.restore()) toasts.show({ message: `${message} ${BACK_LINE}`, title })
    else if (typed.text.trim() !== '') toasts.show({ message: `${message} ${BELOW_LINE}`, title, text: typed.text })
    else toasts.show({ message, title })
    return false
  } finally {
    answered?.()
  }
}

let removals = 0

/**
 * `message` replaces the default wording, e.g. for a Source taken off one Card (its Attachment is what goes).
 * The toast's Undo is ⌘Z for this step while it is the newest one. When another step came after it, the things are
 * brought back as a step of their own, so the list stays in order.
 */
function removeWithUndo(items: readonly Removal[], message?: string, step?: GestureOptions): void {
  if (items.length === 0) return
  const key = step?.key ?? `remove:${++removals}`
  // The delete is applied locally at once, so the Undo offer appears at once too.
  const pending = submit(
    items.map((i) => ops.remove(i.id)),
    { ...step, key },
  )
  const bringBack = async () => {
    const r = await undo.undo(key)
    if (r) showUndoNote(r)
    else await submit(items.map((i) => ops.restore(i.id)))
  }
  const toastId = toasts.show(
    {
      message: message ?? describeRemoval(items),
      action: {
        label: 'Undo',
        run: () => {
          toasts.dismiss(toastId)
          void pending.then((ok) => (ok ? bringBack() : undefined))
        },
      },
    },
    UNDO_MS,
  )
  void pending.then((ok) => {
    if (!ok) toasts.dismiss(toastId)
  })
}

const actions = { submit, removeWithUndo }
export type BoardActions = typeof actions

/** Stable across renders; safe to call from event handlers. */
export function useBoardActions(): BoardActions {
  return actions
}
