import { describe, expect, it } from 'vitest'
import {
  arrowPath,
  boundsOf,
  edgeDelta,
  firstCardIn,
  fitBounds,
  frameAround,
  frameMembers,
  frameToShow,
  isCramped,
  moveEdges,
  nudge,
  nudgeDelta,
  readingOrder,
  route,
  sidePanelsFit,
  viewToShow,
  zoomLevel,
} from './geometry'

const card = (id: string, x: number, y: number) => ({ id, x, y, w: 224, h: 132 })
const frame = (id: string, x: number, y: number, w: number, h: number) => ({ id, x, y, w, h })

describe('frameMembers', () => {
  it('counts a Card by its centre, not its overlap', () => {
    const f = frame('f', 0, 0, 300, 300)
    const inside = card('in', 100, 100) // centre 212,166
    const overlapping = card('over', 200, 100) // centre 312,166: overlaps but centre is outside
    const edge = card('edge', 188, 234) // centre 300,300: on the border counts
    const m = frameMembers([f], [inside, overlapping, edge])
    expect(m.get('f')).toEqual(['in', 'edge'])
  })

  it('gives every Frame an entry, even when empty', () => {
    expect(frameMembers([frame('a', 0, 0, 10, 10)], []).get('a')).toEqual([])
  })
})

describe('readingOrder', () => {
  it('reads row by row, left to right, tolerating small vertical offsets', () => {
    const cards = [card('c', 0, 200), card('b', 260, 10), card('a', 0, 0), card('d', 260, 190)]
    expect(readingOrder(cards, [])).toEqual(['a', 'b', 'c', 'd'])
  })

  it('reads Frames in order, their Cards first, then Cards outside any Frame', () => {
    const left = frame('L', 0, 0, 500, 400)
    const right = frame('R', 600, 0, 500, 400)
    const cards = [
      card('loose', 0, 600),
      card('r1', 620, 20),
      card('l2', 260, 20),
      card('l1', 20, 20),
      card('l3', 20, 200),
    ]
    expect(readingOrder(cards, [right, left])).toEqual(['l1', 'l2', 'l3', 'r1', 'loose'])
  })
})

describe('a Card and its Frame', () => {
  const outer = frame('outer', 0, 0, 1000, 800)
  const inner = frame('inner', 400, 100, 400, 300)
  const cards = [card('late', 420, 300), card('first', 20, 20), card('early', 420, 120), card('loose', 2000, 0)]

  it('is the smallest Frame around its centre, or none', () => {
    expect(frameAround(cards[0]!, [outer, inner])?.id).toBe('inner')
    expect(frameAround(cards[1]!, [inner, outer])?.id).toBe('outer')
    expect(frameAround(cards[3]!, [outer, inner])).toBeUndefined()
  })

  it('a Frame’s first Card is the first of its own in reading order', () => {
    expect(firstCardIn(outer, cards, [outer, inner])).toBe('first')
    expect(firstCardIn(inner, cards, [outer, inner])).toBe('early')
    expect(firstCardIn(frame('empty', 0, 5000, 500, 500), cards, [outer])).toBeUndefined()
  })
})

describe('what of a Frame to show', () => {
  it('is all of it with its title where it fits, else as much as fits from its title on', () => {
    expect(frameToShow(frame('f', 10, 100, 500, 300), 1000, 800)).toEqual({ x: 10, y: 60, w: 500, h: 340 })
    expect(frameToShow(frame('f', 10, 100, 5000, 300), 1000, 800)).toEqual({ x: 10, y: 60, w: 900, h: 340 })
    expect(frameToShow(frame('f', 10, 100, 500, 3000), 1000, 800)).toEqual({ x: 10, y: 60, w: 500, h: 720 })
  })
})

describe('the edges of a Frame', () => {
  it('Alt and arrows are 24 units, 8 with Shift', () => {
    expect(edgeDelta('ArrowRight', false)).toEqual({ dx: 24, dy: 0 })
    expect(edgeDelta('ArrowUp', true)).toEqual({ dx: 0, dy: -8 })
    expect(edgeDelta('a', false)).toBeNull()
  })

  it('move right and down, never the place, down to the smallest size and no further', () => {
    const f = frame('f', 5, 6, 200, 130)
    expect(moveEdges([f], { dx: 24, dy: 0 })).toEqual([frame('f', 5, 6, 224, 130)])
    expect(moveEdges([f], { dx: 0, dy: -24 })).toEqual([frame('f', 5, 6, 200, 120)])
    const small = frame('s', 0, 0, 100, 90)
    expect(moveEdges([small], { dx: -24, dy: 0 })).toEqual([small])
    expect(moveEdges([small], { dx: 0, dy: 8 })).toEqual([frame('s', 0, 0, 100, 98)])
  })
})

describe('fitBounds', () => {
  it('is null for an empty Board', () => {
    expect(fitBounds([], [])).toBeNull()
  })

  it('encloses Cards and Frames, with room for Frame titles above', () => {
    const b = fitBounds([card('a', 500, 500)], [frame('f', 0, 100, 300, 200)])
    expect(b).toEqual({ x: 0, y: 60, width: 724, height: 572 })
  })
})

describe('nudge', () => {
  it('maps arrows to 8 units, 24 with Shift, and ignores other keys', () => {
    expect(nudgeDelta('ArrowLeft', false)).toEqual({ dx: -8, dy: 0 })
    expect(nudgeDelta('ArrowDown', true)).toEqual({ dx: 0, dy: 24 })
    expect(nudgeDelta('a', false)).toBeNull()
  })

  it('moves every item by the same offset', () => {
    expect(nudge([{ id: 'a', x: 1, y: 2 }, { id: 'b', x: 10, y: 20 }], { dx: 8, dy: -8 })).toEqual([
      { id: 'a', x: 9, y: -6 },
      { id: 'b', x: 18, y: 12 },
    ])
  })
})

describe('route and zoom level', () => {
  it('joins facing edge midpoints: horizontally for side-by-side Cards, vertically for stacked ones', () => {
    const h = route(card('a', 0, 0), card('b', 400, 0))
    expect(h.start).toMatchObject({ x: 224, y: 66, dx: 1, dy: 0 })
    expect(h.end).toMatchObject({ x: 400, y: 66 })
    const v = route(card('a', 0, 0), card('b', 0, 400))
    expect(v.start).toMatchObject({ x: 112, y: 132, dx: 0, dy: 1 })
    expect(v.end).toMatchObject({ x: 112, y: 400 })
    expect(arrowPath(h.end)).toContain('L400,66')
  })

  it('switches semantic zoom at 55% and 30%', () => {
    expect(zoomLevel(0.55)).toBe('full')
    expect(zoomLevel(0.54)).toBe('compact')
    expect(zoomLevel(0.3)).toBe('compact')
    expect(zoomLevel(0.29)).toBe('tile')
  })
})

describe('showing a suggested Connection (M5)', () => {
  const a = card('a', 0, 0)
  const b = card('b', 400, 200)
  const both = boundsOf(a, b)

  it('bounds two Cards', () => {
    expect(both).toEqual({ x: 0, y: 0, width: 624, height: 332 })
    expect(boundsOf(b, a)).toEqual(both)
  })

  it('leaves the viewport alone when both Cards are fully in view', () => {
    expect(viewToShow(both, { x: 10, y: 10, zoom: 1 }, 800, 600)).toBeNull()
    expect(viewToShow(both, { x: 0, y: 0, zoom: 1 }, 624, 332)).toBeNull() // exactly filling it still counts
  })

  it('pans just enough, without changing the zoom, when they fit', () => {
    // b pokes out on the right by 124: move left until it has 48px of room.
    expect(viewToShow(both, { x: 300, y: 10, zoom: 1 }, 800, 600)).toEqual({ x: 128, y: 10, zoom: 1 })
    // Off the top-left corner: both axes move, each only as far as needed.
    expect(viewToShow(both, { x: -100, y: -50, zoom: 1 }, 800, 600)).toEqual({ x: 48, y: 48, zoom: 1 })
    // At 50% they are half the size on screen.
    expect(viewToShow(both, { x: 600, y: 100, zoom: 0.5 }, 800, 600)).toEqual({ x: 440, y: 100, zoom: 0.5 })
  })

  it('zooms out, centred, only when they do not fit at the current zoom', () => {
    const v = viewToShow(both, { x: 0, y: 0, zoom: 2 }, 800, 600)!
    expect(v.zoom).toBeCloseTo((800 - 96) / 624)
    expect(v.x + (both.x + both.width / 2) * v.zoom).toBeCloseTo(400)
    expect(v.y + (both.y + both.height / 2) * v.zoom).toBeCloseTo(300)
    // Never below the Board's smallest zoom, never zooming in.
    expect(viewToShow({ x: 0, y: 0, width: 100000, height: 100 }, { x: 0, y: 0, zoom: 1 }, 800, 600)!.zoom).toBe(0.1)
  })

  it('does nothing in a view without a size', () => {
    expect(viewToShow(both, { x: 9999, y: 9999, zoom: 1 }, 0, 0)).toBeNull()
  })

  it('knows when the Suggestions panel and the Page panel both fit beside 320px of Board', () => {
    expect(sidePanelsFit(1056)).toBe(false) // a 1280px window
    expect(sidePanelsFit(1219)).toBe(false)
    expect(sidePanelsFit(1220)).toBe(true)
  })

  it('calls an area under 640 interface pixels cramped: a side panel then takes all of it', () => {
    expect(isCramped(552)).toBe(true) // a 900px window at 150 %, rail folded
    expect(isCramped(639)).toBe(true)
    expect(isCramped(640)).toBe(false)
    expect(isCramped(676)).toBe(false) // a 900px window at 100 %
    expect(isCramped(0)).toBe(false) // not laid out
  })
})
