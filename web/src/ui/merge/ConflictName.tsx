// What a Merge Conflict is called, as visible text. A Card's title in it is drawn with its formulas; the name of
// a Page, an Attachment or a Connection is a sentence built in `lib/merge-view.ts` and stays as it is.
import type { ConflictVM } from '../../lib'
import { TitleText } from '../page/TitleText'

const entity = (c: ConflictVM) => (c.entityKind === 'Card' ? <TitleText title={c.entityTitle} /> : c.entityTitle)

/** "Card: Threshold ≈ 1%" */
export function ConflictTitle({ conflict: c }: { conflict: ConflictVM }) {
  return (
    <>
      {c.entityKind}: {entity(c)}
    </>
  )
}

/** The side list's shorter name: "Threshold ≈ 1% · Title"; just the title when a whole Card is in question. */
export function ConflictShort({ conflict: c }: { conflict: ConflictVM }) {
  if (c.field === null || c.field === '') return <>{entity(c)}</>
  return (
    <>
      {entity(c)} · {c.field.charAt(0).toUpperCase()}
      {c.field.slice(1)}
    </>
  )
}
