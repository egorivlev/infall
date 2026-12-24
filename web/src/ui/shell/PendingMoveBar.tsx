// The bar for a pending move this server cannot take (pendingMove.ts): why, and Cancel the move. When the file was
// sent and nobody knows whether it arrived, an Admin can also say that it is here.
import { useState } from 'react'
import { workspace } from '../../lib'
import { desktopMove } from '../bridge'
import { dismissPendingMove, pendingMoveLine } from './pendingMove'
import type { PendingMove } from './pendingMove'

export function PendingMoveBar({ move, admin }: { move: PendingMove; admin: boolean }) {
  const [refusal, setRefusal] = useState('')
  const cancel = () => {
    dismissPendingMove()
    // `cancel` drops the pending move and its file (the Local Workspace stays as it was); an older app ignores it and
    // keeps the move, which is harmless: the bar stays away for this window either way.
    void desktopMove()
      ?.done({ ok: false, cancel: true })
      .catch(() => {})
  }
  // The server is asked first: what this window read when it opened may be old, and an empty server holds nothing.
  // The bar goes only once the app has taken the answer: a confirmation that was lost must not look as if it held.
  const confirm = async () => {
    setRefusal('')
    try {
      if ((await workspace.checkImport()) === null) return setRefusal('This server is still empty, so it did not arrive.')
    } catch {
      return setRefusal('The server could not be asked. Try again.')
    }
    try {
      await desktopMove()?.done({ ok: true })
      dismissPendingMove()
    } catch (e) {
      const sentence = e instanceof Error ? e.message : typeof e === 'string' ? e : ''
      setRefusal(sentence.trim() || 'The desktop app could not record that. Try again.')
    }
  }
  return (
    <div className="q-notice-line q-notice-line--bar q-moved" role="region" aria-label="Move from this computer" data-testid="pending-move-bar">
      <p className="q-notice-line__text q-moved__text">
        <span className="q-moved__line">{pendingMoveLine(move, admin)}</span>
        {refusal && (
          <span className="q-moved__refusal" role="alert">
            {' '}
            {refusal}
          </span>
        )}
      </p>
      {move.sent && admin && (
        <button type="button" className="q-btn q-btn--sm q-btn--soft" onClick={() => void confirm()}>
          Confirm it is here
        </button>
      )}
      <button type="button" className="q-btn q-btn--sm q-btn--soft" onClick={cancel}>
        Cancel the move
      </button>
    </div>
  )
}
