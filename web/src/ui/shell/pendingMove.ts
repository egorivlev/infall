// M18 (team-move.md, Contract C): a move the desktop app holds for this origin that cannot happen here — the server
// has work already, or the person is not its Admin. Only the empty server's first screen can bring a Workspace in;
// anywhere else the pending move was silent and lingered. PendingMoveBar says why, and offers to cancel the move.
import { useEffect, useState } from 'react'
import { create } from 'zustand'
import { desktopMove } from '../bridge'

/** Dismissed (or cancelled) in this window: not shown again until the page is loaded anew. */
const useDismissed = create<{ dismissed: boolean }>(() => ({ dismissed: false }))

export function dismissPendingMove() {
  useDismissed.setState({ dismissed: true })
}

/** For tests. */
export function resetPendingMove() {
  useDismissed.setState({ dismissed: false })
}

export type PendingMove = { name: string; /** The file was handed to a page that never told the outcome. */ sent: boolean }

export function pendingMoveLine({ name, sent }: PendingMove, admin: boolean): string {
  if (sent) {
    const unknown = `It is not known whether ${name} from this computer arrived on this server.`
    return admin
      ? `${unknown} If you confirm that it is here, the copy on this computer becomes read-only.`
      : `${unknown} An Admin can check and confirm it.`
  }
  return admin
    ? `${name} from this computer was not brought in: a Workspace can only be moved onto an empty Team server.`
    : `${name} from this computer was not brought in: only an Admin of an empty Team server can bring it in.`
}

/** The pending move for this origin, while `active`; null when there is none or it was dismissed. */
export function usePendingMove(active: boolean): PendingMove | null {
  const [pending, setPending] = useState<PendingMove | null>(null)
  const dismissed = useDismissed((s) => s.dismissed)
  useEffect(() => {
    const bridge = active && !dismissed ? desktopMove() : null
    if (!bridge) return
    let stale = false
    bridge.handover().then(
      (h) => {
        if (stale) return
        setPending(h && typeof h.name === 'string' && h.name.trim() !== '' ? { name: h.name, sent: h.sent === true } : null)
      },
      () => {},
    )
    return () => {
      stale = true
      setPending(null) // what was held then may have been brought in since: ask again before saying anything
    }
  }, [active, dismissed])
  return active && !dismissed ? pending : null
}
