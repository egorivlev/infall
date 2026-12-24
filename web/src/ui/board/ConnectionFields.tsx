import { useLayoutEffect, useRef, useState } from 'react'
import type { KeyboardEvent } from 'react'
import { CONNECTION_KINDS, ops } from '../../lib'
import type { ConnectionKind, ConnectionVM } from '../../lib'
import { useLostFocus } from './focus'
import { KIND_LABEL } from './status'
import { TextField } from './TextField'
import { ui, useBoardUi } from './uiStore'
import { useBoardActions } from './useBoardActions'

type Props = {
  conn: ConnectionVM
  /** Opened from the keyboard or a button beside it: focus starts on the current kind. */
  focusKind?: boolean
  /** Enter or Esc: where the keyboard goes. Esc in the Label field has dropped what was typed there. */
  onLeave: (how: 'enter' | 'escape', from: Element) => void
  /** Just before Delete Connection takes it away. */
  onDelete: (from: Element) => void
  /** Shows these fields again after a Label could not be saved; false when they cannot be. */
  onReopen: () => boolean
  /** The Connection went away with the keyboard in these fields (an Undo, someone else, a failure). */
  onLost?: () => void
}

function KindIcon({ kind }: { kind: ConnectionKind }) {
  return (
    <svg width="22" height="10" viewBox="0 0 22 10" fill="none" stroke="currentColor" strokeWidth="1.3" aria-hidden="true">
      <path d="M2 5 H20" />
      {kind === 'directed' && <path d="M15 1.5 L20 5 L15 8.5" />}
      {kind === 'contradicts' && <path d="M3 1 V9 M19 1 V9" />}
    </svg>
  )
}

/** What there is to change on a Connection: its kind, its Label, and Delete. In its popover and in the inspector. */
export function ConnectionFields({ conn, focusKind = false, onLeave, onDelete, onReopen, onLost }: Props) {
  const actions = useBoardActions()
  const root = useRef<HTMLDivElement>(null)
  const kinds = useRef<HTMLDivElement>(null)
  // A Label that could not be saved, waiting for these fields to open again (uiStore.ts): the field starts with it.
  const unsaved = useBoardUi((s) => (s.editing?.id === conn.id && s.editing.field === 'label' ? s.editing.draft : undefined))
  const [onKind] = useState(focusKind && unsaved === undefined)
  useLostFocus(root, onLost)
  useLayoutEffect(() => {
    ui.stopEditing(conn.id) // the field has it now
    if (!onKind) return
    kinds.current?.querySelector<HTMLElement>('[aria-checked="true"]')?.focus()
    root.current?.scrollIntoView?.({ block: 'nearest' }) // all of them, not only the kinds: the inspector scrolls
  }, [conn.id, onKind])

  // Arrows move between the kinds, as in the status picker; Enter or Space chooses.
  const onKindKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const step = e.key === 'ArrowDown' || e.key === 'ArrowRight' ? 1 : e.key === 'ArrowUp' || e.key === 'ArrowLeft' ? -1 : 0
    if (!step) return
    e.preventDefault()
    const items = [...e.currentTarget.querySelectorAll<HTMLElement>('[role="radio"]')]
    const i = items.indexOf(document.activeElement as HTMLElement)
    items[(i + step + items.length) % items.length]?.focus()
  }

  return (
    <div
      ref={root}
      className="qb-connection"
      onKeyDown={(e) => {
        if (e.key !== 'Escape') return
        e.stopPropagation()
        onLeave('escape', e.currentTarget)
      }}
    >
      <div ref={kinds} className="qb-popover__kinds" role="radiogroup" aria-label="Kind" onKeyDown={onKindKey}>
        {CONNECTION_KINDS.map((k) => (
          <button
            key={k}
            type="button"
            role="radio"
            aria-checked={conn.kind === k}
            tabIndex={conn.kind === k ? 0 : -1}
            className="qb-kind"
            onClick={() => {
              if (k !== conn.kind) void actions.submit([ops.setKind(conn.id, k)])
            }}
          >
            <KindIcon kind={k} />
            <span>{KIND_LABEL[k]}</span>
          </button>
        ))}
      </div>
      <TextField
        name={`label:${conn.id}`}
        label="Label"
        value={conn.label}
        placeholder="e.g. builds on"
        className="qb-popover__field"
        labelClass="q-caps"
        inputClass="qb-popover__input"
        draft={unsaved}
        onCommit={(text, typed) => void actions.submit([ops.setText(conn.id, 'label', text)], undefined, typed)}
        onLeave={onLeave}
        reopen={(typed) => {
          const { editing, readOnly } = useBoardUi.getState()
          return !editing && !readOnly && onReopen() && ui.restore(conn.id, 'label', typed)
        }}
      />
      <button
        type="button"
        className="q-btn q-btn--sm q-btn--quiet q-btn--danger qb-popover__delete"
        onClick={(e) => {
          onDelete(e.currentTarget)
          actions.removeWithUndo([{ id: conn.id, kind: 'Connection' }])
        }}
      >
        Delete Connection
      </button>
    </div>
  )
}
