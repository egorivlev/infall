import { useLayoutEffect, useRef, useState } from 'react'
import type { KeyboardEvent } from 'react'
import { keyboardTaken } from '../board/focus'
import { typedIn } from '../board/typedIn'
import { UNSENT_MESSAGE, offerUnsent } from '../board/useBoardActions'
import { useUnsent } from '../unsent'
import { windowLeft } from '../windowLeft'

export type DraftResult = {
  /** false when the person pressed Esc. */
  commit: boolean
  text: string
  /** false when the text is what the editor opened with. Words put back after a failure count as typed. */
  typed: boolean
  /** Finished from the keyboard (Enter / Esc) rather than by leaving the field. */
  keyboard: boolean
}

type Props = {
  initial: string
  label: string
  /** 'enter' finishes on Enter (the title); 'mod-enter' on ⌘/Ctrl+Enter (a Block). */
  confirm: 'enter' | 'mod-enter'
  /** Select everything on open (the title) instead of putting the caret at the end. */
  selectAll?: boolean
  className?: string
  placeholder?: string
  describedBy?: string
  onFinish: (result: DraftResult) => void
  /** What could not be saved: the editor opens with it, and takes the keyboard only if nothing in particular has it. */
  draft?: string
  /** The editor went away without finishing, holding words that differ from `initial`. */
  onAbandon?: (text: string) => void
  /** It stays open, empty, while the whole window has lost the keyboard (true), and has it again or is gone (false). */
  onWaiting?: (waiting: boolean) => void
}

function grow(el: HTMLTextAreaElement) {
  el.style.height = 'auto'
  el.style.height = `${el.scrollHeight}px`
}

/**
 * An in-place editor that owns its draft: the textarea is uncontrolled, so typing re-renders
 * nothing — not this component, not its siblings, not the Board — and remote updates to the same
 * text never overwrite what is being typed. Blur or the confirm key finishes (while it is empty, not a blur of
 * the whole window), Esc cancels. If it
 * unmounts because the thing was removed elsewhere, nothing is reported.
 */
export function DraftArea({ initial, label, confirm, selectAll, className, placeholder, describedBy, onFinish, draft, onAbandon, onWaiting }: Props) {
  const ref = useRef<HTMLTextAreaElement>(null)
  const finished = useRef(false)
  const [start] = useState({ initial, restored: draft !== undefined })
  const isTyped = (text: string) => start.restored || typedIn(text, start.initial)
  const latest = useRef({ initial, onAbandon, onWaiting })
  useLayoutEffect(() => {
    latest.current = { initial, onAbandon, onWaiting }
  })

  useLayoutEffect(() => {
    // StrictMode runs this effect twice in development (mount, simulated unmount, mount). The
    // cleanup marks the editor finished so a late blur cannot commit; this line must undo that
    // for the second run, or the editor would never finish again. Same pattern as board/InlineText.
    finished.current = false
    const el = ref.current
    if (el) {
      grow(el)
      if (!(start.restored && keyboardTaken(el))) {
        el.focus({ preventScroll: true })
        // Restored words are never selected: the next key must not replace them.
        if (selectAll && !start.restored) el.select()
        else el.setSelectionRange(el.value.length, el.value.length)
      }
    }
    return () => {
      const now = latest.current
      const typed = el && (start.restored || typedIn(el.value, start.initial)) && typedIn(el.value, now.initial)
      if (!finished.current && typed) now.onAbandon?.(el.value)
      finished.current = true
      now.onWaiting?.(false)
    }
  }, [selectAll, start])

  const finish = (commit: boolean, keyboard: boolean) => {
    if (finished.current) return
    finished.current = true
    const text = ref.current?.value ?? initial
    // Esc in words that could not be saved: nothing else holds them.
    if (!commit && start.restored && typedIn(text, initial)) offerUnsent(text, () => UNSENT_MESSAGE)
    onFinish({ commit, text, typed: isTyped(text), keyboard })
  }
  useUnsent({
    words: () => {
      const text = ref.current?.value
      return text !== undefined && !finished.current && isTyped(text) && typedIn(text, initial) ? text : null
    },
    send: () => finish(true, false),
    failed: () => start.restored,
  })

  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    e.stopPropagation() // the panel's own Esc must not see keys typed here
    if (e.key === 'Escape') {
      e.preventDefault()
      finish(false, true)
    } else if (e.key === 'Enter' && (confirm === 'enter' ? !e.shiftKey : e.metaKey || e.ctrlKey)) {
      e.preventDefault()
      finish(true, true)
    }
  }

  return (
    <textarea
      ref={ref}
      className={className}
      defaultValue={draft ?? initial}
      aria-label={label}
      aria-describedby={describedBy}
      placeholder={placeholder}
      rows={1}
      spellCheck
      onInput={(e) => grow(e.currentTarget)}
      onKeyDown={onKeyDown}
      onBlur={(e) => {
        if (e.currentTarget.value.trim() !== '' || !windowLeft(e.currentTarget)) finish(true, false)
        else if (!finished.current) onWaiting?.(true)
      }}
      onFocus={() => onWaiting?.(false)}
    />
  )
}
