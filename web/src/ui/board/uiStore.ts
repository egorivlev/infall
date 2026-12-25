// Transient, local-only Board UI state: what this person has selected, is editing, or is dragging.
// Nothing here is ever sent; the Board data itself comes from useBoard().
import { create } from 'zustand'

export type EditField = 'title' | 'summary' | 'label'
/** `draft`: what a Member typed that could not be saved; the editor opens with it. */
export type Editing = { id: string; field: EditField; draft?: string } | null
/** In-progress drag/resize geometry that overrides the snapshot until the gesture ends. */
export type Transient = { x?: number; y?: number; w?: number; h?: number }

type UiState = {
  selected: ReadonlySet<string>
  /** Space keeps what is selected: Tab and F move only the focus then. Never true with nothing selected. */
  keeping: boolean
  /** What a screen reader hears of that, short. */
  said: string
  editing: Editing
  statusMenu: string | null
  readOnly: boolean
  transient: ReadonlyMap<string, Transient>
}

const NONE: ReadonlySet<string> = new Set()
const NO_TRANSIENT: ReadonlyMap<string, Transient> = new Map()

export const useBoardUi = create<UiState>(() => ({
  selected: NONE,
  keeping: false,
  said: '',
  editing: null,
  statusMenu: null,
  readOnly: false,
  transient: NO_TRANSIENT,
}))

const set = useBoardUi.setState
const get = useBoardUi.getState

function sameSet(a: ReadonlySet<string>, b: ReadonlySet<string>) {
  if (a.size !== b.size) return false
  for (const x of a) if (!b.has(x)) return false
  return true
}

/** `next` as the selection, whether Space keeps it, and what is said of the change. */
function selection(next: ReadonlySet<string>, keeping: boolean): Pick<UiState, 'selected' | 'keeping' | 'said'> {
  const was = get()
  const n = next.size
  if (keeping && n > 0) return { selected: next, keeping, said: n < was.selected.size ? `Not selected, ${n} left.` : `Selected, ${n} in all.` }
  return { selected: n ? next : NONE, keeping: false, said: was.keeping && n === 0 ? 'Nothing selected.' : '' }
}

export const ui = {
  /** A new selection. `keeping`: it goes on from what Space keeps; otherwise that is over. */
  select(ids: Iterable<string>, keeping = false) {
    const next = new Set(ids)
    const s = get()
    if (!sameSet(s.selected, next) || s.keeping !== (keeping && next.size > 0)) set({ ...selection(next, keeping), statusMenu: null })
  },
  /**
   * A click changed the selection. `adds`: one with Shift, ⌘ or Ctrl, which adds to what Space keeps or takes from it;
   * any other starts over. Not to be told from `ids`: React Flow reports one click in two parts, the Cards and the
   * Connections, and after the first part some of the old selection is still there.
   */
  clicked(ids: ReadonlySet<string>, adds: boolean) {
    ui.select(ids, adds && get().keeping)
  },
  /** Space on a Card or Frame: keeps it selected with what is selected already; when it is kept, gives it back. */
  keep(id: string) {
    const s = get()
    // Before the first Space the focus may be elsewhere than the selection: then only what has the focus counts.
    const next = new Set(s.keeping || s.selected.has(id) ? s.selected : NONE)
    if (s.keeping && next.has(id)) next.delete(id)
    else next.add(id)
    ui.select(next, true)
  },
  toggle(id: string, on: boolean) {
    const s = get().selected
    if (s.has(id) === on) return
    const next = new Set(s)
    if (on) next.add(id)
    else next.delete(id)
    set({ ...selection(next, get().keeping), statusMenu: null })
  },
  clearSelection() {
    if (get().selected.size || get().statusMenu) set({ ...selection(NONE, false), statusMenu: null })
  },
  /** Drops ids that no longer exist (deleted by someone else). */
  prune(exists: (id: string) => boolean) {
    const s = get()
    let changed = false
    const next = new Set<string>()
    for (const id of s.selected) {
      if (exists(id)) next.add(id)
      else changed = true
    }
    const patch: Partial<UiState> = changed ? selection(next, s.keeping) : {}
    if (s.editing && !exists(s.editing.id)) patch.editing = null
    if (s.statusMenu && !exists(s.statusMenu)) patch.statusMenu = null
    if (Object.keys(patch).length) set(patch)
  },
  edit(id: string, field: EditField, draft?: string) {
    set({ editing: { id, field, draft }, statusMenu: null })
  },
  /** Opens the editor again with words that could not be saved. False when another editor is open, or none may be. */
  restore(id: string, field: EditField, draft: string): boolean {
    const s = get()
    if (s.readOnly || s.editing) return false
    ui.edit(id, field, draft)
    return true
  },
  stopEditing(id: string) {
    if (get().editing?.id === id) set({ editing: null })
  },
  openStatusMenu(id: string | null) {
    set({ statusMenu: id })
  },
  setReadOnly(readOnly: boolean) {
    if (get().readOnly !== readOnly) set({ readOnly, editing: readOnly ? null : get().editing })
  },
  setTransient(updates: Map<string, Transient>) {
    const next = new Map(get().transient)
    for (const [id, t] of updates) next.set(id, { ...next.get(id), ...t })
    set({ transient: next })
  },
  clearTransient(ids: Iterable<string>) {
    const cur = get().transient
    let next: Map<string, Transient> | null = null
    for (const id of ids) {
      if (!cur.has(id)) continue
      next ??= new Map(cur)
      next.delete(id)
    }
    if (next) set({ transient: next.size ? next : NO_TRANSIENT })
  },
  reset() {
    set({ selected: NONE, keeping: false, said: '', editing: null, statusMenu: null, transient: NO_TRANSIENT })
  },
}
