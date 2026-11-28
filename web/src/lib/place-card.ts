// Where a new Card goes when a Suggestion is accepted (api.md §21, "Accepting"): next to the Card it relates to; else
// inside the Frame it asked for, if that is still live; else beside the existing Cards. In each case on the nearest
// spot that overlaps no live Card, when there is one near. Pure, in Board units.
import { CARD_H, CARD_W } from './types'

type Rect = { x: number; y: number; w: number; h: number }

/** Room kept free between a new Card and what lies next to it. */
export const NEW_CARD_GAP = 32
/** The distance of a new Card from the existing ones when it has no Card to be next to. */
const BESIDE = 96
/** How many steps out from the first choice are tried, each way. */
const REACH = 6

export type PlaceNewCard = {
  cards: readonly (Rect & { id: string })[]
  frames: readonly (Rect & { id: string })[]
  /** The live Card it is joined to. */
  relatedTo?: string
  /** The Frame it asked for. */
  frame?: string
}

const clear = (a: Rect, b: Rect, gap: number) => a.x < b.x + b.w + gap && b.x < a.x + a.w + gap && a.y < b.y + b.h + gap && b.y < a.y + a.h + gap

// The nearest free spot to `first`, on a grid of whole Card steps; the right side of `first` before the left on a tie.
function nearest(first: { x: number; y: number }, free: (r: Rect) => boolean, allowed: (r: Rect) => boolean): { x: number; y: number } {
  const sx = CARD_W + NEW_CARD_GAP
  const sy = CARD_H + NEW_CARD_GAP
  const candidates: { x: number; y: number; d: number; n: number }[] = []
  let n = 0
  for (let i = 0; i <= REACH * 2; i++) {
    for (let j = -REACH; j <= REACH; j++) {
      // i walks right first, then left: the right side of the first choice is tried before the rest.
      const di = i % 2 === 0 ? i / 2 : -(i + 1) / 2
      candidates.push({ x: first.x + di * sx, y: first.y + j * sy, d: (di * sx) ** 2 + (j * sy) ** 2, n: n++ })
    }
  }
  candidates.sort((a, b) => a.d - b.d || a.n - b.n)
  for (const c of candidates) {
    const r = { x: c.x, y: c.y, w: CARD_W, h: CARD_H }
    if (allowed(r) && free(r)) return { x: c.x, y: c.y }
  }
  return first
}

export function placeNewCard({ cards, frames, relatedTo, frame }: PlaceNewCard): { x: number; y: number } {
  const size = { w: CARD_W, h: CARD_H }
  const free = (r: Rect) => !cards.some((c) => clear(r, c, NEW_CARD_GAP / 2))
  const c = relatedTo === undefined ? undefined : cards.find((x) => x.id === relatedTo)
  if (c) {
    return nearest({ x: c.x + c.w + NEW_CARD_GAP, y: c.y }, free, () => true)
  }

  const home = frame === undefined ? undefined : frames.find((f) => f.id === frame)
  if (home) {
    const pad = NEW_CARD_GAP
    const inner = { x: home.x + pad, y: home.y + pad, w: Math.max(home.w - 2 * pad, 0), h: Math.max(home.h - 2 * pad, 0) }
    const first = { x: inner.x, y: inner.y }
    // Scan the Frame on a grid from its top left; with no room left, the top left anyway (still inside).
    const sx = (CARD_W + NEW_CARD_GAP) / 2
    const sy = (CARD_H + NEW_CARD_GAP) / 2
    for (let y = inner.y; y + size.h <= inner.y + inner.h; y += sy) {
      for (let x = inner.x; x + size.w <= inner.x + inner.w; x += sx) {
        const r = { x, y, ...size }
        if (free(r)) return { x, y }
      }
    }
    return first
  }

  // Beside the existing Cards: right of all of them, level with the topmost; kept out of every Frame.
  const outsideFrames = (r: Rect) => !frames.some((f) => clear(r, f, NEW_CARD_GAP / 2))
  if (cards.length === 0) return nearest({ x: 0, y: 0 }, free, outsideFrames)
  const first = { x: Math.max(...cards.map((c) => c.x + c.w)) + BESIDE, y: Math.min(...cards.map((c) => c.y)) }
  return nearest(first, free, outsideFrames)
}

