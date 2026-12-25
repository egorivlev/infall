import { useLayoutEffect, useMemo, useRef, useState } from 'react'
import { newId, ops } from '../../lib'
import type { CardVM, ConnectionVM, Status } from '../../lib'
import { pagePanel } from '../bridge'
import { ConnectionFields } from './ConnectionFields'
import { ConnectTo } from './ConnectTo'
import { focusCard, useLostFocus } from './focus'
import { StatusGlyph } from './StatusGlyph'
import { StatusMenu } from './StatusMenu'
import { STATUS_LABEL, STATUS_TOKEN } from './status'
import { TextField } from './TextField'
import { useBoardActions } from './useBoardActions'

type Props = {
  card: CardVM
  connections: readonly ConnectionVM[] // all Connections; the inspector picks this Card's
  cards: ReadonlyMap<string, CardVM>
  readOnly: boolean
  onSelectCard: (id: string) => void
  onDelete: () => void
  onClose: () => void
}

type Row = { id: string; conn: ConnectionVM; other: CardVM; mark: string }

function rowsFor(card: CardVM, connections: readonly ConnectionVM[], cards: ReadonlyMap<string, CardVM>): Row[] {
  const out: Row[] = []
  for (const c of connections) {
    if (c.from !== card.id && c.to !== card.id) continue
    const outgoing = c.from === card.id
    const other = cards.get(outgoing ? c.to : c.from)
    if (!other) continue
    const mark = c.kind === 'directed' ? (outgoing ? '→' : '←') : '—'
    out.push({ id: c.id, conn: c, other, mark })
  }
  return out
}

/**
 * The Card's Connections: each a jump to its other Card and, where the Board can be edited, "Edit" with the same
 * fields as the popover on its line, opened in place. "Connect to a Card…" makes one without the pointer.
 */
function Connections({ card, connections, cards, readOnly, onSelectCard }: Pick<Props, 'card' | 'connections' | 'cards' | 'readOnly' | 'onSelectCard'>) {
  const actions = useBoardActions()
  const rows = useMemo(() => rowsFor(card, connections, cards), [card, connections, cards])
  const others = useMemo(() => [...cards.values()].filter((c) => c.id !== card.id), [cards, card.id])
  const [editing, setEditing] = useState<string | null>(null)
  // The Connection being edited is gone: should it come back (a Redo), it does not open by itself.
  if (editing !== null && (readOnly || !rows.some((r) => r.id === editing))) setEditing(null)
  const section = useRef<HTMLElement>(null)
  const connectButton = useRef<HTMLButtonElement>(null)
  // As last drawn, for a failure that is known later; null once the inspector shows another Card.
  const shown = useRef<{ rows: Row[]; editing: string | null } | null>(null)
  useLayoutEffect(() => {
    shown.current = { rows, editing }
    return () => {
      shown.current = null
    }
  }, [rows, editing])

  const focusEdit = (id: string | undefined) => {
    const button = id === undefined ? null : section.current?.querySelector<HTMLElement>(`[data-edit="${CSS.escape(id)}"]`)
    ;(button ?? connectButton.current)?.focus()
  }
  const connect = (to: string) => {
    const id = newId()
    void actions.submit([ops.createConnection({ id, from: card.id, to })])
    setEditing(id)
  }

  return (
    <section ref={section} className="qb-inspector__section">
      <h3 className="q-caps">Connections</h3>
      {rows.length === 0 ? (
        <p className="q-hint">{readOnly ? 'No Connections.' : 'No Connections yet.'}</p>
      ) : (
        <ul className="qb-inspector__conns">
          {rows.map((r, i) => (
            <li key={r.id} className={editing === r.id ? 'is-open' : undefined}>
              <div className="qb-inspector__row">
                <button type="button" className="qb-inspector__conn" onClick={() => onSelectCard(r.other.id)}>
                  <span className="qb-inspector__mark" aria-hidden="true">
                    {r.mark}
                  </span>
                  <span className="qb-inspector__other">{r.other.title || 'Untitled'}</span>
                  {(r.conn.label || r.conn.kind === 'contradicts') && (
                    <span className="qb-inspector__kind q-mono">{r.conn.label || 'contradicts'}</span>
                  )}
                </button>
                {!readOnly && (
                  <button
                    type="button"
                    className="q-btn q-btn--sm q-btn--quiet"
                    data-edit={r.id}
                    aria-label={`Edit the Connection to ${r.other.title || 'Untitled'}`}
                    aria-expanded={editing === r.id}
                    onClick={() => setEditing(editing === r.id ? null : r.id)}
                  >
                    Edit
                  </button>
                )}
              </div>
              {editing === r.id && !readOnly && (
                <ConnectionFields
                  conn={r.conn}
                  focusKind
                  onLeave={() => {
                    focusEdit(r.id)
                    setEditing(null)
                  }}
                  onDelete={() => {
                    focusEdit((rows[i + 1] ?? rows[i - 1])?.id)
                    setEditing(null)
                  }}
                  onReopen={() => {
                    const now = shown.current
                    if (!now || now.editing !== null || !now.rows.some((x) => x.id === r.id)) return false
                    setEditing(r.id)
                    return true
                  }}
                  onLost={() => connectButton.current?.focus()}
                />
              )}
            </li>
          ))}
        </ul>
      )}
      {!readOnly && <ConnectTo cards={others} onPick={connect} buttonRef={connectButton} />}
    </section>
  )
}

export function Inspector({ card, connections, cards, readOnly, onSelectCard, onDelete, onClose }: Props) {
  const actions = useBoardActions()
  const root = useRef<HTMLElement>(null)
  const back = () => focusCard(card.id)
  useLostFocus(root, back) // ×, Delete Card, or the Card deleted by someone else
  const setStatus = (s: Status) => {
    if (s !== card.status) void actions.submit([ops.setStatus(card.id, s)])
  }

  return (
    <aside
      ref={root}
      className="qb-inspector"
      data-testid="inspector"
      aria-label="Card inspector"
      onKeyDown={(e) => {
        if (e.key === 'Escape') back() // a field, a search or a Connection open in here has used its own
      }}
    >
      <header className="qb-inspector__head">
        <span className="q-caps">Card</span>
        <span className="qb-inspector__id q-mono" title={card.id}>
          {card.id.slice(0, 8)}
        </span>
        <span className="qb-spacer" />
        <button type="button" className="q-btn q-btn--icon q-btn--quiet q-btn--sm" aria-label="Close" title="Close" onClick={onClose}>
          ×
        </button>
      </header>

      <div className="qb-inspector__body">
        <button type="button" className="q-btn q-btn--primary qb-inspector__open" onClick={() => pagePanel.open(card.id)}>
          Open Page
        </button>
        {readOnly ? (
          <>
            <h2 className={`qb-inspector__title${card.title ? '' : ' is-empty'}`}>{card.title || 'Untitled'}</h2>
            <div className="qb-inspector__status" style={{ color: `var(--q-st-${STATUS_TOKEN[card.status]})` }}>
              <StatusGlyph status={card.status} size={11} label={null} />
              <span>{STATUS_LABEL[card.status]}</span>
            </div>
            {card.summary && <p className="qb-inspector__summary">{card.summary}</p>}
          </>
        ) : (
          <>
            <TextField
              key={`${card.id}-title`}
              name={`title:${card.id}`}
              label="Title"
              value={card.title}
              placeholder="Untitled"
              onCommit={(t, typed) => void actions.submit([ops.setText(card.id, 'title', t)], { join: `new:${card.id}` }, typed)}
              onLeave={back}
            />
            <TextField
              key={`${card.id}-summary`}
              name={`summary:${card.id}`}
              label="Summary"
              value={card.summary}
              multiline
              onCommit={(t, typed) => void actions.submit([ops.setText(card.id, 'summary', t)], undefined, typed)}
              onLeave={back}
            />
            <div className="q-field">
              <span className="q-label">Status</span>
              <StatusMenu variant="inline" value={card.status} onPick={setStatus} label="Status" />
            </div>
          </>
        )}

        <Connections card={card} connections={connections} cards={cards} readOnly={readOnly} onSelectCard={onSelectCard} />
      </div>

      {!readOnly && (
        <footer className="qb-inspector__foot">
          <button type="button" className="q-btn q-btn--danger" onClick={onDelete}>
            Delete Card
          </button>
        </footer>
      )}
    </aside>
  )
}
