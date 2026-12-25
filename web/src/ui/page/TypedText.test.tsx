// A Member never loses typed text because sending it failed (ui/DESIGN.md, "Failures").
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { StrictMode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const fake = await vi.hoisted(async () => (await import('./testkit')).createFakePageLib())
vi.mock('../../lib', async (orig) => fake.module(await orig<typeof import('../../lib')>()))

const { ApiError, ops, pdfFiles } = await import('../../lib')
const { PagePanel } = await import('./PagePanel')
const { editLock } = await import('./lock')
const { toasts } = await import('../board/toastStore')
const { Toast } = await import('../board/Toast')
const { pagePanel, usePagePanel } = await import('../bridge')
const { MEI, block, card, run, source, visual } = await import('./testkit')

const { boardStore, pageStore, submit } = fake
const apply = submit.getMockImplementation()!

/** The next submit is applied at once, like any other, and rolled back when `fail` is called. */
function holdNext() {
  let fail!: (e?: unknown) => Promise<void>
  submit.mockImplementationOnce((batch) => {
    const before = { page: pageStore.getState(), board: boardStore.getState() }
    void apply(batch)
    return new Promise<void>((_, reject) => {
      fail = async (e = new ApiError(0, 'network', 'Cannot reach the server.')) => {
        await act(async () => {
          pageStore.setState(before.page, true)
          boardStore.setState(before.board, true)
          reject(e)
          await later()
        })
        await act(later)
      }
    })
  })
  return { fail: (e?: unknown) => fail(e) }
}
const later = () => new Promise<void>((done) => setTimeout(done, 5))

const UNREACHABLE = 'Infall could not reach the server, so that Change was not saved.'
const open = () =>
  render(
    <StrictMode>
      <PagePanel cardId="a" full={false} onClose={() => {}} />
    </StrictMode>,
  )
const row = (id: string) => within(screen.getByTestId(`block-${id}`))
const toast = () => screen.getByTestId('toast')
const offered = () => screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'What you typed' }).value

beforeEach(() => {
  fake.reset()
  submit.mockImplementation(apply)
  usePagePanel.setState({ cardId: 'a', full: false })
  boardStore.setState({ cards: [card('a', 'QRL on CartPole')] })
  pageStore.setState({
    blocks: [
      block('b1', 'a', '1', 'First paragraph'),
      visual('v1', 'a', '2', 'Bloch sphere', '<p>one</p>'),
      run('r1', 'a', '3', 'train.py', 'print(1)'),
    ],
    sources: [source('s1', { title: 'A paper', url: 'https://example.org/p' })],
    attachments: [{ id: 'at1', card: 'a', source: 's1' }],
  })
})
afterEach(async () => {
  cleanup()
  await act(later)
  act(() => {
    editLock.releaseNow()
    toasts.clear()
    pagePanel.close()
  })
})

const editBlock = () => {
  fireEvent.keyDown(row('b1').getByRole('group', { name: /Press Enter/ }), { key: 'Enter' })
  return row('b1').getByRole<HTMLTextAreaElement>('textbox', { name: 'Block 1, Markdown' })
}
const finishBlock = (value: string) => {
  const field = editBlock()
  fireEvent.input(field, { target: { value } })
  fireEvent.keyDown(field, { key: 'Enter', metaKey: true })
}

describe('a failed submit of typed text', () => {
  it('Block text: the editor closes at once, and opens again with exactly what was typed', async () => {
    open()
    const sent = holdNext()
    finishBlock('  Rewritten\n\n  by hand  ')
    expect(screen.queryByRole('textbox', { name: 'Block 1, Markdown' })).toBeNull()
    await sent.fail()
    expect(row('b1').getByRole('textbox', { name: 'Block 1, Markdown' })).toHaveValue('  Rewritten\n\n  by hand  ')
    expect(toast()).toHaveTextContent(`${UNREACHABLE} What you typed is back in the editor.`)
  })

  it('Block text: a Member already typing in it again is left alone, and the older words are offered', async () => {
    open()
    const sent = holdNext()
    finishBlock('First try')
    fireEvent.input(editBlock(), { target: { value: 'Typing something else' } })
    await sent.fail()
    expect(row('b1').getByRole('textbox', { name: 'Block 1, Markdown' })).toHaveValue('Typing something else')
    expect(offered()).toBe('First try')
    expect(toast()).toHaveTextContent('What you typed is below.')
  })

  it('a new Block whose creation failed: what was typed into its open editor is offered', async () => {
    open()
    const added = holdNext()
    fireEvent.click(screen.getByRole('button', { name: 'Add block at the end' }))
    fireEvent.click(screen.getByRole('menuitem', { name: /Text/ }))
    const field = screen.getByRole('textbox', { name: 'Block 4, Markdown' })
    fireEvent.input(field, { target: { value: 'A fresh thought' } })
    await added.fail()
    expect(screen.queryByRole('textbox', { name: 'Block 4, Markdown' })).toBeNull()
    expect(offered()).toBe('A fresh thought')
  })

  it('a Block removed by someone else: the toast with its words stays until dismissed', async () => {
    open()
    const sent = holdNext()
    finishBlock('Keep me')
    await sent.fail(new ApiError(409, 'rejected', 'Block is gone'))
    act(() => pageStore.setState({ blocks: [] }))
    await act(later)
    act(() => toasts.dismissNotices())
    expect(offered()).toBe('Keep me')
  })

  it('Visual: the editor opens again with the title and source, and Done sends them again', async () => {
    open()
    const sent = holdNext()
    fireEvent.click(row('v1').getByRole('button', { name: 'Edit' }))
    fireEvent.input(row('v1').getByRole('textbox', { name: 'Title' }), { target: { value: 'Sphere' } })
    fireEvent.input(row('v1').getByRole('textbox', { name: 'Source' }), { target: { value: '<p>two</p>' } })
    fireEvent.click(row('v1').getByRole('button', { name: 'Done' }))
    await sent.fail()
    expect(row('v1').getByRole('textbox', { name: 'Title' })).toHaveValue('Sphere')
    expect(row('v1').getByRole('textbox', { name: 'Source' })).toHaveValue('<p>two</p>')
    fireEvent.click(row('v1').getByRole('button', { name: 'Done' }))
    expect(submit).toHaveBeenCalledTimes(2)
    expect(submit.mock.calls[1]![0]).toEqual(submit.mock.calls[0]![0])
  })

  it('Run: the editor opens again with the name and code', async () => {
    open()
    const sent = holdNext()
    fireEvent.click(row('r1').getByRole('button', { name: 'Edit' }))
    fireEvent.input(row('r1').getByRole('textbox', { name: 'Code' }), { target: { value: 'print(2)\n' } })
    fireEvent.click(row('r1').getByRole('button', { name: 'Done' }))
    await sent.fail()
    expect(row('r1').getByRole('textbox', { name: 'Code' })).toHaveValue('print(2)\n')
    expect(row('r1').getByRole('textbox', { name: 'Name' })).toHaveValue('train.py')
  })

  it('Page title: the editor opens again', async () => {
    open()
    const sent = holdNext()
    fireEvent.click(screen.getByRole('button', { name: 'QRL on CartPole' }))
    const field = screen.getByRole('textbox', { name: 'Title' })
    fireEvent.input(field, { target: { value: 'QRL on Acrobot' } })
    fireEvent.keyDown(field, { key: 'Enter' })
    await sent.fail()
    expect(screen.getByRole('textbox', { name: 'Title' })).toHaveValue('QRL on Acrobot')
  })

  it('a restored editor does not take the keyboard from another field', async () => {
    open()
    const sent = holdNext()
    finishBlock('Words')
    fireEvent.click(screen.getByRole('button', { name: 'QRL on CartPole' }))
    const title = screen.getByRole('textbox', { name: 'Title' })
    expect(title).toHaveFocus()
    await sent.fail()
    expect(row('b1').getByRole('textbox', { name: 'Block 1, Markdown' })).toHaveValue('Words')
    expect(title).toHaveFocus()
  })

  it('Source form: opens again as it was filled in', async () => {
    open()
    const sent = holdNext()
    fireEvent.click(screen.getByRole('button', { name: '+ Add Source' }))
    fireEvent.change(screen.getByLabelText('URL or DOI'), { target: { value: 'https://example.org/q' } })
    fireEvent.change(screen.getByLabelText('Title'), { target: { value: 'Another paper' } })
    fireEvent.click(screen.getByRole('button', { name: 'Add Source' }))
    expect(screen.queryByRole('form')).toBeNull()
    await sent.fail()
    const form = within(screen.getByRole('form', { name: 'Add Source' }))
    expect(form.getByLabelText('URL or DOI')).toHaveValue('https://example.org/q')
    expect(form.getByLabelText('Title')).toHaveValue('Another paper')
  })

  it('Source form restored while a PDF was being fetched: the fetch is offered again', async () => {
    fake.lookupSource.mockResolvedValue({ title: 'T', authors: 'A', year: '2021', url: 'https://arxiv.org/abs/2103.15084', doi: null })
    const fetching = vi.spyOn(pdfFiles, 'fetchArxiv').mockReturnValue(new Promise(() => {}))
    open()
    const sent = holdNext()
    fireEvent.click(screen.getByRole('button', { name: '+ Add Source' }))
    fireEvent.change(screen.getByLabelText('URL or DOI'), { target: { value: 'arXiv:2103.15084' } })
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Look up' }))
    })
    fireEvent.click(screen.getByRole('button', { name: 'Fetch the PDF from arXiv' }))
    fireEvent.click(screen.getByRole('button', { name: 'Add Source' }))
    await sent.fail()
    expect(screen.getByRole('button', { name: 'Fetch the PDF from arXiv' })).not.toHaveAttribute('aria-disabled')
    fetching.mockRestore()
  })

  it('Source form in use again: the older words are offered instead', async () => {
    open()
    const sent = holdNext()
    fireEvent.click(screen.getByRole('button', { name: 'Edit Source: A paper' }))
    fireEvent.change(screen.getByLabelText('Title'), { target: { value: 'A better title' } })
    fireEvent.click(screen.getByRole('button', { name: 'Update Source' }))
    fireEvent.click(screen.getByRole('button', { name: '+ Add Source' }))
    await sent.fail()
    expect(screen.getByRole('form', { name: 'Add Source' })).toBeInTheDocument()
    expect(offered()).toBe('https://example.org/p\nA better title')
  })
})

describe('words put back into an editor of the Page, which then goes away', () => {
  it.each([
    ['+ Add Source', 'Edit Source: A paper'],
    ['Edit Source: A paper', '+ Add Source'],
  ])('Source form (%s): offered when another form opens (%s)', async (first, second) => {
    open()
    const sent = holdNext()
    fireEvent.click(screen.getByRole('button', { name: first }))
    fireEvent.change(screen.getByLabelText('URL or DOI'), { target: { value: 'https://example.org/q' } })
    fireEvent.change(screen.getByLabelText('Title'), { target: { value: 'Put back' } })
    fireEvent.click(screen.getByRole('button', { name: /^(Add|Update) Source$/ }))
    await sent.fail()
    expect(screen.getByLabelText('Title')).toHaveValue('Put back')
    expect(screen.queryByRole('textbox', { name: 'What you typed' })).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: second }))
    await act(later)
    expect(offered()).toBe('https://example.org/q\nPut back')
  })

  it.each(['Esc', 'Cancel'])('Source form put back after a failed save: %s offers the words, which were never saved', async (way) => {
    open()
    const sent = holdNext()
    fireEvent.click(screen.getByRole('button', { name: 'Edit Source: A paper' }))
    fireEvent.change(screen.getByLabelText('Title'), { target: { value: 'Put back' } })
    fireEvent.click(screen.getByRole('button', { name: 'Update Source' }))
    await sent.fail()
    if (way === 'Esc') fireEvent.keyDown(screen.getByLabelText('Title'), { key: 'Escape' })
    else fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    await act(later)
    expect(screen.queryByLabelText('URL or DOI')).toBeNull()
    expect(offered()).toContain('Put back')
  })

  it('Block text and the title, without the keyboard: offered when the Page closes', async () => {
    const view = open()
    const title = holdNext()
    fireEvent.click(screen.getByRole('button', { name: 'QRL on CartPole' }))
    fireEvent.input(screen.getByRole('textbox', { name: 'Title' }), { target: { value: 'Title put back' } })
    fireEvent.keyDown(screen.getByRole('textbox', { name: 'Title' }), { key: 'Enter' })
    const other = document.body.appendChild(document.createElement('input'))
    other.focus()
    await title.fail()
    const text = holdNext()
    finishBlock('Block put back')
    await act(later)
    other.focus()
    await text.fail()
    expect(other).toHaveFocus()
    view.unmount()
    other.remove()
    await act(later)
    render(<Toast />)
    expect(screen.getAllByRole<HTMLTextAreaElement>('textbox', { name: 'What you typed' }).map((f) => f.value).sort()).toEqual(['Block put back', 'Title put back'])
  })
})

describe('an editor of the Page that opens again', () => {
  const fail = async (start: () => void) => {
    const sent = holdNext()
    start()
    await sent.fail()
  }
  const title = () => {
    fireEvent.click(screen.getByRole('button', { name: 'QRL on CartPole' }))
    const field = screen.getByRole('textbox', { name: 'Title' })
    fireEvent.input(field, { target: { value: 'Put back' } })
    fireEvent.keyDown(field, { key: 'Enter' })
  }
  const visual = () => {
    fireEvent.click(row('v1').getByRole('button', { name: 'Edit' }))
    fireEvent.input(row('v1').getByRole('textbox', { name: 'Source' }), { target: { value: 'Put back' } })
    fireEvent.click(row('v1').getByRole('button', { name: 'Done' }))
  }
  const runCode = () => {
    fireEvent.click(row('r1').getByRole('button', { name: 'Edit' }))
    fireEvent.input(row('r1').getByRole('textbox', { name: 'Code' }), { target: { value: 'Put back' } })
    fireEvent.click(row('r1').getByRole('button', { name: 'Done' }))
  }
  const sourceForm = () => {
    fireEvent.click(screen.getByRole('button', { name: 'Edit Source: A paper' }))
    fireEvent.change(screen.getByLabelText('Title'), { target: { value: 'Put back' } })
    fireEvent.click(screen.getByRole('button', { name: 'Update Source' }))
  }
  const editors = (): HTMLElement[] => screen.getAllByRole('textbox', { name: /^(Title|Source|Code|Name|URL or DOI|Block 1, Markdown)$/ })
  const KINDS: [string, () => void][] = [
    ['Block text', () => finishBlock('Put back')],
    ['title', title],
    ['Visual', visual],
    ['Run', runCode],
    ['Source form', sourceForm],
  ]

  it.each(KINDS)('%s: a button keeps the keyboard', async (_kind, start) => {
    open()
    await fail(() => {
      start()
      act(() => screen.getByRole('button', { name: 'Close Page' }).focus())
    })
    expect(editors().length).toBeGreaterThan(0)
    expect(screen.getByRole('button', { name: 'Close Page' })).toHaveFocus()
  })

  it.each(KINDS)('%s: takes the keyboard when nothing has it', async (_kind, start) => {
    open()
    await fail(() => {
      start()
      act(() => (document.activeElement as HTMLElement).blur())
    })
    expect(editors()).toContain(document.activeElement)
  })

  it.each(KINDS.slice(0, 4))('%s: Esc closes it and offers the words, which were never saved', async (_kind, start) => {
    open()
    await fail(start)
    fireEvent.keyDown(editors()[0]!, { key: 'Escape' })
    await act(later)
    expect(offered()).toBe('Put back')
    expect(submit).toHaveBeenCalledTimes(1)
  })
})

describe('an editor open while someone else changes the same words', () => {
  const theyChange = (id: string, change: object) =>
    act(() => pageStore.setState((s) => ({ blocks: s.blocks.map((b) => (b.id === id ? { ...b, ...change } : b)) })))
  const theyChangeSource = (change: object) =>
    act(() => pageStore.setState((s) => ({ sources: s.sources.map((x) => ({ ...x, ...change })) })))
  const sent = () => submit.mock.calls.flatMap((c) => c[0])

  it('Page title: left without typing, it sends nothing', () => {
    open()
    fireEvent.click(screen.getByRole('button', { name: 'QRL on CartPole' }))
    act(() => boardStore.setState({ cards: [card('a', 'Renamed by Mei')] }))
    fireEvent.keyDown(screen.getByRole('textbox', { name: 'Title' }), { key: 'Enter' })
    expect(submit).not.toHaveBeenCalled()
  })

  it.each([
    ['rewritten', 'First paragraph', 'Rewritten by Mei'],
    ['emptied', 'First paragraph', ''],
    ['written into an empty Block', '', 'Written by Mei'],
    ['untouched, with the line ends of another system', 'One\r\nTwo', 'One\r\nTwo'],
  ])('Block text (%s): left without typing, it sends nothing', (_how, before, after) => {
    pageStore.setState({ blocks: [block('b1', 'a', '1', before)] })
    open()
    const field = editBlock()
    theyChange('b1', { text: after })
    fireEvent.keyDown(field, { key: 'Enter', metaKey: true })
    expect(submit).not.toHaveBeenCalled()
  })

  it('an empty Block left empty is still removed', () => {
    pageStore.setState({ blocks: [block('b1', 'a', '1', '')] })
    open()
    fireEvent.keyDown(editBlock(), { key: 'Enter', metaKey: true })
    expect(sent()).toEqual([ops.remove('b1')])
  })

  describe('when the window loses the keyboard', () => {
    // The field stays the page's active element then, and still gets a blur.
    const leaveWindow = (field: HTMLElement) => {
      expect(field).toHaveFocus()
      fireEvent.blur(field)
    }

    it('a Block that was emptied stays, open, and takes what is typed after', () => {
      open()
      const field = editBlock()
      fireEvent.change(field, { target: { value: '' } })
      leaveWindow(field)
      expect(submit).not.toHaveBeenCalled()
      expect(field).toBeInTheDocument()
      fireEvent.change(field, { target: { value: 'Copied from over there' } })
      act(() => field.blur())
      expect(sent()).toEqual([ops.setBlockText('b1', 'Copied from over there')])
    })

    it('so does a new one that is still empty, until it is left', () => {
      pageStore.setState({ blocks: [block('b1', 'a', '1', '')] })
      open()
      const field = editBlock()
      leaveWindow(field)
      expect(submit).not.toHaveBeenCalled()
      act(() => field.blur())
      expect(sent()).toEqual([ops.remove('b1')])
    })

    it('an emptied Block is removed when it is left in the page, with Undo', () => {
      open()
      const field = editBlock()
      fireEvent.change(field, { target: { value: '' } })
      leaveWindow(field)
      act(() => field.blur())
      expect(sent()).toEqual([ops.remove('b1')])
      expect(toast()).toHaveTextContent('Undo')
    })

    it('what was typed is saved', () => {
      open()
      const field = editBlock()
      fireEvent.change(field, { target: { value: 'Rewritten' } })
      leaveWindow(field)
      expect(sent()).toEqual([ops.setBlockText('b1', 'Rewritten')])
    })
  })

  it('Visual: Done without typing sends nothing', () => {
    pageStore.setState({ blocks: [visual('v1', 'a', '2', 'Bloch  sphere', '<p>one</p>\r\n<p>two</p>')] })
    open()
    fireEvent.click(row('v1').getByRole('button', { name: 'Edit' }))
    theyChange('v1', { title: 'Sphere by Mei', text: '<p>by Mei</p>' })
    fireEvent.click(row('v1').getByRole('button', { name: 'Done' }))
    expect(submit).not.toHaveBeenCalled()
  })

  it('Run: Done without typing sends nothing, also with an environment its language does not take', () => {
    pageStore.setState({
      blocks: [{ ...run('r1', 'a', '3', 'train  it.jl', 'a = 1\r\nb = 2'), run: { result: null, broken: false, lang: 'julia', env: 'qrl' } }],
    })
    open()
    fireEvent.click(row('r1').getByRole('button', { name: 'Edit' }))
    theyChange('r1', { title: 'by Mei', text: 'c = 3' })
    fireEvent.click(row('r1').getByRole('button', { name: 'Done' }))
    expect(submit).not.toHaveBeenCalled()
  })

  it('Source form: only the fields typed in are sent', () => {
    open()
    fireEvent.click(screen.getByRole('button', { name: 'Edit Source: A paper' }))
    theyChangeSource({ url: 'https://example.org/mei', authors: 'Mei Tanaka', year: '2026' })
    fireEvent.change(screen.getByLabelText('Title'), { target: { value: 'A better title' } })
    fireEvent.click(screen.getByRole('button', { name: 'Update Source' }))
    expect(sent()).toEqual([ops.setSourceField('s1', 'title', 'A better title')])
  })

  it('Source form put back after a failure: what was typed counts as typed, the other fields show what is there now', async () => {
    open()
    let fail!: () => void
    submit.mockImplementationOnce(() => new Promise<void>((_, reject) => (fail = () => reject(new ApiError(0, 'network', 'Cannot reach the server.')))))
    fireEvent.click(screen.getByRole('button', { name: 'Edit Source: A paper' }))
    fireEvent.change(screen.getByLabelText('Title'), { target: { value: 'A better title' } })
    fireEvent.click(screen.getByRole('button', { name: 'Update Source' }))
    theyChangeSource({ title: 'Mei’s title', authors: 'Mei Tanaka' })
    await act(async () => {
      fail()
      await later()
    })
    await act(later)
    expect(screen.getByLabelText('Title')).toHaveValue('A better title')
    expect(screen.getByLabelText('Authors')).toHaveValue('Mei Tanaka')
    submit.mockClear()
    fireEvent.click(screen.getByRole('button', { name: 'Update Source' }))
    expect(sent()).toEqual([ops.setSourceField('s1', 'title', 'A better title')])
  })
})

describe('an editor open when the Page turns read-only', () => {
  const MEI_HAS_IT = { a: { member: MEI, memberId: 'mei', since: 0 } }
  const takeLock = async () => {
    act(() => pageStore.setState({ editors: MEI_HAS_IT }))
    await act(later)
  }
  const LOCKED = 'Mei is editing this Page now, so what you were typing was not saved. What you typed is below.'
  const offers = () => screen.queryAllByRole<HTMLTextAreaElement>('textbox', { name: 'What you typed' }).map((f) => f.value)

  it('Block, Visual, Run, title and Source form: each offers its words, and nothing reopens when the lock comes back', async () => {
    open()
    fireEvent.click(row('v1').getByRole('button', { name: 'Edit' }))
    fireEvent.input(row('v1').getByRole('textbox', { name: 'Source' }), { target: { value: '<p>visual words</p>' } })
    fireEvent.click(row('r1').getByRole('button', { name: 'Edit' }))
    fireEvent.input(row('r1').getByRole('textbox', { name: 'Code' }), { target: { value: 'run_words()' } })
    fireEvent.click(screen.getByRole('button', { name: '+ Add Source' }))
    fireEvent.change(within(screen.getByRole('form', { name: 'Add Source' })).getByLabelText('Title'), { target: { value: 'source words' } })
    // Last: a text Block finishes when the keyboard leaves it, the others wait for Done.
    fireEvent.input(editBlock(), { target: { value: 'block words' } })
    await takeLock()
    expect(offers().sort()).toEqual(['<p>visual words</p>', 'block words', 'run_words()', 'source words'])
    expect(screen.getAllByTestId('toast')[0]).toHaveTextContent(LOCKED)
    act(() => pageStore.setState({ editors: {} }))
    await act(later)
    expect(screen.queryByRole('form')).toBeNull()
    expect(screen.queryByRole('textbox', { name: /Markdown|Source|Code/ })).toBeNull()
    expect(submit).not.toHaveBeenCalled()
  })

  it('the Page title', async () => {
    open()
    fireEvent.click(screen.getByRole('button', { name: 'QRL on CartPole' }))
    fireEvent.input(screen.getByRole('textbox', { name: 'Title' }), { target: { value: 'title words' } })
    await takeLock()
    expect(offers()).toEqual(['title words'])
    expect(toast()).toHaveTextContent(LOCKED)
  })

  it('a Page read-only for another reason says so', async () => {
    open()
    fireEvent.input(editBlock(), { target: { value: 'block words' } })
    act(() => boardStore.setState({ readOnly: true }))
    await act(later)
    expect(toast()).toHaveTextContent('This Page is read-only now, so what you were typing was not saved.')
  })

  it('a typed language id alone is offered too', async () => {
    open()
    fireEvent.click(row('r1').getByRole('button', { name: 'Edit' }))
    fireEvent.change(row('r1').getByRole('combobox', { name: 'Language' }), { target: { value: 'other' } })
    fireEvent.change(row('r1').getByRole('textbox', { name: 'Language id' }), { target: { value: 'haskell' } })
    await takeLock()
    expect(offers()).toEqual(['haskell'])
  })

  it('says nothing for editors in which nothing was changed', async () => {
    open()
    editBlock()
    fireEvent.click(row('v1').getByRole('button', { name: 'Edit' }))
    fireEvent.click(row('r1').getByRole('button', { name: 'Edit' }))
    fireEvent.click(screen.getByRole('button', { name: 'Edit Source: A paper' }))
    await takeLock()
    act(() => pageStore.setState({ editors: {} }))
    fireEvent.click(screen.getByRole('button', { name: 'QRL on CartPole' }))
    await takeLock()
    expect(screen.queryByTestId('toast')).toBeNull()
  })
})
