import { describe, expect, it } from 'vitest'
import { searchText } from './searchText'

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
