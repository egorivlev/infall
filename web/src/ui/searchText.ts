// What a search takes as the same text, for Cards (Search Cards, Connect to a Card…). The search in PDFs is the server's.

/** A text as searches compare it: `plain` as it was typed, but for case and white space; `folded` without accents too. */
export type SearchText = { readonly plain: string; readonly folded: string }

// Letters with a mark that makes them another letter of their alphabet: й is not и, nor ї an і. (ё is not among them: it
// is often written е.) Signs that would say something else as ordinary digits: 10² is not 102, nor 3½ 31/2.
const KEPT = /([йўїѓќЙЎЇЃЌ]|\d[⁰¹²³⁴-⁹⁺⁻₀-₉₊₋]+|[¼-¾⅐-⅞↉])/u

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

function foldPart(part: string, i: number): string {
  if (i % 2 === 1) return caseless(part) // one of KEPT
  return caseless(asKeyed(part).normalize('NFKD').replace(MARKS, '')).replace(/[łøđæœς]/g, (c) => TYPED_AS[c]!)
}

export function searchText(text: string): SearchText {
  const plain = text.normalize('NFC').toLowerCase().replace(/\s+/gu, ' ').trim()
  if (/^\p{ASCII}*$/u.test(plain)) return { plain, folded: asKeyed(plain) }
  // Composed again at the end, so that no part of a letter or of a Korean syllable is found by itself.
  const folded = text.normalize('NFC').split(KEPT).map(foldPart).join('').normalize('NFC')
  return { plain, folded: folded.replace(/\s+/gu, ' ').trim() }
}
