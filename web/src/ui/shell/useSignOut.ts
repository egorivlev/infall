import { useLayoutEffect, useRef, useState } from 'react'
import { session } from '../../lib'
import { leave } from '../unsent'
import { describeError } from './errorMessages'
import { clearSigningOut, noteSigningOut } from './sessionEnd'

/** Under "Sign out?": nothing typed is kept after it (ui/DESIGN.md, "Leaving the page"). */
export const SIGN_OUT_LOSES = 'Something you typed is not saved and will be lost.'

/**
 * "Sign out", in the account menu and in Settings. What leaving an editor saves is saved first; it asks when something
 * typed would still be lost, as the browser does before the page goes. `buttonRef` is for the button, which has the
 * keyboard again after "Stay".
 */
export function useSignOut() {
  const [asking, setAsking] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const buttonRef = useRef<HTMLButtonElement>(null)
  const stayed = useRef(false)
  useLayoutEffect(() => {
    if (asking || !stayed.current) return
    stayed.current = false
    buttonRef.current?.focus()
  }, [asking])

  const run = async (sure: boolean) => {
    if (busy) return
    setBusy(true)
    setError('')
    try {
      if (!sure && (await leave()).lost) return setAsking(true)
      noteSigningOut() // so the login screen does not tell a Guest their access ended, and nothing typed is kept
      await session.logout()
    } catch (e) {
      clearSigningOut()
      setError(describeError(e))
    } finally {
      setBusy(false)
    }
  }
  return {
    buttonRef,
    asking,
    busy,
    error,
    signOut: () => void run(false),
    signOutAnyway: () => void run(true),
    stay: () => {
      stayed.current = true
      setAsking(false)
    },
    /** The menu opens anew. */
    reset: () => {
      setAsking(false)
      setError('')
    },
  }
}
