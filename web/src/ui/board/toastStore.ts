// A tiny local toast store for the Board: failure notices and the Undo offer after a delete.
import { create } from 'zustand'

export type ToastAction = { label: string; run: () => void }
/** `text`: words a Member typed that were not saved. Such a toast stays until the Member dismisses it. */
export type ToastItem = { id: number; message: string; title?: string; action?: ToastAction; text?: string }

type ToastState = { items: ToastItem[] }

const MAX = 3
let next = 0
const timers = new Map<number, ReturnType<typeof setTimeout>>()
/** The Member whose words the toasts may hold; null after "Sign out", undefined before the first sign-in. */
let owner: string | null | undefined
let turn = 0 // goes up when they are no longer for the same Member

export const useToasts = create<ToastState>(() => ({ items: [] }))

export const toasts = {
  /** After "Sign out" nothing is shown or kept, whatever still comes. */
  show(t: Omit<ToastItem, 'id'>, ms = 6000): number {
    const id = ++next
    if (owner === null) return id
    const items = [...useToasts.getState().items, { ...t, id }]
    // Only the oldest notices give way: a toast holding typed text is never pushed out.
    const notices = items.filter((i) => i.text === undefined)
    const dropped = new Set(notices.slice(0, Math.max(0, notices.length - MAX)).map((i) => i.id))
    for (const gone of dropped) clearTimer(gone)
    useToasts.setState({ items: items.filter((i) => !dropped.has(i.id)) })
    if (t.text === undefined)
      timers.set(
        id,
        setTimeout(() => toasts.dismiss(id), ms),
      )
    return id
  },
  dismiss(id: number) {
    clearTimer(id)
    const items = useToasts.getState().items
    if (items.some((t) => t.id === id)) useToasts.setState({ items: items.filter((t) => t.id !== id) })
  },
  /** Drops the notices and keeps the toasts that hold typed text: the only copy of it may be there. */
  dismissNotices() {
    for (const t of useToasts.getState().items) if (t.text === undefined) toasts.dismiss(t.id)
  },
  clear() {
    for (const id of timers.keys()) clearTimer(id)
    useToasts.setState({ items: [] })
  },
  /**
   * For words that are offered only after a wait: taken when they are typed or sent, it says then whether the same
   * Member is still there (also after a session that merely ended).
   */
  sameMember(): () => boolean {
    const then = turn
    return () => turn === then
  },
  /**
   * A Member is signed in. Toasts left by anyone else, or from before a "Sign out", are never shown to them; true when
   * there may have been any, so that whatever else is kept of what was typed goes too.
   */
  signedIn(member: string): boolean {
    const other = owner !== undefined && owner !== member
    if (other) forget()
    owner = member
    return other
  },
  /** The Member pressed "Sign out": nothing of theirs stays. A session that merely ends does not come here. */
  signedOut() {
    forget()
    owner = null
  },
}

function forget() {
  toasts.clear()
  turn++
}

function clearTimer(id: number) {
  const h = timers.get(id)
  if (h !== undefined) clearTimeout(h)
  timers.delete(id)
}

/**
 * How many toast areas of a Board or a Page are on screen; with none, the shell shows the typed words itself. `over`:
 * how many of them belong to a panel that covers the others, which then show nothing.
 */
export const useToastAreas = create<{ count: number; over: number }>(() => ({ count: 0, over: 0 }))
