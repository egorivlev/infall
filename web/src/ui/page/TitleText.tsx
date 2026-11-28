import { memo } from 'react'
import { splitTitleMath } from './markdown'
import type { TitlePart } from './markdown'
import { Tex } from './Tex'

const CACHE_MAX = 500
const parsed = new Map<string, TitlePart[] | null>()

/** One parse per title string; the Board shows the same titles on every frame. */
function parts(title: string): TitlePart[] | null {
  if (!title.includes('$')) return null
  let found = parsed.get(title)
  if (found === undefined) {
    found = splitTitleMath(title)
    if (parsed.size >= CACHE_MAX) parsed.delete(parsed.keys().next().value as string)
    parsed.set(title, found)
  }
  return found
}

/**
 * A Card's title as visible text. The title is stored as plain text; inline `$…$` in it is drawn as a
 * formula, by the rule of a Page's text block. A title without `$` is returned as it is, with no
 * KaTeX work. Places that need plain text (tooltips, aria-labels, the document title, search,
 * exports) keep using the raw title; the field being edited shows the raw title too.
 */
export const TitleText = memo(function TitleText({ title }: { title: string }) {
  const list = parts(title)
  if (list === null) return <>{title}</>
  return (
    <>
      {list.map((p, n) => (typeof p === 'string' ? p : <Tex key={n} tex={p.tex} />))}
    </>
  )
})
