import { useLayoutEffect, useRef, useState } from 'react'
import type { KeyboardEvent } from 'react'
import { keyboardTaken, returnFocus } from './focus'
import { typedIn } from './typedIn'
import { UNSENT_MESSAGE, offerIfGone, offerUnsent } from './useBoardActions'
import { useUnsent } from '../unsent'
import { windowLeft } from '../windowLeft'

type Props = {
  initial: string
  /** 'enter' confirms on Enter (titles); 'mod-enter' confirms on ⌘/Ctrl+Enter (summaries). */
  confirm: 'enter' | 'mod-enter'
  label: string
  placeholder?: string
  className?: string
  /** What could not be saved: the editor opens with it, and takes the keyboard only if nothing in particular has it. */
  draft?: string
  /** `typed` is the text before trimming. */
  onCommit: (text: string, typed: string) => void
  onDone: () => void
}

/**
 * In-place text editor. It keeps its own draft, so remote updates to the same field never
 * overwrite what the person is typing. Blur confirms, Esc cancels (words that could not be saved are
 * offered for copying then: nothing else holds them); if it unmounts unfinished (the
 * entity was deleted elsewhere, another editor opened), nothing is sent and its words are offered for copying.
 */
export function InlineText({ initial, draft, confirm, label, placeholder, className, onCommit, onDone }: Props) {
  const ref = useRef<HTMLTextAreaElement>(null)
  const finished = useRef(false)
  const [start] = useState({ initial, restored: draft !== undefined })
  const saved = useRef(initial)
  useLayoutEffect(() => {
    saved.current = initial
  })

  useLayoutEffect(() => {
    // Effects run twice under StrictMode in development; the cleanup below must not
    // leave the editor permanently "finished" after the simulated unmount.
    finished.current = false
    const el = ref.current
    if (el && !(start.restored && keyboardTaken(el))) {
      el.focus({ preventScroll: true })
      // Restored words are not selected: the next key must not replace them.
      if (start.restored) el.setSelectionRange(el.value.length, el.value.length)
      else el.select()
    }
    return () => {
      const typed = el && (start.restored || typedIn(el.value, start.initial))
      if (!finished.current && typed && el.value.trim() !== saved.current) offerIfGone(el, el.value)
      finished.current = true // unmounting: never commit from a late blur
    }
  }, [start])

  const finish = (commit: boolean) => {
    if (finished.current) return
    finished.current = true
    const typed = ref.current?.value ?? ''
    const text = typed.trim()
    // Words put back after a failure were typed; otherwise only what differs from what the editor opened with was.
    if (commit && (start.restored || typedIn(typed, start.initial)) && text !== initial) onCommit(text, typed)
    if (!commit && start.restored && text !== initial) offerUnsent(typed, () => UNSENT_MESSAGE)
    onDone()
  }
  useUnsent({
    words: () => {
      const typed = ref.current?.value
      if (typed === undefined || finished.current || typed.trim() === initial) return null
      return start.restored || typedIn(typed, start.initial) ? typed : null
    },
    send: () => finish(true),
    failed: () => start.restored,
  })

  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    e.stopPropagation()
    if (e.key === 'Escape') {
      e.preventDefault()
      returnFocus(ref.current)
      finish(false)
    } else if (e.key === 'Enter' && (confirm === 'enter' ? !e.shiftKey : e.metaKey || e.ctrlKey)) {
      e.preventDefault()
      returnFocus(ref.current)
      finish(true)
    }
  }

  return (
    <textarea
      ref={ref}
      className={`qb-inline nodrag nopan nowheel ${className ?? ''}`}
      defaultValue={draft ?? initial}
      aria-label={label}
      placeholder={placeholder}
      rows={confirm === 'enter' ? 2 : 3}
      onKeyDown={onKeyDown}
      onBlur={(e) => {
        if (e.currentTarget.value.trim() !== '' || !windowLeft(e.currentTarget)) finish(true)
      }}
      onMouseDown={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
    />
  )
}
