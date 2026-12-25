//! What a search in PDFs takes as the same text (api.md §20): the rule of the web UI's
//! `web/src/ui/searchText.ts`, and like it held to `docs/specs/search-text.json`. Case,
//! accents, Unicode forms, runs of white space and the shape of apostrophes, quotation marks
//! and dashes make no difference; й is still not и, ≠ not =, and 10² not 102.

use std::borrow::Cow;
use std::sync::LazyLock;

use icu_normalizer::{
    ComposingNormalizer, ComposingNormalizerBorrowed, DecomposingNormalizer,
    DecomposingNormalizerBorrowed,
};

const COMPOSED: ComposingNormalizerBorrowed<'static> = ComposingNormalizer::new_nfc();
const TAKEN_APART: DecomposingNormalizerBorrowed<'static> = DecomposingNormalizer::new_nfkd();

/// `text` with each letter and its marks as one character where there is one (NFC), as the
/// functions here ask for, and a half-width Japanese letter with its voicing (ｶﾞ) as ガ.
pub fn composed(text: &str) -> Cow<'_, str> {
    let mut rest = text;
    loop {
        let (_, others) = split_ascii(rest);
        let Some(c) = others.chars().next() else {
            return Cow::Borrowed(text);
        };
        if may_join(c) {
            return match text.contains(['\u{ff9e}', '\u{ff9f}']) {
                true => Cow::Owned(COMPOSED.normalize(&voiced(text)).into_owned()),
                false => COMPOSED.normalize(text),
            };
        }
        rest = &others[c.len_utf8()..];
    }
}

/// `text` with each half-width Japanese letter and the voicing after it as one ordinary letter,
/// where there is one: no normal form that keeps other text as it is does so.
fn voiced(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let mark = match c {
            '\u{ff9e}' => '\u{3099}',
            '\u{ff9f}' => '\u{309a}',
            _ => {
                out.push(c);
                continue;
            }
        };
        let letter = out.chars().next_back().unwrap_or_default();
        let mut together = String::new();
        if matches!(letter, '\u{ff66}'..='\u{ff9d}') {
            TAKEN_APART
                .normalize_to(&format!("{letter}{mark}"), &mut together)
                .ok();
            together = COMPOSED.normalize(&together).into_owned();
        }
        if together.chars().count() == 1 {
            out.pop();
            out.push_str(&together);
        } else {
            out.push(c);
        }
    }
    out
}

/// The ASCII characters `text` begins with, and the rest.
fn split_ascii(text: &str) -> (&str, &str) {
    let ascii = text.bytes().position(|b| !b.is_ascii());
    text.split_at(ascii.unwrap_or(text.len()))
}

/// Whether `c` may become one character with what is before it. True for some that do not: it
/// only spares most text the normalizer, which takes several times as long.
fn may_join(c: char) -> bool {
    !matches!(c,
        // Latin, Greek and Cyrillic, punctuation and signs, Chinese and Korean, and the
        // letters of formulas.
        '\0'..='\u{2ff}' | '\u{370}'..='\u{482}' | '\u{48a}'..='\u{590}' | '\u{1e00}'..='\u{20cf}'
        | '\u{2100}'..='\u{2bff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7a3}'
        | '\u{fb00}'..='\u{fb06}' | '\u{1d400}'..='\u{1d7ff}')
}

/// What to look for in texts (`folded`) to find `query`: each run of white space one space, none
/// at the ends. Two when it begins with a raised or lowered digit, which in a text may follow a
/// digit (10²) or not (x²). None when nothing of it is left, as of an accent alone.
pub fn needles(query: &str) -> Vec<String> {
    let query = composed(query);
    let mut needles = Vec::with_capacity(1);
    for after_number in [true, false] {
        let mut needle = String::with_capacity(query.len());
        fold_from(&query, after_number, |_, c| needle.push(c));
        let needle = needle.trim_matches(' ');
        if !needle.is_empty() && needles.iter().all(|n| n != needle) {
            needles.push(needle.to_string());
        }
    }
    needles
}

/// Gives `push` the characters of `text` (`composed`) folded, each run of white space as one
/// space (a PDF's text breaks lines where the page did), each with the byte of `text` it came
/// from.
pub fn folded(text: &str, push: impl FnMut(usize, char)) {
    fold_from(text, false, push);
}

/// `folded` for a `text` that follows a digit, or does not.
fn fold_from(text: &str, mut after_number: bool, mut push: impl FnMut(usize, char)) {
    let folds = &*FOLDS;
    let mut in_space = false;
    for (i, c) in text.char_indices() {
        folds.fold(c, &mut after_number, |f| {
            // U+FEFF, which some programs put between words, is one to a browser too.
            let space = f.is_whitespace() || f.is_control() || f == '\u{feff}';
            if !space {
                push(i, f);
            } else if !in_space {
                push(i, ' ');
            }
            in_space = space;
        });
    }
}

/// Puts `text` (`composed`) into `out` folded like `folded`, but for its white space, which it
/// leaves: faster, and enough to look for single words.
pub fn fold_words(text: &str, out: &mut String) {
    out.clear();
    let folds = &*FOLDS;
    let mut after_number = false;
    let mut rest = text;
    loop {
        // What most text is made of, all at once.
        let (ascii, others) = split_ascii(rest);
        if let Some(last) = ascii.bytes().next_back() {
            after_number = last.is_ascii_digit();
            let from = out.len();
            if ascii.contains('`') {
                out.push_str(&ascii.replace('`', "'"));
            } else {
                out.push_str(ascii);
            }
            out[from..].make_ascii_lowercase();
        }
        let Some(c) = others.chars().next() else {
            return;
        };
        folds.fold(c, &mut after_number, |f| out.push(f));
        rest = &others[c.len_utf8()..];
    }
}

/// Every character of the first plane folded: working it out takes too long to do it for each
/// letter of a library.
struct Folds(Vec<Fold>);

enum Fold {
    One(char),
    /// Several characters, or none.
    Other(Box<str>),
}

static FOLDS: LazyLock<Folds> = LazyLock::new(|| {
    let all = (0..=0xffff).map(|c| {
        let folded = char::from_u32(c).map(fold_one).unwrap_or_default();
        let mut chars = folded.chars();
        match (chars.next(), chars.next()) {
            (Some(one), None) => Fold::One(one),
            _ => Fold::Other(folded.into()),
        }
    });
    Folds(all.collect())
});

impl Folds {
    /// Gives `push` `c` folded. `after_number`: whether it follows an ordinary digit, or a
    /// raised or lowered one that does; kept from character to character.
    fn fold(&self, c: char, after_number: &mut bool, push: impl FnMut(char)) {
        if c.is_ascii() {
            *after_number = c.is_ascii_digit();
        } else if *after_number {
            // Ordinary digits would make another number of it: 10² is not 102.
            *after_number =
                matches!(c, '⁰' | '¹' | '²' | '³' | '⁴'..='⁹' | '⁺' | '⁻' | '₀'..='₉' | '₊' | '₋');
            if *after_number {
                return Some(c).into_iter().for_each(push);
            }
        }
        match self.0.get(c as usize) {
            Some(Fold::One(folded)) => Some(*folded).into_iter().for_each(push),
            Some(Fold::Other(folded)) => folded.chars().for_each(push),
            None => fold_one(c).chars().for_each(push),
        }
    }
}

/// `c` folded wherever it stands but after a digit (`fold`).
fn fold_one(c: char) -> String {
    let caseless = |c: char| c.to_uppercase().flat_map(char::to_lowercase);
    match c {
        // Letters with a mark that makes them another letter of their alphabet, and fractions,
        // which would say something else as ordinary digits: 3½ is not 31/2.
        'й' | 'ў' | 'ї' | 'ѓ' | 'ќ' | 'Й' | 'Ў' | 'Ї' | 'Ѓ' | 'Ќ' => {
            return caseless(c).collect();
        }
        '¼'..='¾' | '⅐'..='⅞' | '↉' => return c.to_string(),
        _ => {}
    }
    // Signs with several shapes, as the one a keyboard has. Some are kept for old standards alone
    // and are first made the ordinary one.
    let mut buffer = [0; 4];
    let ordinary = COMPOSED.normalize(c.encode_utf8(&mut buffer));
    let keyed = ordinary.chars().map(|c| match c {
        '\u{2018}' | '\u{2019}' | '\u{201b}' | '\u{2bc}' | '\u{2032}' | '\u{b4}' | '`' => '\'',
        '\u{201c}'..='\u{201f}' | '\u{ab}' | '\u{bb}' | '\u{2033}' => '"',
        '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
        c => c,
    });
    let keyed: String = keyed.collect();
    let apart = TAKEN_APART.normalize(&keyed);
    let mut folded = String::new();
    for c in apart.chars().filter(|c| !is_mark(*c)).flat_map(caseless) {
        match c {
            // Letters typed as another, that Unicode does not take apart.
            'ł' => folded.push('l'),
            'ø' => folded.push('o'),
            'đ' => folded.push('d'),
            'æ' => folded.push_str("ae"),
            'œ' => folded.push_str("oe"),
            'ς' => folded.push('σ'),
            c => folded.push(c),
        }
    }
    composed(&folded).into_owned()
}

/// A mark over or under a letter that can be left out when typing: accents, stress, arrows
/// and dots of formulas, the points of Hebrew and Arabic. Not a stroke through a sign (≠ is =
/// with one), nor what is part of the word: the vowel signs of Hindi or Thai, the voicing of
/// Japanese.
fn is_mark(c: char) -> bool {
    matches!(c,
        '\u{300}'..='\u{333}' | '\u{339}'..='\u{36f}' | '\u{591}'..='\u{5bd}' | '\u{5bf}'
        | '\u{5c1}' | '\u{5c2}' | '\u{5c4}' | '\u{5c5}' | '\u{5c7}' | '\u{64b}'..='\u{655}'
        | '\u{670}' | '\u{1ab0}'..='\u{1ace}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}' | '\u{20d1}'
        | '\u{20d4}'..='\u{20d7}' | '\u{20db}' | '\u{20dc}' | '\u{20e3}' | '\u{fe00}'..='\u{fe0f}'
        | '\u{fe20}'..='\u{fe2f}')
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    pub struct Fixture {
        folded: Vec<[String; 2]>,
        pub found: Vec<[String; 3]>,
        pub not_found: Vec<[String; 2]>,
    }

    pub fn fixture() -> Fixture {
        serde_json::from_str(include_str!("../../../docs/specs/search-text.json")).unwrap()
    }

    /// `text` folded, without the white space around it.
    fn needle(text: &str) -> String {
        let mut out = String::new();
        folded(&composed(text), |_, c| out.push(c));
        out.trim_matches(' ').to_string()
    }

    #[test]
    fn a_query_is_two_when_a_raised_digit_begins_it() {
        assert_eq!(needles("²  Qubits"), ["² qubits", "2 qubits"]);
        assert_eq!(needles("10²  Qubits"), ["10² qubits"]);
        assert!(needles("\u{301}").is_empty());
    }

    #[test]
    fn text_is_folded_as_the_web_ui_folds_it() {
        for [text, want] in &fixture().folded {
            assert_eq!(&needle(text), want, "{text}");
            // The quick way gives the same, but for white space.
            let mut words = String::new();
            fold_words(&composed(text), &mut words);
            assert_eq!(&needle(&words), want, "{text}");
        }
    }

    #[test]
    fn text_is_composed_whenever_that_changes_it_but_for_single_characters() {
        // Whatever can be the second half of a composed character, or changes places with
        // another mark, has to reach the normalizer.
        let apart = DecomposingNormalizer::new_nfd();
        for c in (0x80..=0x1ffff).filter_map(char::from_u32) {
            let parts = apart.normalize(c.encode_utf8(&mut [0; 4])).into_owned();
            if parts.chars().count() > 1 {
                let last = parts.chars().last().unwrap();
                assert!(may_join(last), "{last:?} of {c:?}");
                continue;
            }
            let with_a_mark_below = format!("{c}\u{334}");
            let parts = apart.normalize(&with_a_mark_below);
            assert!(may_join(c) || parts.ends_with('\u{334}'), "{c:?}");
        }
    }
}
