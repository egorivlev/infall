// Where a new Card goes when a Suggestion is accepted (api.md §21, "Accepting"): next to the Card it relates to; else
// inside the Frame it asked for, if that is still live; else beside the existing Cards. In each case on the nearest
// spot that overlaps no live Card, when there is one near. Pure, in Board units.
import type { FrameVM } from './types'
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

export type PlaceGroup = {
  /** The live Cards. */
  cards: readonly Rect[]
  frames: readonly FrameVM[]
  /** How many Cards are placed. */
  count: number
  /** The existing Frame they go in; one that is not live is the same as none. */
  frame?: string
  /** Create a Frame around them. */
  newFrame: boolean
}

/**
 * Where the checked Cards of a group go (api.md §23, "Accepting"), in a grid of `ceil(sqrt(count))` columns with the size
 * and room of a new Card. `frame` is the Frame to create (a place beside every live Card and Frame, overlapping none),
 * or the existing one with `grow` its new size when its free room is short: grown to the right and downward only, never
 * smaller, never moved. With neither, the grid lies beside the live Cards and Frames. `at[i]` is the place of the i-th Card.
 */
export function placeGroup({ cards, frames, count, frame, newFrame }: PlaceGroup): {
  frame?: { x: number; y: number; w: number; h: number; grow?: { w: number; h: number } }
  at: { x: number; y: number }[]
} {
  const pad = NEW_CARD_GAP
  const sx = CARD_W + NEW_CARD_GAP
  const sy = CARD_H + NEW_CARD_GAP
  const columns = Math.max(1, Math.ceil(Math.sqrt(count)))
  const rows = Math.ceil(count / columns)
  const cell = (origin: { x: number; y: number }, i: number, cols: number) => ({ x: origin.x + (i % cols) * sx, y: origin.y + Math.floor(i / cols) * sy })
  const everything = [...cards, ...frames]
  // Right of everything, level with the topmost of it.
  const beside = () => ({
    x: everything.length === 0 ? 0 : Math.max(...everything.map((r) => r.x + r.w)) + BESIDE,
    y: everything.length === 0 ? 0 : Math.min(...everything.map((r) => r.y)),
  })

  const home = newFrame || frame === undefined ? undefined : frames.find((f) => f.id === frame)
  if (home) {
    const free = (r: Rect) => !cards.some((c) => clear(r, c, NEW_CARD_GAP / 2))
    const origin = { x: home.x + pad, y: home.y + pad }
    // The free cells of a grid of `cols` columns, row by row, as many rows as it takes; `within` the room there is.
    const take = (cols: number, within: boolean) => {
      const found: { x: number; y: number }[] = []
      for (let i = 0; found.length < count; i++) {
        const at = cell(origin, i, cols)
        if (within && at.y + CARD_H > home.y + home.h - pad) break
        if (free({ ...at, w: CARD_W, h: CARD_H })) found.push(at)
        // Occupied cells are skipped. Growing, it always ends: below every live Card the cells are free.
      }
      return found
    }
    const fit = Math.max(0, Math.floor((home.w - 2 * pad + NEW_CARD_GAP) / sx))
    if (fit > 0) {
      const inside = take(fit, true)
      if (inside.length === count) return { frame: { x: home.x, y: home.y, w: home.w, h: home.h }, at: inside }
    }
    const cols = Math.max(fit, columns)
    const at = take(cols, false)
    const right = Math.max(...at.map((a) => a.x + CARD_W)) + pad
    const bottom = Math.max(...at.map((a) => a.y + CARD_H)) + pad
    return { frame: { x: home.x, y: home.y, w: home.w, h: home.h, grow: { w: Math.max(home.w, right - home.x), h: Math.max(home.h, bottom - home.y) } }, at }
  }

  const start = beside()
  if (newFrame) {
    const w = 2 * pad + columns * CARD_W + (columns - 1) * NEW_CARD_GAP
    const h = 2 * pad + rows * CARD_H + (rows - 1) * NEW_CARD_GAP
    const origin = { x: start.x + pad, y: start.y + pad }
    return { frame: { x: start.x, y: start.y, w, h }, at: Array.from({ length: count }, (_, i) => cell(origin, i, columns)) }
  }
  return { at: Array.from({ length: count }, (_, i) => cell(start, i, columns)) }
}
