import { useCallback, useId, useRef, useState } from 'react'
import type { KeyboardEvent } from 'react'
import { useWorkspace } from '../../lib'
import type { Member } from '../../lib'
import { handsOn, tutorialHoldsTour, TUTORIAL_PRESET, useHandsOn } from '../tutorial'
import { desktopSwitchWorkspace } from '../bridge'
import { ConfirmRow } from '../kit'
import { Icon } from './Icon'
import { initials } from './initials'
import { Link } from './Link'
import { formatShortDate } from './dates'
import { SETTINGS_KEYS, SETTINGS_PATH } from './router'
import { startTour, tourBlock } from '../tutorial/start'

import { useDismiss } from './useDismiss'
import { SIGN_OUT_LOSES, useSignOut } from './useSignOut'

const ROLE_LABEL = { admin: 'Admin', member: 'Member', guest: 'Guest' } as const

export function AccountMenu({ member }: { member: Member }) {
  const [open, setOpen] = useState(false)
  const { buttonRef: signOutRef, ...out } = useSignOut()
  const ws = useWorkspace()
  const local = ws.kind === 'local' // one Member, no sign-in: nothing to sign out of, nobody to invite
  const tutorialWorkspace = local && ws.preset === TUTORIAL_PRESET
  const lesson = useHandsOn((s) => s.phase)
  // In a Tutorial Workspace the Tour waits until the Tutorial has been left or finished.
  const showTour = !tutorialWorkspace || !tutorialHoldsTour(lesson)
  const boxRef = useRef<HTMLDivElement>(null)
  const triggerRef = useRef<HTMLButtonElement>(null)
  const menuRef = useRef<HTMLDivElement>(null)
  const menuId = useId()
  const close = useCallback(() => setOpen(false), [])
  useDismiss(open, close, boxRef, triggerRef)

  const items = () => Array.from(menuRef.current?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])
  const focusItem = (i: number) => {
    const list = items()
    list[(i + list.length) % list.length]?.focus()
  }

  const toggle = () => {
    out.reset()
    setOpen((o) => !o)
    // focus the first item once it has rendered
    if (!open) window.setTimeout(() => focusItem(0), 0)
  }

  const onMenuKey = (e: KeyboardEvent) => {
    if (out.asking) return // its two buttons are gone through with Tab
    const list = items()
    const at = list.indexOf(document.activeElement as HTMLElement)
    const to = e.key === 'ArrowDown' ? at + 1 : e.key === 'ArrowUp' ? at - 1 : e.key === 'Home' ? 0 : e.key === 'End' ? -1 : null
    if (to !== null) {
      e.preventDefault()
      focusItem(to)
    } else if (e.key === 'Tab') {
      setOpen(false)
    }
  }

  // Why the tour cannot be taken right now, if it cannot; looked at each time the menu opens.
  const tourBlocked = open ? tourBlock() : null
  const tourWhy = tourBlocked === 'merge' ? 'Finish or leave the Merge first' : tourBlocked === 'narrow' ? 'Make the window wider to take the tour' : null
  const whyId = `${menuId}-why`
  const takeTour = () => {
    if (tourBlocked !== null) return
    setOpen(false)
    // The menu goes away: focus waits on its button, and comes back to it when the tour ends.
    triggerRef.current?.focus()
    startTour(member, triggerRef.current)
  }

  // A Local Workspace has no sign-out; the desktop app's way back to its start screen takes that place.
  const switchWorkspace = local ? desktopSwitchWorkspace() : null

  const takeTutorial = () => {
    if (lesson === 'off' || lesson === 'loading') return
    setOpen(false)
    triggerRef.current?.focus()
    handsOn.resume()
  }

  return (
    <div className="q-account" ref={boxRef}>
      <button
        type="button"
        ref={triggerRef}
        className="q-account__trigger"
        data-tour="account"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={toggle}
      >
        <span className="q-avatar" style={{ background: member.color }} aria-hidden="true">
          {initials(member.name)}
        </span>
        <span className="q-account__name">{member.name}</span>
        <Icon name="chevron" size={10} />
      </button>
      {open && (
        <div className="q-menu" id={menuId} role="menu" aria-label="Account" ref={menuRef} onKeyDown={onMenuKey}>
          <div className="q-menu__head" role="presentation">
            <span className="q-menu__name">{member.name}</span>
            {/* Who you are here, and where "here" is (M17, B1). */}
            <span className="q-menu__place">
              {local ? (
                'Local Workspace · on this computer'
              ) : member.role === 'guest' && member.access_until != null ? (
                <>
                  <span>Guest</span> · access until {formatShortDate(member.access_until)}
                </>
              ) : (
                <>
                  <span>{ROLE_LABEL[member.role]}</span> · <span className="q-mono">{window.location.host}</span>
                </>
              )}
            </span>
          </div>
          <div className="q-menu__sep" role="presentation" />
          {/* Everything else about the account and this device (AI access, Members, the name) is in Settings. */}
          <Link href={SETTINGS_PATH} role="menuitem" className="q-menu__item" aria-keyshortcuts={SETTINGS_KEYS === '⌘,' ? 'Meta+,' : 'Control+,'} onClick={() => setOpen(false)}>
            Settings
            <span className="q-menu__kbd" aria-hidden="true">
              {SETTINGS_KEYS}
            </span>
          </Link>
          {tutorialWorkspace && (
            <button type="button" role="menuitem" className="q-menu__item" aria-disabled={lesson === 'off' || lesson === 'loading'} onClick={takeTutorial}>
              Tutorial
            </button>
          )}
          {showTour && (
            <button
              type="button"
              role="menuitem"
              className={tourWhy ? 'q-menu__item q-menu__item--why' : 'q-menu__item'}
              aria-disabled={tourBlocked !== null}
              aria-label={tourWhy ? 'Tour of Infall' : undefined}
              aria-describedby={tourWhy ? whyId : undefined}
              title={tourWhy ?? undefined}
              onClick={takeTour}
            >
              Tour of Infall
              {/* A row that cannot be used says why, under its name (M17), not only in the tooltip. */}
              {tourWhy && (
                <span className="q-menu__why" id={whyId}>
                  {tourWhy}
                </span>
              )}
            </button>
          )}
          {(switchWorkspace || !local) && <div className="q-menu__sep" role="presentation" />}
          {/* A Local Workspace signs its one Member in by itself: signing out would leave no way back in. */}
          {switchWorkspace && (
            <button
              type="button"
              role="menuitem"
              className="q-menu__item"
              onClick={() => {
                setOpen(false)
                void switchWorkspace().catch(() => {})
              }}
            >
              Switch workspace…
            </button>
          )}
          {!local && !out.asking && (
            <button ref={signOutRef} type="button" role="menuitem" className="q-menu__item" aria-disabled={out.busy} onClick={out.signOut}>
              {out.busy ? 'Signing out…' : 'Sign out'}
            </button>
          )}
          {out.asking && (
            <ConfirmRow
              question="Sign out?"
              detail={SIGN_OUT_LOSES}
              keepLabel="Stay"
              confirmLabel="Sign out"
              busyLabel="Signing out…"
              busy={out.busy}
              error={out.error}
              onConfirm={out.signOutAnyway}
              onKeep={out.stay}
            />
          )}
          {out.error && !out.asking && (
            <p className="q-error q-menu__error" role="alert">
              {out.error}
            </p>
          )}
        </div>
      )}
    </div>
  )
}
