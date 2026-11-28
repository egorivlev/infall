import { memo } from 'react'
import { splitTitleMath } from './markdown'
import type { TitlePart } from './markdown'
import { Tex } from './Tex'
import { UNTITLED } from './cardTitle'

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
 * KaTeX work. An empty title (or one of only spaces) reads "Untitled". Callers hand over the Card's title and
 * nothing else. Places that need plain text (tooltips, aria-labels, the document title, search, exports) use
 * `cardTitleText` or the raw title; the field being edited shows the raw title.
 */
export const TitleText = memo(function TitleText({ title }: { title: string }) {
  const shown = title.trim()
  if (shown === '') return <>{UNTITLED}</>
  const list = parts(shown)
  if (list === null) return <>{shown}</>
  return (
    <>
      {list.map((p, n) => (typeof p === 'string' ? p : <Tex key={n} tex={p.tex} />))}
    </>
  )
})
