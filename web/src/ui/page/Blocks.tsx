import { Fragment, memo, useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react'
import type { KeyboardEvent, MouseEvent } from 'react'
import { newId, ops, orderBetween } from '../../lib'
import type { BlockVM } from '../../lib'
import { UNSENT_MESSAGE, lockedMessage, offerUnsent, useBoardActions } from '../board/useBoardActions'
import { AddSlot } from './AddSlot'
import { BlockTools } from './BlockTools'
import type { AddBlock, BlockHandlers, Draft, VisualResult } from './BlockTools'
import { DraftArea } from './DraftArea'
import type { DraftResult } from './DraftArea'
import { editLock } from './lock'
import { MarkdownView } from './MarkdownView'
import { PinFoot, PinHead } from './Pinned'
import { RunBlock } from './runs/RunBlock'
import { VisualBlock } from './visuals/VisualBlock'

/** The words of a draft, to offer for copying. */
const draftText = (d: Draft): string => [d.title, d.source, d.env, d.lang].filter(Boolean).join('\n\n')

type BlockProps = {
  block: BlockVM
  /** 0-based place in the Page. */
  index: number
  last: boolean
  editing: boolean
  canEdit: boolean
  handlers: BlockHandlers
  /** Words that could not be saved: the open editor starts with them. */
  draft?: Draft
}

/**
 * One text Block. One pinned from an AI Conversation (`block.ai`) reads differently — a marked frame
 * around the same Markdown — and is edited, moved and deleted like any other. Memoised: `block` keeps its identity until it changes and every other prop is a
 * primitive or stable, so typing in (or committing) one Block never re-renders the others.
 */
const Block = memo(function Block({ block, index, last, editing, canEdit, handlers, draft }: BlockProps) {
  const { id, text, ai } = block
  const hintId = useId()
  const viewRef = useRef<HTMLDivElement>(null)
  const refocus = useRef(false)
  const n = index + 1

  // After finishing from the keyboard, focus returns to the Block so the keyboard keeps working.
  useEffect(() => {
    if (editing || !refocus.current) return
    refocus.current = false
    viewRef.current?.focus({ preventScroll: true })
  }, [editing])

  if (editing) {
    const editor = (
      <>
        <DraftArea
          initial={text}
          draft={draft?.source}
          onAbandon={(source) => handlers.abandon(id, { source })}
          onWaiting={(is) => handlers.waiting(id, is)}
          label={`Block ${n}, Markdown`}
          confirm="mod-enter"
          className="qp-block__editor"
          describedBy={hintId}
          onFinish={(result) => {
            refocus.current = result.keyboard
            handlers.finish(id, result)
          }}
        />
        <p className="qp-block__hint" id={hintId}>
          Markdown · $math$ · ⌘Enter to finish · Esc to cancel
        </p>
      </>
    )
    return (
      <div className="qp-block is-editing" data-block={id} data-testid={`block-${id}`}>
        {ai ? (
          // Editing the text keeps the marking: the strip stays on while the editor is open.
          <div className="qp-pin qp-pin--editing">
            <PinHead ai={ai} />
            <div className="qp-pin__editor">{editor}</div>
          </div>
        ) : (
          editor
        )}
      </div>
    )
  }

  const onClick = (e: MouseEvent<HTMLDivElement>) => {
    if (e.target instanceof Element && e.target.closest('a')) return // following a link is not editing
    const selection = window.getSelection()
    if (selection && !selection.isCollapsed) return // selecting text to copy is not editing
    handlers.edit(id)
  }
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== 'Enter' || e.target !== e.currentTarget) return
    e.preventDefault()
    handlers.edit(id)
  }

  const body = text.trim() ? <MarkdownView text={text} /> : <p className="qp-block__blank">Empty block</p>

  if (ai) {
    return (
      <div className="qp-block" data-block={id} data-testid={`block-${id}`}>
        {canEdit && <BlockTools id={id} index={index} last={last} handlers={handlers} />}
        <div className="qp-pin" role="group" aria-label={`Block ${n}, AI-generated`}>
          <PinHead ai={ai} />
          {canEdit ? (
            <div
              ref={viewRef}
              className="qp-block__view qp-pin__body is-editable"
              role="group"
              tabIndex={0}
              aria-label={`Block ${n}, AI-generated. Press Enter to edit.`}
              onClick={onClick}
              onKeyDown={onKeyDown}
            >
              {body}
            </div>
          ) : (
            <div className="qp-block__view qp-pin__body">{body}</div>
          )}
          <PinFoot block={id} ai={ai} canReview={canEdit} />
        </div>
      </div>
    )
  }

  return (
    <div className="qp-block" data-block={id} data-testid={`block-${id}`}>
      {canEdit && <BlockTools id={id} index={index} last={last} handlers={handlers} />}
      {canEdit ? (
        <div
          ref={viewRef}
          className="qp-block__view is-editable"
          role="group"
          tabIndex={0}
          aria-label={`Block ${n}. Press Enter to edit.`}
          onClick={onClick}
          onKeyDown={onKeyDown}
        >
          {body}
        </div>
      ) : (
        <div className="qp-block__view">{body}</div>
      )}
    </div>
  )
})

const NONE: ReadonlySet<string> = new Set()
const NO_DRAFTS: ReadonlyMap<string, Draft> = new Map()

type Props = {
  cardId: string
  blocks: readonly BlockVM[]
  canEdit: boolean
  /** A Guest, or a moment in History: Runs show their code and captured output and nothing to press. Default: as `canEdit` is off. */
  readOnly?: boolean
  /** The open Branch, for Runs: an execution belongs to the Branch it was started on. */
  branchId?: string
  /** What to say of typed words when the Page turns read-only under an editor. */
  locked?: string
}

/** The Blocks of a Page, in order, with their editors. Holds the soft lock while any editor is open. */
export function Blocks({ cardId, blocks, canEdit, readOnly = !canEdit, branchId, locked = lockedMessage() }: Props) {
  const actions = useBoardActions()
  const rootRef = useRef<HTMLDivElement>(null)
  const endRef = useRef<HTMLButtonElement>(null)
  const [editing, setEditing] = useState<ReadonlySet<string>>(NONE)
  // Those of them that are empty and wait for the window to have the keyboard again (DraftArea).
  const [waiting, setWaiting] = useState<ReadonlySet<string>>(NONE)
  const [drafts, setDrafts] = useState(NO_DRAFTS)
  const latest = useRef({ blocks, cardId, canEdit, editing, locked })
  useLayoutEffect(() => {
    latest.current = { blocks, cardId, canEdit, editing, locked }
  })
  const mounted = useRef(true)
  useLayoutEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
    }
  }, [])

  // Editors whose Block is gone (removed elsewhere), or all of them once the Page turns
  // read-only, are forgotten — otherwise a Block brought back later would reopen by itself.
  const live = useMemo(() => new Set(blocks.map((b) => b.id)), [blocks])
  let open = editing
  if (editing.size > 0 && (!canEdit || [...editing].some((id) => !live.has(id)))) {
    open = canEdit ? new Set([...editing].filter((id) => live.has(id))) : NONE
    setEditing(open.size ? open : NONE)
  }

  // The soft lock: claimed when the first editor opens, released when the last one closes, and while all there is waits
  // empty in a window nobody types in: that may be for long, and there is nothing to lose…
  const active = [...open].some((id) => !waiting.has(id))
  useEffect(() => {
    if (!active) return
    editLock.claim(cardId)
    return () => editLock.releaseSoon()
  }, [active, cardId])
  // …and at once when the panel closes or turns to another Card.
  useEffect(() => () => editLock.releaseNow(), [cardId])

  // Moving a Block reorders the DOM, which can drop focus from the button that was pressed.
  const moved = useRef<{ id: string; by: -1 | 1 } | null>(null)
  // Blocks added here whose first editor is still open: what that editor sends joins the step that added the Block.
  // A later edit is a step of its own, so Undo takes back that edit, not the whole Block (and a Run's output with it).
  const fresh = useRef(new Set<string>())
  useLayoutEffect(() => {
    const m = moved.current
    if (!m) return
    moved.current = null
    const row = rootRef.current?.querySelector(`[data-block="${CSS.escape(m.id)}"]`)
    const same = row?.querySelector<HTMLButtonElement>(`[data-move="${m.by}"]:not(:disabled)`)
    const other = row?.querySelector<HTMLButtonElement>(`[data-move="${-m.by}"]:not(:disabled)`)
    ;(same ?? other)?.focus({ preventScroll: true })
  }, [blocks])

  const forget = useCallback((id: string) => {
    setDrafts((m) => {
      if (!m.has(id)) return m
      const next = new Map(m)
      next.delete(id)
      return next
    })
  }, [])

  const edit = useCallback(
    (id: string) => {
      forget(id)
      setEditing((s) => (s.has(id) ? s : new Set(s).add(id)))
    },
    [forget],
  )

  // What could not be saved, with the way back into its editor: unless the Block is gone, locked or being edited again.
  const typed = useCallback((id: string, draft: Draft) => {
    const card = latest.current.cardId
    return {
      field: `block:${id}`,
      text: draftText(draft),
      restore: () => {
        const now = latest.current
        if (!mounted.current || now.cardId !== card || !now.canEdit || now.editing.has(id) || !now.blocks.some((b) => b.id === id)) return false
        setDrafts((m) => new Map(m).set(id, draft))
        setEditing((s) => new Set(s).add(id))
        return true
      },
    }
  }, [])

  // An editor went away unfinished: the Page turned read-only under it, or the Block is gone.
  const abandon = useCallback((id: string, draft: Draft) => {
    const card = latest.current.cardId // still the editor's: the screen has not caught up yet
    offerUnsent(draftText(draft), () => {
      const now = latest.current
      if (now.cardId === card && !now.canEdit) {
        const block = now.blocks.find((b) => b.id === id)
        const differs =
          !block ||
          (draft.title !== undefined && draft.title.trim() !== block.title) ||
          (draft.source !== undefined && draft.source.trim() !== block.text.trim()) ||
          (draft.env !== undefined && draft.env.trim() !== (block.run?.env ?? '')) ||
          (draft.lang !== undefined && draft.lang.trim() !== (block.run?.lang ?? ''))
        return differs ? now.locked : null
      }
      return document.querySelector(`[data-block="${CSS.escape(id)}"]`) ? null : UNSENT_MESSAGE
    })
  }, [])

  const finish = useCallback(
    (id: string, result: DraftResult) => {
      setEditing((s) => {
        if (!s.has(id)) return s
        const next = new Set(s)
        next.delete(id)
        return next.size ? next : NONE
      })
      forget(id)
      const block = latest.current.blocks.find((b) => b.id === id)
      if (!block) return
      const before = block.text
      const text = result.text.trim()
      const focusEnd = () => {
        if (result.keyboard) queueMicrotask(() => endRef.current?.focus({ preventScroll: true }))
      }
      // A Block just added: what is typed into it, or its removal, joins the step that added it.
      const step = fresh.current.delete(id) ? { join: `new:${id}` } : {}
      if (before.trim() === '' && (!result.commit || text === '')) {
        // An empty Block left empty is removed again — quietly: there is nothing to bring back (and no step).
        void actions.submit([ops.remove(id)], step)
        focusEnd()
      } else if (!result.commit || !result.typed) {
        // Esc, or nothing typed: the text stays as it is, also when someone else changed it meanwhile.
      } else if (text === '') {
        // Everything was deleted from a Block that had text: that removes the Block, with Undo.
        actions.removeWithUndo([{ id, kind: 'Block' }])
        focusEnd()
      } else if (text !== before) {
        void actions.submit([ops.setBlockText(id, text)], step, typed(id, { source: result.text }))
      }
    },
    [actions, forget, typed],
  )

  const setWaits = useCallback((id: string, waits: boolean) => {
    setWaiting((s) => {
      if (s.has(id) === waits) return s
      const next = new Set(s)
      if (waits) next.add(id)
      else next.delete(id)
      return next
    })
  }, [])

  const move = useCallback(
    (id: string, by: -1 | 1) => {
      const list = latest.current.blocks
      const i = list.findIndex((b) => b.id === id)
      const target = list[i + by]
      if (i === -1 || !target) return
      // Up: between the Block two above and the one above. Down: between the one below and the next.
      const order = by === -1 ? orderBetween(list[i - 2]?.order, target.order) : orderBetween(target.order, list[i + 2]?.order)
      moved.current = { id, by }
      void actions.submit([ops.moveBlock(id, order)])
    },
    [actions],
  )

  const remove = useCallback(
    (id: string) => {
      actions.removeWithUndo([{ id, kind: 'Block' }])
      queueMicrotask(() => endRef.current?.focus({ preventScroll: true }))
    },
    [actions],
  )

  // The editor of a Visual or a Run ended: the title and the text that changed go out together, as one batch.
  const finishVisual = useCallback(
    (id: string, result: VisualResult) => {
      setEditing((s) => {
        if (!s.has(id)) return s
        const next = new Set(s)
        next.delete(id)
        return next.size ? next : NONE
      })
      forget(id)
      const joins = fresh.current.delete(id)
      if (!result.commit || !latest.current.blocks.some((b) => b.id === id)) return
      const batch = []
      if (result.title !== undefined) batch.push(ops.setBlockTitle(id, result.title))
      if (result.source !== undefined) batch.push(ops.setBlockText(id, result.source))
      // A Run's language and environment go in the same batch: one step of Undo with the rest of the edit.
      if (result.lang !== undefined) batch.push(ops.setRunLang(id, result.lang))
      if (result.env !== undefined) batch.push(ops.setRunEnv(id, result.env))
      const { title, source, lang, env } = result
      void actions.submit(batch, joins ? { join: `new:${id}` } : {}, typed(id, { title, source, lang, env }))
    },
    [actions, forget, typed],
  )

  const addAt = useCallback<AddBlock>(
    (index, start) => {
      const { blocks: list, cardId: card } = latest.current
      const id = newId()
      const order = orderBetween(list[index - 1]?.order, list[index]?.order)
      // The Board applies it locally at once, so the new Block is there when the editor opens.
      const op = !start
        ? ops.addBlock({ id, card, text: '', order })
        : 'run' in start
          ? ops.addBlock({ id, card, type: 'run', title: start.title, text: start.source, order })
          : ops.addBlock({ id, card, type: 'visual', title: start.title, text: start.source, order })
      void actions.submit([op], { key: `new:${id}` })
      fresh.current.add(id)
      setEditing((s) => new Set(s).add(id))
    },
    [actions],
  )

  const handlers = useMemo<BlockHandlers>(
    () => ({ edit, finish, finishVisual, abandon, waiting: setWaits, move, remove }),
    [edit, finish, finishVisual, abandon, setWaits, move, remove],
  )

  if (blocks.length === 0) {
    return (
      <div className="qp-blocks qp-blocks--empty" ref={rootRef}>
        <p className="qp-blocks__none">This Page is empty.</p>
        {canEdit && <AddSlot index={0} label="Add block" variant="first" onAdd={addAt} />}
      </div>
    )
  }

  return (
    <div className="qp-blocks" ref={rootRef}>
      {blocks.map((b, i) => (
        <Fragment key={b.id}>
          {canEdit && (
            <AddSlot index={i} label={i === 0 ? 'Add block at the start' : `Add block before block ${i + 1}`} onAdd={addAt} />
          )}
          {b.type === 'visual' ? (
            <VisualBlock block={b} index={i} last={i === blocks.length - 1} editing={open.has(b.id)} canEdit={canEdit} handlers={handlers} draft={drafts.get(b.id)} />
          ) : b.type === 'run' ? (
            <RunBlock
              block={b}
              index={i}
              last={i === blocks.length - 1}
              editing={open.has(b.id)}
              canEdit={canEdit}
              readOnly={readOnly}
              branchId={branchId}
              handlers={handlers}
              draft={drafts.get(b.id)}
            />
          ) : (
            <Block block={b} index={i} last={i === blocks.length - 1} editing={open.has(b.id)} canEdit={canEdit} handlers={handlers} draft={drafts.get(b.id)} />
          )}
        </Fragment>
      ))}
      {canEdit && <AddSlot ref={endRef} index={blocks.length} label="Add block at the end" variant="end" onAdd={addAt} />}
    </div>
  )
}
