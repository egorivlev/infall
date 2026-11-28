import { describe, expect, it } from 'vitest'
import { CARD_H, CARD_W } from './types'
import { NEW_CARD_GAP, placeNewCard } from './place-card'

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
