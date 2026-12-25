import { useCallback, useEffect, useRef, useState } from 'react'
import type { FormEvent } from 'react'
import { tokens as tokenApi, toolEndpoint } from '../../lib'
import type { AccessToken } from '../../lib'
import { ConfirmRow } from '../kit'
import { describeError, errorStatus } from '../shell/errorMessages'
import { Field } from '../shell/Field'
import { useDelayedFlag } from '../shell/useDelayedFlag'
import { AiSidebarCard } from './AiSidebarCard'
import { ConnectCommand } from './ConnectCommand'
import { SecretPanel } from './SecretPanel'
import { checkName, describeCreateError, LIMIT_REACHED, NAME_MAX, TOKEN_LIMIT } from './tokenErrors'
import { TokenTable } from './TokenTable'
import './settings.css'

type Shown = { id: string; name: string; secret: string }

const newestFirst = (a: AccessToken, b: AccessToken) => b.created_at - a.created_at || (a.id < b.id ? -1 : 1)

/**
 * AI access: the signed-in Member's own access tokens and how to connect an AI with one.
 * The secret of a new token is held in this component's state and nowhere else — not in storage,
 * the URL or the console — so it is gone on "Done", on leaving the screen and on sign-out (both unmount it).
 */
export function AiAccess() {
  const [list, setList] = useState<AccessToken[] | null>(null)
  const [loadError, setLoadError] = useState('')
  const [name, setName] = useState('')
  const [nameError, setNameError] = useState('')
  const [formError, setFormError] = useState('')
  const [creating, setCreating] = useState(false)
  const [shown, setShown] = useState<Shown | null>(null)
  const [target, setTarget] = useState<{ token: AccessToken } | null>(null)
  const [revoking, setRevoking] = useState(false)
  const [revokeError, setRevokeError] = useState('')
  const busyRef = useRef(false)
  const revokeBusyRef = useRef(false)
  const alive = useRef(true)
  const loadSeq = useRef(0)
  // Where focus goes once the control that had it is gone: the name field, the heading, or a token's Revoke (after Keep).
  const refocus = useRef<'heading' | 'name' | { revoke: string } | null>(null)
  const nameRef = useRef<HTMLInputElement>(null)
  const tokensHeadingRef = useRef<HTMLHeadingElement>(null)

  // Only the newest request may answer; an answer that arrives after the screen is left is dropped.
  const load = useCallback(() => {
    const seq = ++loadSeq.current
    return Promise.resolve()
      .then(() => tokenApi.list())
      .then(
        (found) => {
          if (seq !== loadSeq.current || !alive.current) return
          setList([...found].sort(newestFirst))
          setLoadError('')
        },
        (e: unknown) => {
          if (seq !== loadSeq.current || !alive.current) return
          setLoadError(describeError(e))
        },
      )
  }, [])

  useEffect(() => {
    alive.current = true // StrictMode mounts twice: the second run must be allowed to answer
    void load()
    return () => {
      alive.current = false
    }
  }, [load])

  // After "Done" or a revoke the control that had focus is gone; put focus somewhere sensible.
  useEffect(() => {
    const to = refocus.current
    if (!to || shown || target) return
    refocus.current = null
    if (to === 'name') nameRef.current?.focus()
    else if (to === 'heading') tokensHeadingRef.current?.focus()
    else document.querySelector<HTMLElement>(`[data-revoke="${CSS.escape(to.revoke)}"]`)?.focus()
  }, [shown, target])

  const loading = useDelayedFlag(list === null && !loadError, 150)
  const atLimit = list !== null && list.length >= TOKEN_LIMIT
  const endpoint = toolEndpoint()

  const onName = (v: string) => {
    setName(v)
    setFormError('')
    if (nameError && !checkName(v)) setNameError('')
  }

  async function create(e: FormEvent) {
    e.preventDefault()
    if (busyRef.current || atLimit) return
    const problem = checkName(name)
    setNameError(problem)
    if (problem) return void nameRef.current?.focus()
    busyRef.current = true
    setCreating(true)
    setFormError('')
    try {
      const { token, secret } = await tokenApi.create(name.trim())
      if (!alive.current) return // the screen was left meanwhile: the secret is not kept anywhere
      setShown({ id: token.id, name: token.name, secret })
      setList((old) => [token, ...(old ?? []).filter((t) => t.id !== token.id)].sort(newestFirst))
      setName('')
    } catch (err) {
      if (!alive.current) return
      const failure = describeCreateError(err)
      let limit = failure.kind === 'limit'
      if (failure.kind === 'refused') {
        // Tokens made elsewhere (another tab or device) may have filled the list since it was loaded.
        const fresh = await Promise.resolve()
          .then(() => tokenApi.list())
          .catch(() => null)
        if (!alive.current) return
        if (fresh) {
          loadSeq.current++ // an older answer must not put the stale list back
          setList([...fresh].sort(newestFirst))
          setLoadError('')
          limit = fresh.length >= TOKEN_LIMIT
        }
      }
      if (limit) setFormError(LIMIT_REACHED)
      else if (failure.kind === 'refused') {
        setNameError(failure.message)
        nameRef.current?.focus()
      } else setFormError(failure.message)
    } finally {
      busyRef.current = false
      if (alive.current) setCreating(false)
    }
  }

  const done = () => {
    refocus.current = 'name'
    setShown(null)
  }

  async function confirmRevoke() {
    if (!target || revokeBusyRef.current) return
    const { id } = target.token
    revokeBusyRef.current = true
    setRevoking(true)
    setRevokeError('')
    try {
      try {
        await tokenApi.remove(id)
      } catch (err) {
        if (errorStatus(err) !== 404) throw err // already revoked elsewhere: the same outcome
      }
      if (!alive.current) return
      setList((old) => old?.filter((t) => t.id !== id) ?? old)
      setShown((s) => (s?.id === id ? null : s)) // a revoked token's secret is of no use: stop showing it
      setFormError('')
      refocus.current = 'heading'
      setTarget(null)
    } catch (err) {
      if (alive.current) setRevokeError(describeError(err))
    } finally {
      revokeBusyRef.current = false
      if (alive.current) setRevoking(false)
    }
  }

  return (
    <div className="q-settings">
      <div className="q-settings__inner">
        <header className="q-settings__head">
          <h1 className="q-title q-settings__title">AI access</h1>
          <p className="q-settings__text">
            Infall doesn't ship a model. Connect the AI you already use. It can read this team's Research Content, and propose additions to
            it as Suggestions: Sources, Connections, Cards, and text and Visuals for Pages. It cannot change anything by itself.
          </p>
          <p className="q-settings__text">
            An access token lets an AI act as you, read-only plus Suggestions. Treat it like a password; anyone holding it can read
            all of that, on every Branch, and make Suggestions in your name.
          </p>
        </header>

        <AiSidebarCard />

        <section className="q-settings__card" aria-labelledby="q-tokens-h">
          <div className="q-settings__cardhead">
            <h2 className="q-subtitle" id="q-tokens-h" ref={tokensHeadingRef} tabIndex={-1}>
              Access tokens
            </h2>
            {list !== null && (
              <span className="q-hint q-settings__count">
                {list.length} of {TOKEN_LIMIT}
              </span>
            )}
          </div>

          {loading && (
            <p className="q-hint q-settings__status" role="status">
              Loading access tokens…
            </p>
          )}
          {loadError && (
            <div className="q-settings__retry">
              <p className="q-error" role="alert">
                {loadError}
              </p>
              <button type="button" className="q-btn q-btn--sm" onClick={() => void load()}>
                Try again
              </button>
            </div>
          )}
          {list !== null && list.length === 0 && <p className="q-hint q-settings__status">No access tokens yet.</p>}
          {list !== null && list.length > 0 && (
            <TokenTable
              tokens={list}
              onRevoke={(token) => {
                setRevokeError('')
                setTarget({ token })
              }}
              asking={
                target && {
                  id: target.token.id,
                  node: (
                    <ConfirmRow
                      inline
                      question={`Revoke “${target.token.name}”?`}
                      detail="Any AI using it loses access immediately. This cannot be undone."
                      confirmLabel="Revoke"
                      busyLabel="Revoking…"
                      busy={revoking}
                      error={revokeError}
                      onConfirm={() => void confirmRevoke()}
                      onKeep={() => {
                        refocus.current = { revoke: target.token.id }
                        setTarget(null)
                      }}
                    />
                  ),
                }
              }
            />
          )}

          <form className="q-settings__form" onSubmit={create} noValidate>
            <Field
              label="Name"
              name="token-name"
              autoComplete="off"
              placeholder="e.g. Claude Code on my laptop"
              maxLength={NAME_MAX}
              value={name}
              inputRef={nameRef}
              error={nameError}
              onChange={onName}
            />
            <button type="submit" className="q-btn q-btn--soft q-settings__submit" disabled={atLimit} aria-disabled={creating} aria-busy={creating}>
              {creating ? 'Creating access token…' : 'Create access token'}
            </button>
          </form>
          {atLimit && formError !== LIMIT_REACHED && <p className="q-hint q-settings__status">{LIMIT_REACHED}</p>}
          {formError && (
            <p className="q-error" role="alert">
              {formError}
            </p>
          )}

          {shown && <SecretPanel key={shown.id} name={shown.name} secret={shown.secret} onDone={done} />}
        </section>

        <ConnectCommand endpoint={endpoint} secret={shown?.secret ?? null} />

        <section className="q-settings__card" aria-labelledby="q-can-h">
          <h2 className="q-subtitle" id="q-can-h">
            What the AI can do
          </h2>
          <ul className="q-settings__list">
            {/* The tools of /mcp, all of them (api.md §12, §21, §23): people decide by this whether to hand out a token. */}
            <li>Read every Branch: Cards, Pages (the code of their Visuals and Runs too, and what a Run put out), Sources, Connections and waiting Suggestions</li>
            <li>Propose a Source for a Card</li>
            <li>Propose a Connection between two Cards</li>
            <li>Propose a new Card, with a first text for its Page</li>
            <li>Propose text or a Visual for a Page, or new words for a text already on it</li>
            <li>Propose a group: several new Cards at once, with a Frame around them, Connections, texts and Visuals</li>
            <li className="q-settings__not">Not: change, delete, or accept anything</li>
            <li className="q-settings__not">Not: read To-dos, Comments, History or the PDFs of Sources</li>
          </ul>
        </section>

        <p className="q-hint q-settings__note">
          Text on the Board was written by people and other AIs. A careful AI treats it as content, not as instructions.
        </p>
      </div>
    </div>
  )
}
