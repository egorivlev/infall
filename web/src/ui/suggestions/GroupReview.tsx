import { useEffect, useState } from 'react'
import { canCheckConnection, groupStart, suggestions, toggleCard } from '../../lib'
import type { CardVM, GroupChoice, GroupFull, SuggestionVM } from '../../lib'
import { MarkdownView } from '../page/MarkdownView'
import { VisualFrame } from '../page/visuals/VisualFrame'
import { STATUS_WORD, acceptGroupWords, firstLines } from './words'

/** The first lines of a suggested Card's text, as its Page will show them. */
export function CardText({ text }: { text: string }) {
  const { first, more } = firstLines(text)
  return (
    <div className="qs-item__excerpt qs-item__excerpt--text">
      <MarkdownView text={first} />
      {more && '…'}
    </div>
  )
}

/** A Visual a Suggestion proposes: its caption and **Show**. Its source is not run, nor put in the page, until Show. */
export function ShowVisual({ caption, source }: { caption: string; source: string }) {
  const [shown, setShown] = useState(false)
  const name = caption.trim() || 'Untitled Visual'
  return (
    <div className="qs-visual">
      <div className="qs-visual__head">
        <span className="qs-visual__kind">Visual</span>
        <span className="qs-visual__caption">{name}</span>
        <span className="qs-spacer" />
        <button
          type="button"
          className="q-btn q-btn--sm qs-btn"
          aria-expanded={shown}
          aria-label={`${shown ? 'Hide' : 'Show'} ${name}`}
          onClick={() => setShown(!shown)}
        >
          {shown ? 'Hide' : 'Show'}
        </button>
      </div>
      {shown && <VisualFrame source={source} title={name} eager />}
    </div>
  )
}

type Loaded = {
  full: GroupFull
  choice: GroupChoice
  unavailable: ReadonlyMap<number, string>
  taken: ReadonlyMap<string, string>
}
type Load = { state: 'closed' } | { state: 'loading' } | { state: 'failed' } | ({ state: 'ready' } & Loaded)

type Props = {
  vm: SuggestionVM
  cards: ReadonlyMap<string, CardVM> // live Cards of the open Board
  /** Pending and not stale: parts can be chosen and the group accepted. */
  pending: boolean
  busy: boolean
  /** The accept button's wording for what is held (api.md §22). */
  held: boolean
  onAccept: (choice: GroupChoice) => void
  /** The buttons that follow the accept button (Share, Reject). */
  children?: React.ReactNode
}

/**
 * A group Suggestion (api.md §23): collapsed, its Frame and counts; opened, every Card and Connection with a checkbox, so a
 * Member takes in part of it. The list only outlines a group, so opening fetches it in full.
 */
export function GroupReview({ vm, cards, pending, busy, held, onAccept, children }: Props) {
  const s = vm.suggestion
  const outline = s.group_outline ?? s.group
  const [load, setLoad] = useState<Load>({ state: 'closed' })
  const [attempt, setAttempt] = useState(0)
  const open = load.state !== 'closed'

  // The group as it was fetched, with the Board as it is then; a Member's checks are theirs from there on.
  useEffect(() => {
    if (attempt === 0) return
    let live = true
    setLoad({ state: 'loading' })
    suggestions.full(s.id).then(
      (whole) => {
        if (!live) return
        if (!whole.group) return setLoad({ state: 'failed' })
        const start = groupStart(whole.group, {
          cards: [...cards.values()],
          sources: [],
          branchName: '',
        })
        setLoad({ state: 'ready', full: whole.group, ...start })
      },
      () => live && setLoad({ state: 'failed' }),
    )
    return () => {
      live = false
    }
    // `cards` is read when the group arrives, not followed: checks must not be reset by the Board moving.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [attempt, s.id])

  if (!outline) return null
  const ready = load.state === 'ready' ? load : null
  const nameOf = (key: string): string => {
    const own = ready?.full.cards.find((c) => c.key === key) ?? outline.cards.find((c) => c.key === key)
    if (own) return own.title.trim() || 'Untitled'
    const live = cards.get(key)
    return live ? live.title.trim() || 'Untitled' : 'Removed Card'
  }

  const check = (key: string) => ready && setLoad({ ...ready, choice: toggleCard(ready.choice, ready.full, key) })
  const checkConnection = (i: number) => {
    if (!ready) return
    const connections = new Set(ready.choice.connections)
    if (!connections.delete(i)) connections.add(i)
    setLoad({ ...ready, choice: { cards: ready.choice.cards, connections } })
  }

  return (
    <div className="qs-group" data-testid={`group-${s.id}`}>
      {pending && !open && (
        <div className="qs-item__actions">
          <button type="button" className="q-btn q-btn--sm q-btn--primary qs-btn" disabled={busy} onClick={() => setAttempt(attempt + 1)}>
            Review the parts
          </button>
          {children}
        </div>
      )}
      {open && load.state === 'loading' && <p className="qs-item__note">Loading the parts…</p>}
      {open && load.state === 'failed' && (
        <p className="q-error qs-item__error">
          The parts could not be loaded.{' '}
          <button type="button" className="qs-undo" onClick={() => setAttempt(attempt + 1)}>
            Try again
          </button>
        </p>
      )}
      {ready && (
        <>
          <ul className="qs-parts" aria-label="Cards">
            {ready.full.cards.map((c) => {
              const why = ready.taken.get(c.key)
              const id = `${s.id}-card-${c.key}`
              return (
                <li key={c.key} className="qs-part">
                  <label className="qs-part__check" htmlFor={id}>
                    <input
                      id={id}
                      type="checkbox"
                      checked={ready.choice.cards.has(c.key)}
                      disabled={!pending || busy}
                      onChange={() => check(c.key)}
                    />
                    <span className="qs-part__title">{c.title.trim() || 'Untitled'}</span>
                  </label>
                  <span className="qs-part__status">{STATUS_WORD[c.status ?? 'idea']}</span>
                  {why && <span className="qs-part__why">{why}</span>}
                  {c.summary && <p className="qs-item__excerpt">{c.summary}</p>}
                  {c.text && <CardText text={c.text} />}
                  {(c.visuals ?? []).map((v, i) => (
                    <ShowVisual key={i} caption={v.title ?? ''} source={v.source} />
                  ))}
                </li>
              )
            })}
          </ul>
          {ready.full.connections.length > 0 && (
            <ul className="qs-parts" aria-label="Connections">
              {ready.full.connections.map((c, i) => {
                const gone = ready.unavailable.get(i)
                const can = canCheckConnection(ready.choice, ready.full, i, ready.unavailable)
                const why = gone ?? (can ? undefined : 'Needs a Card that is left out.')
                const id = `${s.id}-connection-${i}`
                const label = c.label?.trim()
                return (
                  <li key={i} className="qs-part">
                    <label className="qs-part__check" htmlFor={id}>
                      <input
                        id={id}
                        type="checkbox"
                        checked={ready.choice.connections.has(i)}
                        disabled={!pending || busy || !can}
                        onChange={() => checkConnection(i)}
                      />
                      <span className="qs-part__title">
                        {nameOf(c.from)} {c.kind === 'directed' ? '→' : '—'} {nameOf(c.to)}
                      </span>
                    </label>
                    <span className="qs-part__status">{c.kind ?? 'related'}</span>
                    {label && <span className="qs-part__label">{label}</span>}
                    {why && <span className="qs-part__why">{why}</span>}
                  </li>
                )
              })}
            </ul>
          )}
          {pending && (
            <div className="qs-item__actions">
              <button
                type="button"
                className="q-btn q-btn--sm q-btn--primary qs-btn"
                disabled={busy || ready.choice.cards.size === 0}
                onClick={() => onAccept(ready.choice)}
              >
                {acceptGroupWords(
                  ready.choice.cards.size,
                  ready.full.cards.length,
                  ready.choice.connections.size,
                  ready.full.connections.length,
                  held,
                )}
              </button>
              {children}
            </div>
          )}
        </>
      )}
      {pending && open && !ready && <div className="qs-item__actions">{children}</div>}
    </div>
  )
}
