// What a search takes as the same text: for Cards (Search Cards, Connect to a Card…), for Find in a PDF, and to mark what
// was found. The server searches all PDFs by the same rule (crates/server/src/fold.rs); docs/specs/search-text.json holds
// both to it.

/** A text as searches compare it: `plain` as it was typed, but for case and white space; `folded` without accents too. */
export type SearchText = { readonly plain: string; readonly folded: string }

// Letters with a mark that makes them another letter of their alphabet: й is not и, nor ї an і. (ё is not among them: it
// is often written е.) And fractions, which would say something else as ordinary digits: 3½ is not 31/2.
const KEPT = /^[йўїѓќЙЎЇЃЌ¼-¾⅐-⅞↉]/u

// After a digit these would make another number of it as ordinary digits: 10² is not 102.
const RAISED = /^[⁰¹²³⁴-⁹⁺⁻₀-₉₊₋]/u

// Marks over or under a letter that can be left out when typing: accents, stress, arrows and dots of formulas, the points
// of Hebrew and Arabic. Not strokes through a sign (≠ is = with one), and not what is part of the word: the vowel signs
// of Hindi or Thai, the voicing of Japanese.
const MARKS =
  /[\u{300}-\u{333}\u{339}-\u{36f}\u{591}-\u{5bd}\u{5bf}\u{5c1}\u{5c2}\u{5c4}\u{5c5}\u{5c7}\u{64b}-\u{655}\u{670}\u{1ab0}-\u{1ace}\u{1dc0}-\u{1dff}\u{20d0}\u{20d1}\u{20d4}-\u{20d7}\u{20db}\u{20dc}\u{fe20}-\u{fe2f}]|\u{20e3}|[\u{fe00}-\u{fe0f}]/gu

// Letters typed as another, that Unicode does not take apart.
const TYPED_AS: Record<string, string> = { ł: 'l', ø: 'o', đ: 'd', æ: 'ae', œ: 'oe', ς: 'σ' }

// Signs with several shapes, as the one a keyboard has: Shor’s is Shor's, and Greene–Kleitman Greene-Kleitman.
const asKeyed = (text: string) =>
  text
    .replace(/[\u{2018}\u{2019}\u{201b}\u{2bc}\u{2032}\u{b4}`]/gu, "'")
    .replace(/[\u{201c}-\u{201f}\u{ab}\u{bb}\u{2033}]/gu, '"')
    .replace(/[\u{2010}-\u{2015}\u{2212}]/gu, '-')

// By way of the capitals: ß is SS, and the Turkish ı an I.
const caseless = (text: string) => text.toUpperCase().toLowerCase()

const fold = (text: string) =>
  caseless(asKeyed(text).normalize('NFKD').replace(MARKS, ''))
    .replace(/[łøđæœς]/g, (c) => TYPED_AS[c]!)
    // Composed again, so that no part of a letter or of a Korean syllable is found by itself.
    .normalize('NFC')

// A letter with its marks, a Korean syllable written in its parts, a half-width Japanese letter with its voicing (ｶﾞ),
// or any other character. No letter has more than 30 marks (Unicode's own limit for text to be worked on in parts):
// putting a run of thousands in order takes too long.
const PIECE =
  /[\u{1100}-\u{115f}][\u{1160}-\u{11a7}][\u{11a8}-\u{11ff}]?|[\u{ff66}-\u{ff9d}][\u{ff9e}\u{ff9f}]|\P{M}\p{M}{0,30}|\p{M}{1,30}/uy

// Folded pieces: they are few and come again and again.
const pieces = new Map<string, string>()

function foldPiece(piece: string): string {
  let out = pieces.get(piece)
  if (out === undefined) {
    const composed = piece.normalize('NFC')
    out = KEPT.test(composed) ? caseless(composed[0]!) + fold(composed.slice(1)) : fold(composed)
    out = out.replace(/[\s\p{Cc}]+/gu, ' ')
    if (piece.length < 8) pieces.set(piece, out)
  }
  return out
}

/**
 * A text folded, each run of white space as one space, and where in it each UTF-16 unit of `folded` comes from: the
 * piece from `start[i]` to `end[i]`.
 */
export type Folded = { readonly folded: string; readonly start: Uint32Array; readonly end: Uint32Array }

/** `afterNumber`: whether what stands before `text` is a digit. */
export function foldText(text: string, afterNumber = false): Folded {
  let folded = ''
  let space = false // whether it ends with one
  const start: number[] = []
  const end: number[] = []
  for (let at = 0; at < text.length; ) {
    let piece = text[at]!
    // A mark can only follow from U+0300 on: most characters are a piece by themselves.
    if (piece >= '\u{300}' || text.charCodeAt(at + 1) >= 0x300) {
      PIECE.lastIndex = at
      piece = PIECE.exec(text)![0]
    }
    const raised = afterNumber && RAISED.test(piece)
    if (!raised) afterNumber = piece.length === 1 && piece >= '0' && piece <= '9'
    const out = raised ? piece.replace(MARKS, '') : foldPiece(piece)
    for (let k = 0; k < out.length; k++) {
      if (out[k] === ' ' && space) continue
      space = out[k] === ' '
      folded += out[k]
      start.push(at)
      end.push(at + piece.length)
    }
    at += piece.length
  }
  return { folded, start: Uint32Array.from(start), end: Uint32Array.from(end) }
}

export function searchText(text: string): SearchText {
  const plain = text.normalize('NFC').toLowerCase().replace(/\s+/gu, ' ').trim()
  // Composed as a whole, for what is only then one letter, like a Korean syllable of half-width parts.
  return { plain, folded: /^[ -~]*$/.test(plain) ? asKeyed(plain) : foldText(text).folded.normalize('NFC').trim() }
}

export type Place = { start: number; end: number }

/** Every place where `query` stands in a text, from the left and none over another: from `start` to `end` in the text. */
export function placesIn({ folded, start, end }: Folded, query: string, limit = Infinity): Place[] {
  // A raised digit it begins with may follow a digit in the text (10²) or not (x²).
  const queries = [...new Set([true, false].map((after) => foldText(query.trim(), after).folded.trim()))].filter((q) => q !== '')
  const next = queries.map((q) => folded.indexOf(q))
  const places: Place[] = []
  while (places.length < limit) {
    const first = next.reduce((best, at, i) => (at >= 0 && (best < 0 || at < next[best]!) ? i : best), -1)
    if (first < 0) break
    const at = next[first]!
    let after = at + queries[first]!.length
    const place = { start: start[at]!, end: end[after - 1]! }
    places.push(place)
    // A character that is several letters is taken whole: what is left of it is not looked at again.
    while (after < folded.length && start[after]! < place.end) after++
    queries.forEach((q, i) => {
      if (next[i]! >= 0 && next[i]! < after) next[i] = folded.indexOf(q, after)
    })
  }
  return places
}

export const placesOf = (text: string, query: string, limit?: number): Place[] => placesIn(foldText(text), query, limit)
