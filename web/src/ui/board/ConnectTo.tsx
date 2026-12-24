import { useId, useLayoutEffect, useMemo, useRef, useState } from 'react'
import type { KeyboardEvent, RefObject } from 'react'
import type { CardVM } from '../../lib'
import { createCardChoices } from './cardChoices'

type Props = {
  /** The Board's other Cards. */
  cards: readonly CardVM[]
  onPick: (cardId: string) => void
  buttonRef: RefObject<HTMLButtonElement | null>
}

/**
 * "Connect to a Card…": a button that becomes a search field with the other Cards under it. ↑ ↓ move, Enter picks,
 * Esc gives the focus back to the button; leaving the field closes it.
 */
export function ConnectTo({ cards, onPick, buttonRef }: Props) {
  const [open, setOpen] = useState(false)
  const returning = useRef(false)

  // The button is only there again once the search is gone.
  useLayoutEffect(() => {
    if (open || !returning.current) return
    returning.current = false
    buttonRef.current?.focus()
  }, [open, buttonRef])

  if (!open)
    return (
      <button ref={buttonRef} type="button" className="q-btn q-btn--sm qb-connect__btn" onClick={() => setOpen(true)}>
        Connect to a Card…
      </button>
    )
  return (
    <CardSearch
      cards={cards}
      onPick={(id) => {
        setOpen(false)
        onPick(id)
      }}
      onClose={(back) => {
        returning.current = back
        setOpen(false)
      }}
    />
  )
}

function CardSearch({ cards, onPick, onClose }: { cards: readonly CardVM[]; onPick: (id: string) => void; onClose: (back: boolean) => void }) {
  const id = useId()
  const listId = `${id}-list`
  const [query, setQuery] = useState('')
  const [active, setActive] = useState(0)
  const [choose] = useState(createCardChoices)
  const { shown, total } = useMemo(() => choose(cards, query), [choose, cards, query])
  const current = Math.min(active, shown.length - 1)
  const input = useRef<HTMLInputElement>(null)
  const list = useRef<HTMLUListElement>(null)

  useLayoutEffect(() => {
    input.current?.focus()
    input.current?.parentElement?.scrollIntoView?.({ block: 'nearest' }) // the list under the field too
  }, [])
  useLayoutEffect(() => {
    list.current?.children[current]?.scrollIntoView?.({ block: 'nearest' })
  }, [current])

  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.nativeEvent.isComposing) return
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      if (shown.length > 0) setActive((current + (e.key === 'ArrowDown' ? 1 : shown.length - 1)) % shown.length)
    } else if (e.key === 'Enter') {
      e.preventDefault()
      const card = shown[current]
      if (card) onPick(card.id)
    } else if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      onClose(true)
    }
  }

  return (
    <div
      className="qb-connect"
      onBlur={(e) => {
        if (e.relatedTarget instanceof Node && !e.currentTarget.contains(e.relatedTarget)) onClose(false)
      }}
    >
      <label className="q-sr" htmlFor={id}>
        Card to connect to
      </label>
      <input
        id={id}
        ref={input}
        className="q-input qb-connect__input"
        role="combobox"
        placeholder="Search by title"
        autoComplete="off"
        spellCheck={false}
        aria-autocomplete="list"
        aria-expanded={shown.length > 0}
        aria-controls={shown.length > 0 ? listId : undefined}
        aria-activedescendant={shown.length > 0 ? `${listId}-${current}` : undefined}
        value={query}
        onChange={(e) => {
          setQuery(e.target.value)
          setActive(0)
        }}
        onKeyDown={onKeyDown}
      />
      {shown.length > 0 ? (
        <ul ref={list} id={listId} role="listbox" aria-label="Cards to connect to" className="qb-connect__list">
          {shown.map((c, i) => (
            <li
              key={c.id}
              id={`${listId}-${i}`}
              role="option"
              aria-selected={i === current}
              className={`qb-connect__opt${c.title ? '' : ' is-empty'}`}
              // Keep focus in the field: a press on the list must not blur it first.
              onMouseDown={(e) => e.preventDefault()}
              onMouseEnter={() => setActive(i)}
              onClick={() => onPick(c.id)}
            >
              {c.title || 'Untitled'}
            </li>
          ))}
        </ul>
      ) : (
        <p className="q-hint" role="status">
          {cards.length === 0 ? 'There is no other Card on this Board.' : 'No Cards match.'}
        </p>
      )}
      {total > shown.length && (
        <p className="q-hint">
          {shown.length} of {total} Cards. Type part of a title to find the others.
        </p>
      )}
    </div>
  )
}
