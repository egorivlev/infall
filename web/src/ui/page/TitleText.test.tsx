import { cleanup, render } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'
import { splitTitleMath } from './markdown'
import { cardTitleText, isUntitled } from './cardTitle'
import { TitleText } from './TitleText'

afterEach(cleanup)

describe('splitTitleMath', () => {
  it('has nothing to do for a title without a dollar sign', () => {
    expect(splitTitleMath('Surface code basics')).toBeNull()
  })

  it('cuts inline math out of the text around it', () => {
    expect(splitTitleMath('Softmax on $\\Delta_n^\\circ$ now')).toEqual(['Softmax on ', { tex: '\\Delta_n^\\circ' }, ' now'])
  })

  it('reads prices as money and \\$ as a dollar sign, as a Page does', () => {
    expect(splitTitleMath('Costs $5 and $10')).toEqual(['Costs $5 and $10'])
    expect(splitTitleMath('Costs \\$5')).toEqual(['Costs $5'])
    expect(splitTitleMath('$$x$$')).toEqual(['$$x$$'])
  })

  it('reads \\\\ as one backslash before a formula, as a Page does', () => {
    expect(splitTitleMath('a \\\\$x$')).toEqual(['a \\', { tex: 'x' }])
  })
})

describe('TitleText', () => {
  it('draws $x^2$ as a formula', () => {
    const { container } = render(<TitleText title="Square $x^2$ here" />)
    expect(container.querySelector('.katex')).not.toBeNull()
    expect(container.textContent).toContain('Square ')
    expect(container.textContent).toContain(' here')
  })

  it('leaves a plain title as plain text, with no KaTeX', () => {
    const { container } = render(<TitleText title="Plain title" />)
    expect(container.innerHTML).toBe('Plain title')
  })

  it('leaves money as text', () => {
    const { container } = render(<TitleText title="Pay $5 or $10" />)
    expect(container.querySelector('.katex')).toBeNull()
    expect(container.textContent).toBe('Pay $5 or $10')
  })

  it('shows an escaped dollar sign as text', () => {
    const { container } = render(<TitleText title={'Only \\$5'} />)
    expect(container.querySelector('.katex')).toBeNull()
    expect(container.textContent).toBe('Only $5')
  })
})

describe('TitleText: an empty title', () => {
  it('reads "Untitled" for an empty title and for one of only spaces', () => {
    expect(render(<TitleText title="" />).container.textContent).toBe('Untitled')
    cleanup()
    expect(render(<TitleText title="   " />).container.textContent).toBe('Untitled')
  })

  it('shows a title trimmed', () => {
    expect(render(<TitleText title="  Plain title " />).container.innerHTML).toBe('Plain title')
  })
})

describe('cardTitleText', () => {
  it('is the plain text of a Card’s title, "Untitled" when there is none', () => {
    expect(cardTitleText(' Softmax on $x^2$ ')).toBe('Softmax on $x^2$')
    expect(cardTitleText('')).toBe('Untitled')
    expect(cardTitleText('  ')).toBe('Untitled')
    expect(isUntitled(' ')).toBe(true)
    expect(isUntitled('a')).toBe(false)
  })
})
