import { describe, expect, it } from 'vitest'
import { newId, ops } from './ops'
import { fakeRunResult, TINY_PNG } from './testing'

describe('op builders', () => {
  it('newId is a uuid', () => {
    expect(newId()).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/)
  })
  it('createCard rounds coordinates and omits unset fields', () => {
    expect(ops.createCard({ id: 'a', x: 10.6, y: -0.4 })).toEqual({
      Create: { entity: 'a', kind: 'Card', fields: { x: { Float: 11 }, y: { Float: 0 } } },
    })
    expect(Object.is((ops.createCard({ id: 'a', x: -0.4, y: 0 }) as any).Create.fields.x.Float, -0)).toBe(false)
  })
  it('createCard with title and status; generates an id', () => {
    const op = ops.createCard({ x: 1, y: 2, title: 'T', status: 'reading' })
    if (!('Create' in op)) throw new Error('not create')
    expect(op.Create.entity).toHaveLength(36)
    expect(op.Create.fields).toEqual({
      x: { Float: 1 },
      y: { Float: 2 },
      title: { Text: 'T' },
      status: { Text: 'reading' },
    })
  })
  it('createFrame', () => {
    expect(ops.createFrame({ id: 'f', x: 1.2, y: 2.5, w: 100.4, h: 50, title: 'F' })).toEqual({
      Create: {
        entity: 'f',
        kind: 'Frame',
        fields: { x: { Float: 1 }, y: { Float: 3 }, w: { Float: 100 }, h: { Float: 50 }, title: { Text: 'F' } },
      },
    })
  })
  it('createConnection', () => {
    expect(ops.createConnection({ id: 'c', from: 'a', to: 'b', kind: 'contradicts', label: 'but' })).toEqual({
      Create: {
        entity: 'c',
        kind: 'Connection',
        fields: { from: { Ref: 'a' }, to: { Ref: 'b' }, kind: { Text: 'contradicts' }, label: { Text: 'but' } },
      },
    })
    expect(ops.createConnection({ id: 'c', from: 'a', to: 'b' })).toEqual({
      Create: { entity: 'c', kind: 'Connection', fields: { from: { Ref: 'a' }, to: { Ref: 'b' } } },
    })
  })
  it('set builders', () => {
    expect(ops.setText('a', 'title', 'x')).toEqual({ Set: { entity: 'a', field: 'title', value: { Text: 'x' } } })
    expect(ops.setText('a', 'summary', '')).toEqual({ Set: { entity: 'a', field: 'summary', value: 'Null' } })
    expect(ops.setStatus('a', 'dead_end')).toEqual({
      Set: { entity: 'a', field: 'status', value: { Text: 'dead_end' } },
    })
    expect(ops.setKind('c', 'directed')).toEqual({
      Set: { entity: 'c', field: 'kind', value: { Text: 'directed' } },
    })
  })
  it('move and resize are two Sets with whole numbers', () => {
    expect(ops.move('a', 40.4, 80.6)).toEqual([
      { Set: { entity: 'a', field: 'x', value: { Float: 40 } } },
      { Set: { entity: 'a', field: 'y', value: { Float: 81 } } },
    ])
    expect(ops.resize('a', 300.2, 200.9)).toEqual([
      { Set: { entity: 'a', field: 'w', value: { Float: 300 } } },
      { Set: { entity: 'a', field: 'h', value: { Float: 201 } } },
    ])
  })
  it('remove and restore', () => {
    expect(ops.remove('a')).toEqual({ Delete: { entity: 'a' } })
    expect(ops.restore('a')).toEqual({ Undelete: { entity: 'a' } })
  })
  it('rejects non-finite coordinates', () => {
    expect(() => ops.move('a', NaN, 0)).toThrow(RangeError)
  })

  it('addBlock creates a text block of a Card at an order key', () => {
    expect(ops.addBlock({ id: 'k', card: 'a', text: 'Hello $x$', order: 'V' })).toEqual({
      Create: {
        entity: 'k',
        kind: 'Block',
        fields: { card: { Ref: 'a' }, type: { Text: 'text' }, order: { Text: 'V' }, text: { Text: 'Hello $x$' } },
      },
    })
  })
  it('addBlock leaves an empty text unset, generates an id and refuses an empty order', () => {
    const op = ops.addBlock({ card: 'a', text: '', order: 'V' })
    if (!('Create' in op)) throw new Error('not create')
    expect(op.Create.entity).toHaveLength(36)
    expect(op.Create.fields).toEqual({ card: { Ref: 'a' }, type: { Text: 'text' }, order: { Text: 'V' } })
    expect(() => ops.addBlock({ card: 'a', text: 'x', order: '' })).toThrow(RangeError)
  })
  it('addBlock creates a Visual with its source and title', () => {
    expect(ops.addBlock({ id: 'v', card: 'a', type: 'visual', text: '<canvas></canvas>', title: 'Demo', order: 'V' })).toEqual({
      Create: {
        entity: 'v',
        kind: 'Block',
        fields: {
          card: { Ref: 'a' },
          type: { Text: 'visual' },
          order: { Text: 'V' },
          text: { Text: '<canvas></canvas>' },
          title: { Text: 'Demo' },
        },
      },
    })
  })
  it('addBlock leaves an empty or missing title unset, and an explicit text type is the default', () => {
    const fields = { card: { Ref: 'a' }, type: { Text: 'visual' }, order: { Text: 'V' } }
    expect(ops.addBlock({ id: 'v', card: 'a', type: 'visual', text: '', order: 'V' })).toEqual({ Create: { entity: 'v', kind: 'Block', fields } })
    expect(ops.addBlock({ id: 'v', card: 'a', type: 'visual', text: '', title: '', order: 'V' })).toEqual({ Create: { entity: 'v', kind: 'Block', fields } })
    expect(ops.addBlock({ id: 'k', card: 'a', type: 'text', text: 'x', order: 'V' })).toEqual(ops.addBlock({ id: 'k', card: 'a', text: 'x', order: 'V' }))
    expect(JSON.stringify(ops.addBlock({ id: 'k', card: 'a', text: 'x', order: 'V' }))).toBe(
      '{"Create":{"entity":"k","kind":"Block","fields":{"card":{"Ref":"a"},"type":{"Text":"text"},"order":{"Text":"V"},"text":{"Text":"x"}}}}',
    )
  })
  it('setBlockTitle; an empty title sets Null', () => {
    expect(ops.setBlockTitle('v', ' Demo ')).toEqual({ Set: { entity: 'v', field: 'title', value: { Text: ' Demo ' } } })
    expect(ops.setBlockTitle('v', '')).toEqual({ Set: { entity: 'v', field: 'title', value: 'Null' } })
  })
  it('setBlockText; an empty text sets Null and the block stays', () => {
    expect(ops.setBlockText('k', '  kept as typed ')).toEqual({
      Set: { entity: 'k', field: 'text', value: { Text: '  kept as typed ' } },
    })
    expect(ops.setBlockText('k', '')).toEqual({ Set: { entity: 'k', field: 'text', value: 'Null' } })
  })
  it('moveBlock sets the order key', () => {
    expect(ops.moveBlock('k', 'Vz')).toEqual({ Set: { entity: 'k', field: 'order', value: { Text: 'Vz' } } })
    expect(() => ops.moveBlock('k', '')).toThrow(RangeError)
  })
  it('createSource keeps the fields given, trims what identifies it, omits the rest', () => {
    expect(
      ops.createSource({
        id: 's',
        url: ' https://example.com/p ',
        doi: ' 10.1000/Xyz\n',
        title: 'A paper',
        authors: 'A. Author, B. Author',
        year: '1997',
        note: ' as typed ',
      }),
    ).toEqual({
      Create: {
        entity: 's',
        kind: 'Source',
        fields: {
          url: { Text: 'https://example.com/p' },
          doi: { Text: '10.1000/Xyz' },
          title: { Text: 'A paper' },
          authors: { Text: 'A. Author, B. Author' },
          year: { Text: '1997' },
          note: { Text: ' as typed ' },
        },
      },
    })
    const bare = ops.createSource({ url: 'https://example.com', title: '', doi: '   ' })
    if (!('Create' in bare)) throw new Error('not create')
    expect(bare.Create.entity).toHaveLength(36)
    expect(bare.Create.kind).toBe('Source')
    expect(bare.Create.fields).toEqual({ url: { Text: 'https://example.com' } })
  })
  it('setSourceField; an empty text sets Null', () => {
    expect(ops.setSourceField('s', 'year', '2001')).toEqual({ Set: { entity: 's', field: 'year', value: { Text: '2001' } } })
    expect(ops.setSourceField('s', 'doi', ' 10.1000/x ')).toEqual({ Set: { entity: 's', field: 'doi', value: { Text: '10.1000/x' } } })
    expect(ops.setSourceField('s', 'note', '')).toEqual({ Set: { entity: 's', field: 'note', value: 'Null' } })
    expect(ops.setSourceField('s', 'url', '  ')).toEqual({ Set: { entity: 's', field: 'url', value: 'Null' } })
  })
  it('attach joins a Card and a Source; remove and restore work on the new kinds', () => {
    expect(ops.attach({ id: 't', card: 'a', source: 's' })).toEqual({
      Create: { entity: 't', kind: 'Attachment', fields: { card: { Ref: 'a' }, source: { Ref: 's' } } },
    })
    const op = ops.attach({ card: 'a', source: 's' })
    if (!('Create' in op)) throw new Error('not create')
    expect(op.Create.entity).toHaveLength(36)
    expect(ops.remove('t')).toEqual({ Delete: { entity: 't' } })
    expect(ops.restore('t')).toEqual({ Undelete: { entity: 't' } })
  })
})

describe('op builders: Pin (M7)', () => {
  it('pinBlock creates a text Block that carries the model, who pinned it and when', () => {
    expect(ops.pinBlock({ id: 'k', card: 'a', text: '**Answer**', order: 'V', model: 'claude-sonnet-4-5', pinnedBy: 'me', pinnedAt: 1700000000000.4 })).toEqual({
      Create: {
        entity: 'k',
        kind: 'Block',
        fields: {
          card: { Ref: 'a' },
          type: { Text: 'text' },
          order: { Text: 'V' },
          text: { Text: '**Answer**' },
          ai_model: { Text: 'claude-sonnet-4-5' },
          ai_pinned_by: { Text: 'me' },
          ai_pinned_at: { Float: 1700000000000 },
        },
      },
    })
  })
  it('pinBlock generates an id, leaves an empty text or model unset, and refuses what cannot be a pin', () => {
    const op = ops.pinBlock({ card: 'a', text: '', order: 'V', model: '', pinnedBy: 'me', pinnedAt: 5 })
    if (!('Create' in op)) throw new Error('not create')
    expect(op.Create.entity).toHaveLength(36)
    expect(op.Create.fields).toEqual({ card: { Ref: 'a' }, type: { Text: 'text' }, order: { Text: 'V' }, ai_pinned_by: { Text: 'me' }, ai_pinned_at: { Float: 5 } })
    const input = { card: 'a', text: 't', order: 'V', model: 'm', pinnedBy: 'me', pinnedAt: 5 }
    expect(() => ops.pinBlock({ ...input, pinnedBy: '' })).toThrow(RangeError)
    expect(() => ops.pinBlock({ ...input, order: '' })).toThrow(RangeError)
    expect(() => ops.pinBlock({ ...input, pinnedAt: NaN })).toThrow(RangeError)
  })
  it('pinBlock with unreviewed also writes ai_reviewed_by as Null; createCard takes a summary', () => {
    const op = ops.pinBlock({ id: 'k', card: 'a', text: 't', order: 'V', model: 'm', pinnedBy: 'me', pinnedAt: 5, unreviewed: true })
    if (!('Create' in op)) throw new Error('not create')
    expect(op.Create.fields.ai_reviewed_by).toBe('Null')
    const c = ops.createCard({ id: 'c', x: 1, y: 2, title: 'T', summary: 'S', status: 'idea' })
    if (!('Create' in c)) throw new Error('not create')
    expect(c.Create.fields.summary).toEqual({ Text: 'S' })
  })
  it('setAiText sets the text and the marks of a Pin, and takes an earlier review back', () => {
    expect(ops.setAiText('k', { text: 'new', model: 'm', pinnedBy: 'me', pinnedAt: 7.4 })).toEqual([
      { Set: { entity: 'k', field: 'text', value: { Text: 'new' } } },
      { Set: { entity: 'k', field: 'ai_model', value: { Text: 'm' } } },
      { Set: { entity: 'k', field: 'ai_pinned_by', value: { Text: 'me' } } },
      { Set: { entity: 'k', field: 'ai_pinned_at', value: { Float: 7 } } },
      { Set: { entity: 'k', field: 'ai_reviewed_by', value: 'Null' } },
    ])
    expect(() => ops.setAiText('k', { text: 'x', model: 'm', pinnedBy: '', pinnedAt: 1 })).toThrow(RangeError)
  })
  it('markReviewed sets ai_reviewed_by; an empty id takes the mark back', () => {
    expect(ops.markReviewed('k', 'other')).toEqual({ Set: { entity: 'k', field: 'ai_reviewed_by', value: { Text: 'other' } } })
    expect(ops.markReviewed('k', '')).toEqual({ Set: { entity: 'k', field: 'ai_reviewed_by', value: 'Null' } })
  })
})

describe('Runs (M8)', () => {
  it('addBlock with type run makes a Run: text is its code, title its name', () => {
    expect(ops.addBlock({ id: 'r', card: 'a', type: 'run', text: 'print(1)', title: 'Sweep', order: 'V' })).toEqual({
      Create: {
        entity: 'r',
        kind: 'Block',
        fields: { card: { Ref: 'a' }, type: { Text: 'run' }, order: { Text: 'V' }, text: { Text: 'print(1)' }, title: { Text: 'Sweep' } },
      },
    })
    const empty = ops.addBlock({ card: 'a', type: 'run', text: '', order: 'V' })
    if (!('Create' in empty)) throw new Error('not create')
    expect(empty.Create.fields).toEqual({ card: { Ref: 'a' }, type: { Text: 'run' }, order: { Text: 'V' } })
  })
  it('setRunResult stores the result as one JSON text, keys in the order of the spec', () => {
    const result = fakeRunResult('print(1)', { by: 'me', at: 7, output: 'hi', figures: [{ png: TINY_PNG }], stopped: true, exit: null })
    const op = ops.setRunResult('r', result)
    if (!('Set' in op) || op.Set.value === 'Null' || !('Text' in op.Set.value)) throw new Error('not a text Set')
    expect(op.Set).toMatchObject({ entity: 'r', field: 'result' })
    expect(JSON.parse(op.Set.value.Text)).toEqual(result)
    expect(Object.keys(JSON.parse(op.Set.value.Text))).toEqual(['v', 'by', 'at', 'code_sha256', 'exit', 'duration_ms', 'output', 'figures', 'stopped'])
  })
  it('setRunResult with null clears it', () => {
    expect(ops.setRunResult('r', null)).toEqual({ Set: { entity: 'r', field: 'result', value: 'Null' } })
  })
  it('setRunResult refuses what the server would refuse', () => {
    const result = fakeRunResult('print(1)')
    expect(() => ops.setRunResult('r', { ...result, code_sha256: 'x' })).toThrow(RangeError)
    expect(() => ops.setRunResult('r', { ...result, output: 'x'.repeat(64_001) })).toThrow(RangeError)
    expect(() => ops.setRunResult('r', { ...result, figures: [{ png: 'AAAA' }] })).toThrow(RangeError)
    expect(() => ops.setRunResult('r', { ...result, extra: 1 } as never)).toThrow(RangeError)
  })
})
