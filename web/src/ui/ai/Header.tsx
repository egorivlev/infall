import { useCallback, useEffect, useId, useRef, useState } from 'react'
import { ai, useAiModel } from '../../lib'
import type { AiSnapshot } from '../../lib'
import { aiPanel } from '../bridge'
import { formatShortDate } from '../shell/dates'
import { Icon } from '../shell/Icon'
import { useDismiss } from '../shell/useDismiss'
import { CollapseIcon, CrossIcon, ListIcon } from './icons'
import { MODEL_CHOICES, providerWords } from './words'

/** "AI", what answers, New Conversation, the Conversations menu, and collapse. */
export function Header({ snapshot }: { snapshot: AiSnapshot }) {
  const { setup, busy } = snapshot
  const answeredBy = setup.provider === 'claude-code' ? latestModel(snapshot) : undefined
  const provider = providerWords(setup, answeredBy)
  const ready = setup.provider !== 'none'
  return (
    <div className="qa-head">
      <h2 className="qa-head__title">AI</h2>
      <span className="qa-head__provider" title={provider.title}>
        {provider.label}
      </span>
      {setup.provider === 'claude-code' && <ModelPicker title={provider.title} />}
      <span className="qa-head__space" />
      {ready && (
        <>
          <button
            type="button"
            className="qa-iconbtn"
            aria-label="New Conversation"
            title={busy ? 'New Conversation (after this answer)' : 'New Conversation'}
            disabled={busy}
            onClick={() => ai.newConversation()}
          >
            <Icon name="plus" size={13} />
          </button>
          <ConversationsMenu snapshot={snapshot} />
        </>
      )}
      <button type="button" className="qa-iconbtn" aria-label="Collapse the AI sidebar" title="Collapse the AI sidebar" onClick={() => aiPanel.close()}>
        <CollapseIcon />
      </button>
    </div>
  )
}

/** The model that wrote the latest finished answer of the current Conversation, as `done` reported it. */
function latestModel(snapshot: AiSnapshot): string | undefined {
  const messages = snapshot.current?.messages ?? []
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i]
    if (m.role === 'assistant' && m.status === 'done' && m.model) return m.model
  }
  return undefined
}

const OTHER = '__other__'
const DEFAULT = '__default__'

/** Which model Claude Code uses on this computer (desktop.md, "The sidebar's model"). Not shown without the app's support. */
function ModelPicker({ title }: { title?: string }) {
  const { model, loaded } = useAiModel()
  const available = ai.model.available()
  const [typing, setTyping] = useState(false)
  const [text, setText] = useState('')
  const [error, setError] = useState<string | null>(null)
  const errorId = useId()
  useEffect(() => {
    if (available) void ai.model.refresh()
  }, [available])
  if (!available) return null

  const alias = model !== null && MODEL_CHOICES.some((c) => c.value === model)
  const selected = model === null ? DEFAULT : alias ? model : OTHER
  const choose = async (value: string | null) => {
    setError(null)
    try {
      await ai.model.set(value)
      setTyping(false)
    } catch (e) {
      setError(e instanceof Error ? e.message : 'The model could not be changed.')
    }
  }
  const showInput = typing || (loaded && selected === OTHER)
  // A full id saved earlier is what the field holds until the Member types.
  const shown = typing ? text : selected === OTHER && model !== null ? model : ''

  return (
    <>
      <select
        className="qa-model"
        aria-label="Model"
        title={[title, 'The model Claude Code uses on this computer. Default: Claude Code decides.'].filter(Boolean).join(' · ')}
        value={typing ? OTHER : selected}
        onChange={(e) => {
          const value = e.target.value
          if (value === OTHER) {
            setText(model !== null && !alias ? model : '')
            setTyping(true)
          } else void choose(value === DEFAULT ? null : value)
        }}
      >
        <option value={DEFAULT}>Default</option>
        {MODEL_CHOICES.map((c) => (
          <option key={c.value} value={c.value}>
            {c.name}
          </option>
        ))}
        <option value={OTHER}>{!typing && model !== null && !alias ? `Other: ${model}` : 'Other…'}</option>
      </select>
      {showInput && (
        <form
          className="qa-model__other"
          onSubmit={(e) => {
            e.preventDefault()
            const value = shown.trim()
            if (value === '') {
              setError('Type a model id, or pick Default.')
              return
            }
            void choose(value)
          }}
        >
          <input
            className="qa-model__input"
            aria-label="Model id"
            placeholder="e.g. claude-opus-4-5"
            value={shown}
            maxLength={80}
            spellCheck={false}
            aria-invalid={error ? true : undefined}
            aria-describedby={error ? errorId : undefined}
            onChange={(e) => {
              setText(e.target.value)
              setTyping(true)
            }}
          />
          <button type="submit" className="q-btn q-btn--sm">
            Use
          </button>
        </form>
      )}
      {error && (
        <span id={errorId} role="alert" className="qa-model__error">
          {error}
        </span>
      )}
    </>
  )
}

function ConversationsMenu({ snapshot }: { snapshot: AiSnapshot }) {
  const { conversations, current, busy } = snapshot
  const id = useId()
  const [open, setOpen] = useState(false)
  const [confirming, setConfirming] = useState<string | null>(null)
  const box = useRef<HTMLDivElement>(null)
  const trigger = useRef<HTMLButtonElement>(null)
  const close = useCallback(() => {
    setOpen(false)
    setConfirming(null)
  }, [])
  useDismiss(open, close, box, trigger)

  return (
    <div className="qa-convs" ref={box}>
      <button
        ref={trigger}
        type="button"
        className="qa-iconbtn"
        aria-label="Conversations"
        title="Conversations"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        onClick={() => (open ? close() : setOpen(true))}
      >
        <ListIcon />
      </button>
      {open && (
        <div id={id} className="qa-convs__pop" role="group" aria-label="Conversations">
          <div className="q-caps qa-convs__label">Conversations</div>
          {conversations.length === 0 ? (
            <p className="q-hint qa-convs__empty">No Conversations yet. They are kept on this device only.</p>
          ) : (
            <ul className="qa-convs__list">
              {conversations.map((c) => {
                const title = c.title.trim() || 'New Conversation'
                return (
                  <li key={c.id} className="qa-convs__row">
                    {confirming === c.id ? (
                      <div className="qa-convs__confirm" role="group" aria-label={`Delete the Conversation “${title}”?`}>
                        <span className="qa-convs__ask">Delete this Conversation?</span>
                        <button
                          type="button"
                          className="q-btn q-btn--sm q-btn--danger"
                          autoFocus
                          onClick={() => {
                            ai.remove(c.id)
                            setConfirming(null)
                            trigger.current?.focus()
                          }}
                        >
                          Delete
                        </button>
                        <button type="button" className="q-btn q-btn--sm q-btn--quiet" onClick={() => setConfirming(null)}>
                          Cancel
                        </button>
                      </div>
                    ) : (
                      <>
                        <button
                          type="button"
                          className="qa-convs__open"
                          aria-current={current?.id === c.id ? 'true' : undefined}
                          disabled={busy}
                          onClick={() => {
                            ai.open(c.id)
                            close()
                            trigger.current?.focus()
                          }}
                        >
                          <span className="qa-convs__title">{title}</span>
                          <span className="qa-convs__date">{formatShortDate(c.updatedAt)}</span>
                        </button>
                        <button
                          type="button"
                          className="qa-iconbtn qa-convs__del"
                          aria-label={`Delete the Conversation “${title}”`}
                          title="Delete this Conversation"
                          disabled={busy && current?.id === c.id}
                          onClick={() => setConfirming(c.id)}
                        >
                          <CrossIcon />
                        </button>
                      </>
                    )}
                  </li>
                )
              })}
            </ul>
          )}
        </div>
      )}
    </div>
  )
}
