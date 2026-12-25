import { StrictMode } from 'react'
import type { ReactNode } from 'react'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { InlineText } from './InlineText'
import { TextField } from './TextField'

afterEach(cleanup)

describe('InlineText', () => {
  // Regression: under StrictMode (development) the effect cleanup ran once on mount and left
  // the editor permanently "finished", so a typed title was silently dropped on Enter.
  it('commits what was typed when Enter is pressed, also under StrictMode', async () => {
    const onCommit = vi.fn()
    const onDone = vi.fn()
    render(
      <StrictMode>
        <InlineText initial="" confirm="enter" label="Card title" onCommit={onCommit} onDone={onDone} />
      </StrictMode>,
    )
    await userEvent.type(screen.getByLabelText('Card title'), 'Surface codes{Enter}')
    expect(onCommit).toHaveBeenCalledWith('Surface codes', 'Surface codes')
    expect(onDone).toHaveBeenCalledTimes(1)
  })

  it('does not commit on Escape', async () => {
    const onCommit = vi.fn()
    const onDone = vi.fn()
    render(<InlineText initial="A" confirm="enter" label="Card title" onCommit={onCommit} onDone={onDone} />)
    await userEvent.type(screen.getByLabelText('Card title'), 'B{Escape}')
    expect(onCommit).not.toHaveBeenCalled()
    expect(onDone).toHaveBeenCalledTimes(1)
  })
})

// Clicking in another window blurs the field too, which stays the page's active element.
describe('when the window loses the keyboard', () => {
  const FIELDS: [string, (onCommit: (text: string) => void) => ReactNode][] = [
    ['a title or a summary on the Board', (onCommit) => <InlineText initial="Old" confirm="enter" label="Words" onCommit={onCommit} onDone={vi.fn()} />],
    ['a field in the panel', (onCommit) => <TextField name="title:a" label="Words" value="Old" onCommit={onCommit} />],
  ]
  const start = (field: (typeof FIELDS)[number][1]) => {
    const onCommit = vi.fn()
    render(field((text) => onCommit(text)))
    const el = screen.getByLabelText<HTMLInputElement>('Words')
    act(() => el.focus())
    return { el, onCommit }
  }

  it.each(FIELDS)('%s that was emptied is not saved as empty until it is left', (_name, field) => {
    const { el, onCommit } = start(field)
    fireEvent.change(el, { target: { value: '' } })
    fireEvent.blur(el)
    expect(onCommit).not.toHaveBeenCalled()
    fireEvent.focus(el)
    expect(el).toHaveValue('')
    act(() => el.blur())
    expect(onCommit.mock.calls).toEqual([['']])
  })

  it('a title that has no words yet stays open too', () => {
    const [onCommit, onDone] = [vi.fn(), vi.fn()]
    render(<InlineText initial="" confirm="enter" label="Words" onCommit={onCommit} onDone={onDone} />)
    const el = screen.getByLabelText('Words')
    act(() => el.focus())
    fireEvent.blur(el)
    expect(onDone).not.toHaveBeenCalled()
    act(() => el.blur())
    expect(onDone).toHaveBeenCalledTimes(1)
  })

  it.each(FIELDS)('%s saves what was typed', (_name, field) => {
    const { el, onCommit } = start(field)
    fireEvent.change(el, { target: { value: 'New' } })
    fireEvent.blur(el)
    expect(onCommit.mock.calls).toEqual([['New']])
  })
})
