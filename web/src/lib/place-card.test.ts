import { describe, expect, it } from 'vitest'
import { CARD_H, CARD_W } from './types'
import { NEW_CARD_GAP, placeGroup, placeNewCard } from './place-card'

type R = { x: number; y: number; w: number; h: number }
let n = 0
const card = (x: number, y: number, id = `c${n++}`): R & { id: string } => ({ id, x, y, w: CARD_W, h: CARD_H })
const overlaps = (a: R, b: R) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
const box = (at: { x: number; y: number }): R => ({ ...at, w: CARD_W, h: CARD_H })

describe('placeNewCard', () => {
  it('puts the first Card of an empty Board at the origin', () => {
    expect(placeNewCard({ cards: [], frames: [] })).toEqual({ x: 0, y: 0 })
  })

  it('puts a Card beside the existing ones, level with the topmost, clear of all', () => {
    const cards = [card(0, 40), card(300, 100)]
    const at = placeNewCard({ cards, frames: [] })
    expect(at.x).toBeGreaterThanOrEqual(300 + CARD_W)
    expect(at.y).toBe(40)
    expect(cards.some((c) => overlaps(c, box(at)))).toBe(false)
  })

  it('puts a Card next to the Card it relates to, to its right when that is free', () => {
    const cards = [card(0, 0, 'a'), card(1000, 0, 'b')]
    expect(placeNewCard({ cards, frames: [], relatedTo: 'a' })).toEqual({ x: CARD_W + NEW_CARD_GAP, y: 0 })
  })

  it('moves round the related Card when its right side is taken', () => {
    const cards = [card(0, 0, 'a'), card(CARD_W + NEW_CARD_GAP, 0, 'b')]
    const at = placeNewCard({ cards, frames: [], relatedTo: 'a' })
    expect(cards.some((c) => overlaps(c, box(at)))).toBe(false)
    expect(Math.abs(at.x) + Math.abs(at.y)).toBeLessThan(3 * (CARD_W + NEW_CARD_GAP))
  })

  it('puts a Card inside the Frame it asked for, clear of the Cards there', () => {
    const frame = { id: 'f', x: 500, y: 500, w: 800, h: 500 }
    const cards = [card(520, 520)]
    const at = placeNewCard({ cards, frames: [frame], frame: 'f' })
    const b = box(at)
    expect(b.x).toBeGreaterThanOrEqual(frame.x)
    expect(b.y).toBeGreaterThanOrEqual(frame.y)
    expect(b.x + b.w).toBeLessThanOrEqual(frame.x + frame.w)
    expect(b.y + b.h).toBeLessThanOrEqual(frame.y + frame.h)
    expect(overlaps(b, cards[0]!)).toBe(false)
  })

  it('goes into the Frame even when it is full, rather than outside it', () => {
    const frame = { id: 'f', x: 0, y: 0, w: CARD_W + 40, h: CARD_H + 40 }
    const at = placeNewCard({ cards: [card(20, 20)], frames: [frame], frame: 'f' })
    expect(at.x).toBeGreaterThanOrEqual(0)
    expect(at.y).toBeGreaterThanOrEqual(0)
  })

  it('goes beside the Cards when the Frame is gone', () => {
    const cards = [card(0, 0)]
    const at = placeNewCard({ cards, frames: [], frame: 'gone' })
    expect(at).toEqual({ x: CARD_W + 96, y: 0 })
  })

  it('related_to wins over the Frame', () => {
    const frame = { id: 'f', x: 2000, y: 2000, w: 800, h: 500 }
    const at = placeNewCard({ cards: [card(0, 0, 'a')], frames: [frame], frame: 'f', relatedTo: 'a' })
    expect(at.x).toBeLessThan(1000)
  })

  it('stays out of Frames when it is not asked to go into one', () => {
    const frame = { id: 'f', x: CARD_W + 96, y: 0, w: 600, h: 400 }
    const at = placeNewCard({ cards: [card(0, 0)], frames: [frame] })
    expect(overlaps(box(at), frame)).toBe(false)
  })
})

describe('placeGroup', () => {
  const box2 = (r: { x: number; y: number }): R => ({ ...r, w: CARD_W, h: CARD_H })
  const frame = (x: number, y: number, w: number, h: number, id = 'f') => ({ id, title: '', x, y, w, h })

  it('placeGroup_puts_a_new_frame_where_nothing_is', () => {
    const cards = [card(0, 0), card(300, 40)]
    const frames = [frame(-50, 500, 2000, 400, 'g')]
    const r = placeGroup({ cards, frames, count: 5, newFrame: true })
    const f = r.frame!
    expect(r.at).toHaveLength(5)
    expect(f.grow).toBeUndefined()
    for (const o of [...cards, ...frames]) expect(overlaps(f, o)).toBe(false)
    // The grid is 3 columns by 2 rows, with room between the Cards, all inside the new Frame.
    expect(new Set(r.at.map((a) => a.x)).size).toBe(3)
    expect(new Set(r.at.map((a) => a.y)).size).toBe(2)
    for (const a of r.at) {
      expect(a.x).toBeGreaterThanOrEqual(f.x)
      expect(a.y).toBeGreaterThanOrEqual(f.y)
      expect(a.x + CARD_W).toBeLessThanOrEqual(f.x + f.w)
      expect(a.y + CARD_H).toBeLessThanOrEqual(f.y + f.h)
    }
    for (const [i, a] of r.at.entries()) {
      for (const b of r.at.slice(i + 1)) expect(overlaps({ ...box2(a), w: CARD_W + NEW_CARD_GAP - 1 }, box2(b))).toBe(false)
    }
  })

  it('puts a new Frame on an empty Board and a bare grid beside the Cards with neither Frame', () => {
    expect(placeGroup({ cards: [], frames: [], count: 1, newFrame: true }).frame).toBeDefined()
    const cards = [card(0, 0)]
    const bare = placeGroup({ cards, frames: [], count: 4, newFrame: false })
    expect(bare.frame).toBeUndefined()
    for (const a of bare.at) expect(overlaps(box2(a), cards[0]!)).toBe(false)
    // A Frame that has gone is the same as no Frame.
    expect(placeGroup({ cards, frames: [], count: 4, newFrame: false, frame: 'gone' }).frame).toBeUndefined()
  })

  it('uses the free room of an existing Frame without growing it', () => {
    const f = frame(1000, 1000, 800, 500)
    const busy = card(1000 + NEW_CARD_GAP, 1000 + NEW_CARD_GAP)
    const r = placeGroup({ cards: [busy], frames: [f], count: 2, newFrame: false, frame: 'f' })
    expect(r.frame).toMatchObject({ x: 1000, y: 1000, w: 800, h: 500 })
    expect(r.frame!.grow).toBeUndefined()
    for (const a of r.at) {
      expect(overlaps(box2(a), busy)).toBe(false)
      expect(a.x).toBeGreaterThanOrEqual(f.x)
      expect(a.x + CARD_W).toBeLessThanOrEqual(f.x + f.w)
      expect(a.y).toBeGreaterThanOrEqual(f.y)
      expect(a.y + CARD_H).toBeLessThanOrEqual(f.y + f.h)
    }
  })

  it('grows a Frame filled with off-grid Cards and still places every Card', () => {
    const f = frame(1000, 1000, 600, 400)
    // Each straddles four cells of the grid: the first twelve cells are taken by three Cards.
    const live = [card(1160, 1114), card(1160, 1442), card(1160, 1770)]
    const r = placeGroup({ cards: live, frames: [f], count: 3, newFrame: false, frame: 'f' })
    expect(r.at).toHaveLength(3)
    const grow = r.frame!.grow!
    expect(r.frame).toMatchObject({ x: 1000, y: 1000, w: 600, h: 400 })
    expect(grow.w).toBeGreaterThanOrEqual(600)
    expect(grow.h).toBeGreaterThanOrEqual(400)
    for (const a of r.at) {
      for (const c of live) expect(overlaps(box2(a), c)).toBe(false)
      expect(a.x).toBeGreaterThanOrEqual(1000)
      expect(a.y).toBeGreaterThanOrEqual(1000)
      expect(a.x + CARD_W).toBeLessThanOrEqual(1000 + grow.w)
      expect(a.y + CARD_H).toBeLessThanOrEqual(1000 + grow.h)
    }
  })

  it('placeGroup_grows_an_existing_frame_right_and_down', () => {
    const f = frame(1000, 1000, 300, 200)
    const cards = [card(1000 + NEW_CARD_GAP, 1000 + NEW_CARD_GAP)]
    const r = placeGroup({ cards, frames: [f], count: 6, newFrame: false, frame: 'f' })
    const grow = r.frame!.grow!
    expect(r.frame).toMatchObject({ x: 1000, y: 1000, w: 300, h: 200 })
    expect(grow.w).toBeGreaterThanOrEqual(300)
    expect(grow.h).toBeGreaterThanOrEqual(200)
    expect(grow.w > 300 || grow.h > 200).toBe(true)
    expect(r.at).toHaveLength(6)
    for (const a of r.at) {
      expect(overlaps(box2(a), cards[0]!)).toBe(false)
      expect(a.x).toBeGreaterThanOrEqual(1000)
      expect(a.y).toBeGreaterThanOrEqual(1000)
      expect(a.x + CARD_W).toBeLessThanOrEqual(1000 + grow.w)
      expect(a.y + CARD_H).toBeLessThanOrEqual(1000 + grow.h)
    }
    for (const [i, a] of r.at.entries()) for (const b of r.at.slice(i + 1)) expect(overlaps(box2(a), box2(b))).toBe(false)
  })
})
