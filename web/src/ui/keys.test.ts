import { describe, expect, it } from 'vitest'
import { letter, sign } from './keys'

describe('letter', () => {
  it('is what the key types, wherever it is', () => {
    expect(letter({ key: 'f', code: 'KeyF' })).toBe('f')
    expect(letter({ key: 'F', code: 'KeyF' })).toBe('f')
    expect(letter({ key: 'a', code: 'KeyQ' })).toBe('a') // AZERTY
    expect(letter({ key: 'r', code: 'KeyO' })).toBe('r') // Dvorak
  })

  it('goes by the place of the key where the layout has no Latin letter', () => {
    expect(letter({ key: 'а', code: 'KeyF' })).toBe('f') // Russian
    expect(letter({ key: 'ν', code: 'KeyN' })).toBe('n') // Greek
    expect(letter({ key: 'ो', code: 'KeyA' })).toBe('a') // Hindi: a vowel sign
    expect(letter({ key: 'لا', code: 'KeyB' })).toBe('b') // Arabic: two letters on one key
  })

  it('is none for a key that is no letter', () => {
    expect(letter({ key: 'Enter', code: 'Enter' })).toBe('')
    expect(letter({ key: ',', code: 'Comma' })).toBe('')
    expect(letter({ key: '1', code: '' })).toBe('')
    expect(letter({ key: ';', code: 'KeyZ' })).toBe('') // Dvorak: ⌘; is not Undo
    expect(letter({ key: ',', code: 'KeyM' })).toBe('') // AZERTY
    expect(letter({ key: 'Dead', code: 'KeyN' })).toBe('')
  })

  it('is none for a Latin letter outside a–z: it is a letter of its own there', () => {
    expect(letter({ key: 'ı', code: 'KeyI' })).toBe('') // Turkish, which has its i elsewhere
  })
})

describe('sign', () => {
  const comma = (key: string, code: string) => sign({ key, code }, ',', 'Comma')

  it('is what the key types, wherever it is', () => {
    expect(comma(',', 'Comma')).toBe(true)
    expect(comma(',', 'KeyM')).toBe(true) // AZERTY
    expect(comma(',', 'Quote')).toBe(true) // Hebrew
  })

  it('goes by the place of the key where another alphabet has a letter there', () => {
    expect(comma('б', 'Comma')).toBe(true) // Russian
    expect(comma('б', 'KeyF')).toBe(false)
  })

  it('leaves a Latin letter or another sign in that place what it is', () => {
    expect(comma('w', 'Comma')).toBe(false) // Dvorak: ⌘W closes the window
    expect(comma(';', 'Comma')).toBe(false) // AZERTY has its comma elsewhere
    expect(comma('Dead', 'Comma')).toBe(false)
  })
})
