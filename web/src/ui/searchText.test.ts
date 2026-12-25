import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import { placesOf, searchText } from './searchText'

const folded = (text: string) => searchText(text).folded
const same = (...texts: string[]) => expect(new Set(texts.map(folded)).size, texts.join(' · ')).toBe(1)
const differ = (a: string, b: string) => expect(folded(a), `${a} · ${b}`).not.toBe(folded(b))

describe('what a search takes as the same text', () => {
  it('accents, case and Unicode forms', () => {
    same('Schrödinger', 'schrodinger', 'SCHRÖDINGER', 'Schro\u0308dinger')
    same('İstanbul', 'istanbul', 'ISTANBUL', 'ıstanbul')
    same('Erdős', 'Erdos')
    same('Łojasiewicz', 'Lojasiewicz')
    same('Ørsted', 'orsted')
    same('Straße', 'STRASSE')
    same('Ωμέγα', 'ωμεγα')
    same('λόγος', 'ΛΟΓΟΣ')
    same('ﬁeld', 'field')
    same('ｑｕｂｉｔ', 'qubit')
    same('ｶﾞｳｽ', 'ガウス')
    same('ﾡￂ', '가')
  })

  it('apostrophes, quotation marks and dashes, whichever were typed', () => {
    for (const text of ['Shor’s', 'Shorʼs', 'Shor′s', 'Shor´s', 'Shor`s']) expect(folded(text), text).toBe("shor's")
    for (const text of ['“toric” code', '„toric“ code', '«toric» code']) expect(folded(text), text).toBe('"toric" code')
    for (const text of ['Greene–Kleitman', 'Greene‑Kleitman', 'Greene—Kleitman', 'Greene−Kleitman']) expect(folded(text), text).toBe('greene-kleitman')
  })

  it('runs of white space, and those at the ends', () => {
    same('surface  code', ' surface\u00a0code\n', 'surface code')
  })

  it('е and ё, and a stress mark; not letters that are others: й, ў, ї', () => {
    same('Учёт', 'учет', 'Уче\u0308т')
    same('за\u0301мок', 'замок')
    differ('мой', 'мои')
    same('мой', 'мои\u0306')
    differ('ўсе', 'усе')
    differ('її', 'іі')
  })

  it('formulas as they are typed, and none as its opposite or another number', () => {
    same('H₂O', 'h2o')
    same('E = mc²', 'e = mc2')
    same('T₁₂', 't12')
    same('𝜓', 'ψ')
    same('µ', 'μ')
    differ('P ≠ NP', 'P = NP')
    expect(folded('x ∉ A')).not.toContain('∈')
    differ('10²', '102')
    differ('2⁵', '25')
    differ('10⁻³', '10−3')
    differ('3½', '31/2')
  })

  it('vowel signs and voicing are part of the word; points over it are not', () => {
    differ('हिन्दी', 'हनद')
    differ('ที่', 'ท')
    differ('が', 'か')
    same('が', 'か\u3099')
    expect(folded('한국')).not.toContain(folded('하'))
    same('שָׁלוֹם', 'שלום')
    same('كِتَاب', 'كتاب')
  })

  it('keeps beside it the text as it was typed, but for case and spaces', () => {
    expect(searchText('  Re\u0301sume\u0301  X ')).toEqual({ plain: 'résumé x', folded: 'resume x' })
    expect(searchText('')).toEqual({ plain: '', folded: '' })
  })
})

describe('the fixture shared with the server (docs/specs/search-text.json)', () => {
  type Fixture = { folded: [string, string][]; found: [string, string, string][]; not_found: [string, string][] }
  const cases = JSON.parse(readFileSync(`${process.cwd()}/../docs/specs/search-text.json`, 'utf8')) as Fixture

  it.each(cases.folded)('%j is %j', (text, want) => expect(folded(text)).toBe(want))

  it.each(cases.found)('in %j, %j finds %j', (text, query, part) => {
    const [first] = placesOf(text, query)
    expect(text.slice(first!.start, first!.end).normalize('NFC').replace(/\s+/g, ' ')).toBe(part)
  })

  it.each(cases.not_found)('%j does not have %j', (text, query) => expect(placesOf(text, query)).toEqual([]))
})

describe('where a query stands in a text', () => {
  const parts = (text: string, query: string) => placesOf(text, query).map((p) => text.slice(p.start, p.end))

  it('every place once, from the left, in the text as it is', () => {
    expect(parts('Schrödinger, SCHRODINGER and Schro\u0308dinger’s cat', 'schrodinger')).toEqual(['Schrödinger', 'SCHRODINGER', 'Schro\u0308dinger'])
    expect(parts('aaaaa', 'aa')).toEqual(['aa', 'aa'])
    expect(parts('surface \n code, surface code', ' Surface  code ')).toEqual(['surface \n code', 'surface code'])
  })

  it('a character that is several letters is taken whole', () => {
    expect(parts('ﬁeld', 'i')).toEqual(['ﬁ'])
    expect(parts('eﬃcient', 'fic')).toEqual(['ﬃc'])
  })

  it('none over another, also where one ends inside a character and the next would begin there', () => {
    expect(parts('……', '..')).toEqual(['…', '…'])
    expect(parts('…..', '..')).toEqual(['…', '..'])
    expect(parts('iﬁf', 'if')).toEqual(['iﬁ'])
    expect(parts('ⅢⅢ', 'ii')).toEqual(['Ⅲ', 'Ⅲ'])
    expect(parts('ا\u{fefb}لتزام', 'ال')).toEqual(['ا\u{fefb}'])
  })

  it('a raised digit is found after a digit, and where it is the ordinary one', () => {
    expect(parts('10² and x² and 2, not 102', '² ')).toEqual(['²', '²', '2', '2'])
    expect(parts('10² and x² and 102', '² and')).toEqual(['² and', '² and'])
  })

  it('in a long run of marks too, in no time', () => {
    const text = `a${'\u0301\u0323'.repeat(100_000)}b`
    const from = performance.now()
    expect(placesOf(text, 'b')).toEqual([{ start: text.length - 1, end: text.length }])
    expect(performance.now() - from).toBeLessThan(1500)
  })

  it('nothing for nothing', () => {
    expect(placesOf('text', '  ')).toEqual([])
    expect(placesOf('', 'text')).toEqual([])
  })
})
