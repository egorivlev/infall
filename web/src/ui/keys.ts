// Which key a shortcut means, on any keyboard layout: what the key types comes first, and where another alphabet types
// something of its own there, the key's place does. Modifier keys are up to the caller, who must leave out Alt: AltGr
// (Ctrl + Alt) types letters of its own on many layouts.

type KeyLike = Pick<KeyboardEvent, 'key' | 'code'>

/**
 * Whether a key types a letter of another alphabet (vowel signs are such, and some keys type two letters). The names of
 * keys (`Enter`, `Dead`) are Latin.
 */
function otherAlphabet(key: string): boolean {
  return /^[\p{L}\p{M}]+$/u.test(key) && !/\p{Script=Latin}/u.test(key)
}

/**
 * The Latin letter of a key, small, or ''. A Cyrillic or Greek layout still has its Z where QWERTY has it. A sign in that
 * place is none: ⌘; on Dvorak is not ⌘Z.
 */
export function letter(e: KeyLike): string {
  if (e.key.length === 1 && /[a-z]/i.test(e.key)) return e.key.toLowerCase()
  const m = otherAlphabet(e.key) ? /^Key([A-Z])$/.exec(e.code ?? '') : null
  return m ? m[1]!.toLowerCase() : ''
}

/**
 * Whether a key is this sign, as the comma of ⌘, is: `sign(e, ',', 'Comma')`. By its place (`code`) only where another
 * alphabet has a letter: a Latin letter there is a shortcut of its own (⌘W, on Dvorak), and another sign means that the
 * layout has this one elsewhere.
 */
export function sign(e: KeyLike, char: string, code: string): boolean {
  return e.key === char || (e.code === code && otherAlphabet(e.key))
}
