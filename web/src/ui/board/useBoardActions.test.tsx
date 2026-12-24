import { act, cleanup, fireEvent, render, renderHook, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const submit = vi.fn<(ops: unknown[]) => Promise<void>>()
vi.mock('../../lib', async (importOriginal) => {
  const real = await importOriginal<typeof import('../../lib')>()
  return { ...real, board: { open: vi.fn(), close: vi.fn(), submit: (ops: unknown[]) => submit(ops) } }
})

const { ApiError, ops } = await import('../../lib')
const { FAILURE_MESSAGE, describeRemoval, offerIfGone, useBoardActions } = await import('./useBoardActions')
const { Toast } = await import('./Toast')
const { toasts } = await import('./toastStore')

async function flush() {
  await act(async () => {
    for (let i = 0; i < 5; i++) await Promise.resolve()
  })
}

beforeEach(() => {
  submit.mockReset()
  submit.mockResolvedValue(undefined)
})
afterEach(() => {
  cleanup()
  act(() => toasts.clear())
})

describe('useBoardActions', () => {
  it('deletes with one batch of removes and offers Undo, which restores the same items', async () => {
    render(<Toast />)
    const { result } = renderHook(() => useBoardActions())
    act(() =>
      result.current.removeWithUndo([
        { id: 'c1', kind: 'Card' },
        { id: 'k1', kind: 'Connection' },
      ]),
    )
    expect(submit).toHaveBeenCalledTimes(1)
    expect(submit).toHaveBeenCalledWith([ops.remove('c1'), ops.remove('k1')])
    await flush()

    const toast = screen.getByTestId('toast')
    expect(toast).toHaveTextContent('Deleted 1 Card and 1 Connection.')
    fireEvent.click(screen.getByRole('button', { name: 'Undo' }))
    await flush()
    expect(submit).toHaveBeenCalledTimes(2)
    expect(submit).toHaveBeenLastCalledWith([ops.restore('c1'), ops.restore('k1')])
    expect(screen.queryByTestId('toast')).toBeNull()
  })

  it('removes the Undo offer after 6 seconds', async () => {
    vi.useFakeTimers()
    try {
      render(<Toast />)
      const { result } = renderHook(() => useBoardActions())
      act(() => result.current.removeWithUndo([{ id: 'f1', kind: 'Frame' }]))
      expect(screen.getByTestId('toast')).toHaveTextContent('Deleted 1 Frame.')
      act(() => vi.advanceTimersByTime(5999))
      expect(screen.getByTestId('toast')).toBeInTheDocument()
      act(() => vi.advanceTimersByTime(1))
      expect(screen.queryByTestId('toast')).toBeNull()
    } finally {
      vi.useRealTimers()
    }
  })

  it('raises the failure toast, with the server message as its title, when a submit is rejected', async () => {
    submit.mockRejectedValueOnce(new ApiError(409, 'rejected', 'Card c9 does not exist', null))
    render(<Toast />)
    const { result } = renderHook(() => useBoardActions())
    let ok: boolean | undefined
    await act(async () => {
      ok = await result.current.submit([ops.setStatus('c9', 'reading')])
    })
    expect(ok).toBe(false)
    const toast = screen.getByTestId('toast')
    expect(toast).toHaveTextContent(FAILURE_MESSAGE)
    expect(toast).toHaveAttribute('title', 'Card c9 does not exist')
  })

  it('splits a batch larger than the sync limit', async () => {
    const { result } = renderHook(() => useBoardActions())
    const many = Array.from({ length: 150 }, (_, i) => ops.move(`c${i}`, i, i)).flat()
    await act(async () => {
      await result.current.submit(many)
    })
    expect(submit.mock.calls.map((c) => c[0].length)).toEqual([200, 100])
  })

  it('describes mixed removals in plain words', () => {
    expect(
      describeRemoval([
        { id: 'a', kind: 'Card' },
        { id: 'b', kind: 'Card' },
        { id: 'c', kind: 'Frame' },
        { id: 'd', kind: 'Connection' },
      ]),
    ).toBe('Deleted 2 Cards, 1 Frame and 1 Connection.')
  })
})

describe('the failure toast says what went wrong', () => {
  it.each([
    [new ApiError(0, 'network', 'Cannot reach the server.'), 'Infall could not reach the server, so that Change was not saved.'],
    [new ApiError(409, 'rejected', 'no such Card'), 'That Change could not be applied — the Board was updated meanwhile.'],
    [new ApiError(400, 'bad_request', 'A title is at most 100000 characters.'), 'That Change was not saved. A title is at most 100000 characters.'],
    [new ApiError(500, 'http_500', 'Request failed (500).'), 'That Change was not saved. Try again in a moment.'],
  ])('%s', async (error, sentence) => {
    submit.mockRejectedValueOnce(error)
    render(<Toast />)
    const { result } = renderHook(() => useBoardActions())
    await act(async () => {
      await result.current.submit([ops.setStatus('c1', 'reading')])
    })
    expect(screen.getByTestId('toast')).toHaveTextContent(sentence)
  })

  it('copies the typed words of a toast that offers them', async () => {
    const writeText = vi.fn(async () => {})
    vi.stubGlobal('navigator', { clipboard: { writeText } })
    render(<Toast />)
    act(() => void toasts.show({ message: 'x', text: 'my words' }))
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Copy' }))
    })
    expect(writeText).toHaveBeenCalledWith('my words')
    vi.unstubAllGlobals()
  })
})

describe('the Board closed before the server answered', () => {
  const closed = () => new ApiError(0, 'closed', 'The Board was closed.')

  it('offers typed words, and says nothing about other Changes', async () => {
    render(<Toast />)
    const { result } = renderHook(() => useBoardActions())
    submit.mockRejectedValueOnce(closed())
    await act(async () => {
      await result.current.submit([ops.setStatus('c1', 'reading')])
    })
    expect(screen.queryByTestId('toast')).toBeNull()

    const restore = vi.fn(() => true)
    submit.mockRejectedValueOnce(closed())
    await act(async () => {
      await result.current.submit([ops.setText('c1', 'title', 'w')], undefined, { field: 'title:c1', text: 'w', restore })
    })
    expect(restore).not.toHaveBeenCalled()
    expect(screen.getByRole('textbox', { name: 'What you typed' })).toHaveValue('w')
  })
})

describe('copying by hand, where the Clipboard cannot be used', () => {
  it.each([
    ['MacIntel', 'Press ⌘C to copy'],
    ['Win32', 'Press Ctrl+C to copy'],
    ['Linux x86_64', 'Press Ctrl+C to copy'],
  ])('%s: names its own key', async (platform, label) => {
    vi.stubGlobal('navigator', { platform, clipboard: { writeText: async () => Promise.reject(new Error('no')) } })
    render(<Toast />)
    act(() => void toasts.show({ message: 'x', text: 'my words' }))
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Copy' }))
    })
    expect(screen.getByRole('button', { name: label })).toBeInTheDocument()
    vi.unstubAllGlobals()
  })
})

describe('the words of an editor that is gone', () => {
  const later = () => act(() => new Promise<void>((done) => setTimeout(done, 5)))

  it('are offered once, also when it was drawn again just before (StrictMode), and not while it is there', async () => {
    render(<Toast />)
    const editor = document.body.appendChild(document.createElement('input'))
    offerIfGone(editor, 'my words')
    await later()
    expect(screen.queryByTestId('toast')).toBeNull()
    offerIfGone(editor, 'my words') // drawn again
    editor.remove()
    offerIfGone(editor, 'my words') // gone
    await later()
    expect(screen.getAllByRole('textbox', { name: 'What you typed' })).toHaveLength(1)
  })
})

describe('several toasts that hold typed words', () => {
  const three = () => {
    render(<Toast />)
    act(() => {
      for (const n of [1, 2, 3]) toasts.show({ message: `failed ${n}`, text: `words ${n}` })
    })
  }
  const texts = () => screen.getAllByRole<HTMLTextAreaElement>('textbox', { name: 'What you typed' }).map((f) => f.value)

  it('are gathered in one box with a count, newest first, every one of them there', () => {
    three()
    const box = screen.getByRole('group', { name: '3 texts were not saved' })
    expect(box.querySelectorAll('[data-testid="toast"]')).toHaveLength(3)
    expect(texts()).toEqual(['words 3', 'words 2', 'words 1'])
  })

  const dismiss = async (i: number) => {
    const button = screen.getAllByRole('button', { name: 'Dismiss' })[i]!
    button.focus()
    await act(async () => {
      fireEvent.click(button)
    })
  }

  it('dismissing moves the keyboard to the next one, then back to where it was before', async () => {
    render(<button type="button">Before</button>)
    three()
    const before = screen.getByRole('button', { name: 'Before' })
    before.focus()
    screen.getAllByRole('button', { name: 'Dismiss' })[0]!.focus()
    await dismiss(0)
    expect(screen.getAllByRole('button', { name: 'Dismiss' })[0]).toHaveFocus()
    expect(texts()).toEqual(['words 2', 'words 1'])
    await dismiss(0)
    await dismiss(0)
    expect(before).toHaveFocus()
  })

  it('with nowhere to go back to, the keyboard goes to the main area', async () => {
    render(<main />)
    render(<Toast />)
    act(() => void toasts.show({ message: 'x', text: 'w' }))
    await dismiss(0)
    expect(screen.getByRole('main')).toHaveFocus()
  })
})
