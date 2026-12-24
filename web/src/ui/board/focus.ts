import { useLayoutEffect, useRef } from 'react'
import type { RefObject } from 'react'

/**
 * After a field is confirmed or cancelled from the keyboard, put focus back where Board keys work:
 * the Card the field belongs to, else the Board itself. Never used after a blur caused by a click.
 */
export function returnFocus(from: Element | null) {
  const target = from?.closest<HTMLElement>('.react-flow__node[tabindex]') ?? from?.closest<HTMLElement>('.qb-board')
  if (target) queueMicrotask(() => target.isConnected && target.focus({ preventScroll: true }))
}

/**
 * Whether an editor that opens by itself must leave the keyboard where it is. It may take it only when nothing in
 * particular has it: the page as a whole, the Board, or the Card or title the editor belongs to. A field, a button,
 * a menu or another Card keeps it, and so does an open dialog. Otherwise nobody could leave an editor whose words
 * cannot be saved: each failure would pull them back into it.
 */
export function keyboardTaken(editor: Element | null): boolean {
  if (document.querySelector('[aria-modal="true"]')) return true
  const at = document.activeElement
  if (!at || at === document.body || at.matches('.qb-board')) return false
  return at !== editor?.closest('.react-flow__node, [data-title]')
}

/** Focus on a Card, or on the Board when the Card is gone (or too far out of view to be drawn). */
export function focusCard(id: string) {
  const board = document.querySelector<HTMLElement>('.qb-board')
  const card = board?.querySelector<HTMLElement>(`.react-flow__node-card[data-id="${CSS.escape(id)}"]`)
  ;(card ?? board)?.focus({ preventScroll: true })
}

/**
 * When `root` goes away with the focus in it, the browser leaves the focus nowhere, and no Board key works. `to` then
 * puts it somewhere; it is not called when whoever closed `root` has done so already.
 */
export function useLostFocus(root: RefObject<HTMLElement | null>, to: (() => void) | undefined) {
  const latest = useRef(to)
  useLayoutEffect(() => {
    latest.current = to
  })
  useLayoutEffect(() => {
    const el = root.current
    return () => {
      if (!el?.contains(document.activeElement)) return
      queueMicrotask(() => {
        if (!el.isConnected && document.activeElement === document.body) latest.current?.()
      })
    }
  }, [root])
}
