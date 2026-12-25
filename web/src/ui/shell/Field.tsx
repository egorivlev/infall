import { useId, useRef } from 'react'
import type { Ref } from 'react'

type Props = {
  label: string
  name: string
  value: string
  onChange: (value: string) => void
  /**
   * Called when Tab leaves the field with something in it: the moment to say what is wrong with that. Not for an empty
   * field, which was merely left. And not when a press elsewhere takes the focus: an error coming or going then would
   * move what is being pressed, and the press would miss it. Sending the form checks everything.
   */
  onLeave?: () => void
  type?: string
  autoComplete?: string
  hint?: string
  error?: string
  min?: string
  mono?: boolean
  disabled?: boolean
  /** A format hint only; the label always says what the field is. */
  placeholder?: string
  maxLength?: number
  inputRef?: Ref<HTMLInputElement>
}

/** Visible label, input, optional hint (always shown), then the error. */
export function Field({ label, name, value, onChange, onLeave, type = 'text', autoComplete, hint, error, min, mono, disabled, placeholder, maxLength, inputRef }: Props) {
  const id = useId()
  const tab = useRef(false)
  const hintId = `${id}-hint`
  const errorId = `${id}-error`
  const described = [hint ? hintId : '', error ? errorId : ''].filter(Boolean).join(' ') || undefined
  return (
    <div className="q-field">
      <label className="q-label" htmlFor={id}>
        {label}
      </label>
      <input
        id={id}
        ref={inputRef}
        className={`q-input${error ? ' q-input--invalid' : ''}${mono ? ' q-mono' : ''}`}
        name={name}
        type={type}
        value={value}
        min={min}
        disabled={disabled}
        placeholder={placeholder}
        maxLength={maxLength}
        autoComplete={autoComplete}
        aria-invalid={error ? true : undefined}
        aria-describedby={described}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={(e) => {
          tab.current = e.key === 'Tab'
        }}
        onBlur={() => {
          if (tab.current && value.trim() !== '') onLeave?.()
          tab.current = false
        }}
        spellCheck={false}
      />
      {hint && (
        <p className="q-hint" id={hintId}>
          {hint}
        </p>
      )}
      {error && (
        <p className="q-error" id={errorId}>
          {error}
        </p>
      )}
    </div>
  )
}
