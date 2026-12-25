import { useId, useLayoutEffect, useRef } from 'react'
import type { RefObject } from 'react'
import './board.css'
import { useCopy } from '../settings/useCopy'
import { useToastAreas, useToasts, toasts } from './toastStore'
import { isMac } from './undoActions'
import type { ToastItem } from './toastStore'

/** Words that were not saved, to read and copy. The field also lets them be copied by hand where the Clipboard cannot be used. */
function TypedText({ text }: { text: string }) {
  const ref = useRef<HTMLTextAreaElement>(null)
  const { state, copy } = useCopy()
  return (
    <>
      <textarea ref={ref} className="qb-toast__text" aria-label="What you typed" readOnly rows={3} value={text} />
      <button
        type="button"
        className="q-btn q-btn--sm qb-toast__action"
        onClick={() => {
          ref.current?.select()
          void copy(text)
        }}
      >
        {state === 'copied' ? 'Copied' : state === 'failed' ? `Press ${isMac() ? '⌘C' : 'Ctrl+C'} to copy` : 'Copy'}
      </button>
    </>
  )
}

/**
 * After a toast went with the keyboard in it: to the next toast, else to where the keyboard was before it came to the
 * toasts, else to the Board or the screen's main area.
 */
function keepFocus(button: HTMLElement, before: HTMLElement | null, run: () => void) {
  const all = [...document.querySelectorAll('.qb-toasts [data-testid="toast"]')]
  const mine = button.closest('[data-testid="toast"]')
  const next = mine ? all[all.indexOf(mine) + 1]?.querySelector<HTMLElement>('.qb-toast__close') : null
  run()
  queueMicrotask(() => {
    if (button.isConnected || document.activeElement !== document.body) return
    const to = next?.isConnected ? next : before?.isConnected && before !== document.body ? before : document.querySelector<HTMLElement>('.qb-board, main')
    if (!to) return
    if (to.tagName === 'MAIN' && !to.hasAttribute('tabindex')) to.tabIndex = -1
    to.focus({ preventScroll: true })
  })
}

type Before = RefObject<HTMLElement | null>

function Item({ t, before }: { t: ToastItem; before: Before }) {
  return (
    <div className={`qb-toast${t.text === undefined ? '' : ' qb-toast--typed'}`} data-testid="toast" title={t.title}>
      <span className="qb-toast__msg">{t.message}</span>
      {t.text !== undefined && <TypedText text={t.text} />}
      {t.action && (
        <button type="button" className="q-btn q-btn--sm qb-toast__action" onClick={(e) => keepFocus(e.currentTarget, before.current, t.action!.run)}>
          {t.action.label}
        </button>
      )}
      <button
        type="button"
        className="qb-toast__close"
        aria-label="Dismiss"
        title="Dismiss"
        onClick={(e) => keepFocus(e.currentTarget, before.current, () => toasts.dismiss(t.id))}
      >
        ×
      </button>
    </div>
  )
}

function Area({ typedOnly = false }: { typedOnly?: boolean }) {
  const items = useToasts((s) => s.items)
  const before = useRef<HTMLElement | null>(null)
  const headingId = useId()
  // Toasts with typed words stay until dismissed, so they can be many: newest first, in one box that scrolls.
  const typed = items.filter((t) => t.text !== undefined).reverse()
  const many = typed.length > 1
  return (
    <div
      className="qb-toasts"
      role="status"
      aria-live="polite"
      onFocus={(e) => {
        const from = e.relatedTarget
        if (from instanceof HTMLElement && !e.currentTarget.contains(from)) before.current = from
      }}
    >
      {!typedOnly && items.map((t) => (t.text === undefined ? <Item key={t.id} t={t} before={before} /> : null))}
      {typed.length > 0 && (
        <div className={many ? 'qb-toast-group' : 'qb-toast-single'} role={many ? 'group' : undefined} aria-labelledby={many ? headingId : undefined}>
          {many && (
            <p className="qb-toast-group__head" id={headingId}>
              {typed.length} texts were not saved
            </p>
          )}
          <div className="qb-toast-group__list">
            {typed.map((t) => (
              <Item key={t.id} t={t} before={before} />
            ))}
          </div>
        </div>
      )}
    </div>
  )
}

/** The toasts of a Board or a Page. `over`: of a panel in front of those, which then shows them instead (the PDF reader). */
export function Toast({ over = false }: { over?: boolean }) {
  useLayoutEffect(() => {
    const add = (n: 1 | -1) => useToastAreas.setState((s) => ({ count: s.count + n, over: s.over + (over ? n : 0) }))
    add(1)
    return () => add(-1)
  }, [over])
  const covered = useToastAreas((s) => s.over > 0) && !over
  return covered ? null : <Area />
}

/** For every other screen of a signed-in Member: the typed words only, and nothing while a Board or a Page shows toasts. */
export function ToastEverywhere() {
  const elsewhere = useToastAreas((s) => s.count > 0)
  const typed = useToasts((s) => s.items.some((t) => t.text !== undefined))
  return elsewhere || !typed ? null : <Area typedOnly />
}
