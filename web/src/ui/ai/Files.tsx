import { useRef } from 'react'
import type { ChangeEvent } from 'react'
import { ai, useAiFiles } from '../../lib'
import { formatSize } from '../shell/moved'
import { CrossIcon } from './icons'
import { addPicked, attempt } from './fileActions'
import { EARLIER_LINE, FILES_LINE, FOLDER_HELP } from './words'

/** The files and folder of this Conversation as chips, the line that says what Claude can read, and the buttons. */
export function Files({ busy }: { busy: boolean }) {
  const { items, folder, earlier } = useAiFiles()
  const input = useRef<HTMLInputElement>(null)
  const open = items.length > 0 || folder !== null
  const onPick = (e: ChangeEvent<HTMLInputElement>) => {
    addPicked(e.target.files)
    e.target.value = '' // the same file can be picked again
  }
  return (
    <>
      {(open || earlier) && (
        <div className="qa-files" role="group" aria-label="Files Claude can read">
          {open && <ul className="qa-files__chips">
            {items.map((f) => (
              <li key={f.id} className="qa-chip qa-chip--file">
                <span className="qa-chip__name">{f.name}</span>
                <span className="qa-chip__kind">{formatSize(f.size)}</span>
                <button
                  type="button"
                  className="qa-chip__x"
                  aria-label={`Take away the file ${f.name}`}
                  title="Take this file away"
                  disabled={busy}
                  onClick={() => attempt(Promise.resolve().then(() => ai.files.remove(f.id)))}
                >
                  <CrossIcon />
                </button>
              </li>
            ))}
            {folder !== null && (
              <li className="qa-chip qa-chip--file">
                <span className="qa-chip__kind">Folder:</span>
                <span className="qa-chip__name">{folder}</span>
                <button
                  type="button"
                  className="qa-chip__x"
                  aria-label="Close folder"
                  title="Close folder"
                  disabled={busy}
                  onClick={() => attempt(Promise.resolve().then(() => ai.files.closeFolder()))}
                >
                  <CrossIcon />
                </button>
              </li>
            )}
          </ul>}
          <p className="qa-files__line">{open ? FILES_LINE : EARLIER_LINE}</p>
          {folder !== null && <p className="qa-files__help">{FOLDER_HELP}</p>}
        </div>
      )}
      <div className="qa-files__actions">
        <input ref={input} type="file" multiple hidden tabIndex={-1} aria-hidden="true" data-testid="ai-file-input" onChange={onPick} />
        <button type="button" className="q-btn q-btn--sm q-btn--quiet" disabled={busy} onClick={() => input.current?.click()}>
          Add files…
        </button>
        <button
          type="button"
          className="q-btn q-btn--sm q-btn--quiet"
          disabled={busy}
          onClick={() => attempt(Promise.resolve().then(() => ai.files.openFolder()))}
        >
          Open folder…
        </button>
      </div>
    </>
  )
}
