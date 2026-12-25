import { useLayoutEffect, useRef, useState } from 'react'
import type { FocusEvent, KeyboardEvent } from 'react'
import { keyboardTaken, returnFocus } from './focus'
import { typedIn } from './typedIn'
import { UNSENT_MESSAGE, offerIfGone, offerUnsent } from './useBoardActions'
import type { Typed } from './useBoardActions'
import { useUnsent } from '../unsent'
import { windowLeft } from '../windowLeft'

type Props = {
  /** Which words these are, e.g. `title:<card id>`. */
  name: string
  label: string
  value: string
  multiline?: boolean
  placeholder?: string
  className?: string
  labelClass?: string
  inputClass?: string
  /** Words that could not be saved: the field opens with them, and takes the keyboard if nothing in particular has it. */
  draft?: string
  onCommit: (text: string, typed: Typed) => void
  /** Enter or Esc: where the keyboard goes from here. By default to the Card or the Board. */
  onLeave?: (how: 'enter' | 'escape', from: Element) => void
  /** Shows this field again with words that could not be saved, once it is gone; false when it cannot. */
  reopen?: (typed: string) => boolean
}

/**
 * Follows the snapshot until focused; then keeps its own draft until blur, so remote updates never overwrite typing.
 * Words that could not be saved come back as the draft.
 */
export function TextField({ name, label, value, multiline, placeholder, className, labelClass, inputClass, draft: unsaved, onCommit, onLeave, reopen }: Props) {
  const [draft, setDraft] = useState<string | null>(unsaved ?? null)
  const [opensWith] = useState(unsaved)
  const cancelledRef = useRef(false)
  const input = useRef<HTMLInputElement & HTMLTextAreaElement>(null)
  // What the field holds that was not sent, for the callbacks that outlive a render.
  const held = useRef({ draft, value })
  // What it held when the keyboard came into it. Null for words put back after a failure: those were typed.
  const opened = useRef<string | null>(null)
  const isTyped = (text: string) => opened.current === null || typedIn(text, opened.current)
  const mounted = useRef(true)
  useLayoutEffect(() => {
    held.current = { draft, value }
  })
  useLayoutEffect(() => {
    mounted.current = true
    const el = input.current
    return () => {
      mounted.current = false
      const { draft: left, value: saved } = held.current
      const typed = left !== null && (opened.current === null || typedIn(left, opened.current))
      if (el && typed && left.trim() !== saved) offerIfGone(el, left)
    }
  }, [])
  useLayoutEffect(() => {
    if (opensWith === undefined || keyboardTaken(input.current)) return
    input.current?.focus()
    input.current?.setSelectionRange(opensWith.length, opensWith.length)
  }, [opensWith])
  const restore = (typed: string) => {
    if (!mounted.current) return reopen?.(typed) ?? false
    if (held.current.draft !== null) return false
    held.current = { ...held.current, draft: typed }
    opened.current = null
    setDraft(typed)
    return true
  }
  const commit = () => {
    const { draft, value } = held.current // not this render's: it may be called again before the next
    const typed = draft ?? value
    const text = typed.trim()
    const changed = draft !== null && isTyped(typed)
    const putBack = draft !== null && opened.current === null
    opened.current = null
    held.current = { ...held.current, draft: null }
    setDraft(null)
    if (cancelledRef.current) {
      cancelledRef.current = false
      if (putBack && text !== value) offerUnsent(typed, () => UNSENT_MESSAGE) // Esc: nothing else holds them
      return
    }
    if (changed && text !== value) onCommit(text, { field: name, text: typed, restore: () => restore(typed) })
  }
  useUnsent({
    words: () => {
      const { draft: left, value: saved } = held.current
      return left !== null && isTyped(left) && left.trim() !== saved ? left : null
    },
    send: () => {
      commit()
      input.current?.blur() // the page may stay: the field is left like any other
    },
    failed: () => opened.current === null,
  })
  const leave = (how: 'enter' | 'escape', from: HTMLElement) => {
    if (onLeave) onLeave(how, from)
    else returnFocus(from)
    from.blur()
  }
  const onKeyDown = (e: KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) => {
    e.stopPropagation()
    if (e.key === 'Escape') {
      cancelledRef.current = true
      leave('escape', e.currentTarget)
    } else if (e.key === 'Enter' && (!multiline || e.metaKey || e.ctrlKey)) {
      e.preventDefault()
      leave('enter', e.currentTarget)
    }
  }
  const common = {
    ref: input,
    className: `q-input${inputClass ? ` ${inputClass}` : ''}`,
    value: draft ?? value,
    placeholder,
    onFocus: () => {
      if (draft !== null) return
      opened.current = value
      setDraft(value)
    },
    onBlur: (e: FocusEvent<HTMLElement>) => {
      const emptied = held.current.draft?.trim() === '' && held.current.value !== ''
      if (!emptied || !windowLeft(e.currentTarget)) commit()
    },
    onKeyDown,
  }
  return (
    <label className={className ?? 'q-field'}>
      <span className={labelClass ?? 'q-label'}>{label}</span>
      {multiline ? (
        <textarea {...common} rows={5} onChange={(e) => setDraft(e.target.value)} />
      ) : (
        <input {...common} onChange={(e) => setDraft(e.target.value)} />
      )}
    </label>
  )
}
