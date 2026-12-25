// M18: the Comments section of a Page, against the real data layer and the fake server.
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { board } from '../../../lib'
import { commentsInternal } from '../../../lib/comments'
import { membersStore } from '../../../lib/people'
import { sessionStore } from '../../../lib/session-store'
import { FakeServer, FakeSocket, GUEST, ME, OTHER, settle } from '../../../lib/testing'
import type { Member } from '../../../lib'
import { workspace, workspaceStore } from '../../../lib/workspace'
import { toasts, useToasts } from '../../board/toastStore'
import { pagePanel } from '../../bridge'
import { clearSigningOut, noteSigningOut } from '../../shell/sessionEnd'
import { Comments } from './Comments'

const ANA: Member = { ...OTHER, name: 'Ana Ruiz' }
const BEN: Member = { id: 'ben', name: 'Ben Okafor', role: 'member', color: '#333' }
let server: FakeServer
let ws: FakeSocket

async function flush() {
  await act(async () => settle())
}

const sent = () => server.requests.filter((r) => r.method !== 'GET' && (r.path.startsWith('/api/cards/') || r.path.startsWith('/api/comments')))

beforeEach(async () => {
  server = new FakeServer()
  server.members = [ME, ANA, BEN, GUEST]
  server.now = Date.now()
  FakeSocket.all = []
  vi.stubGlobal('fetch', server.fetch)
  vi.stubGlobal('WebSocket', FakeSocket)
  sessionStore.setState({ status: 'signed_out' }, true)
  sessionStore.setState({ status: 'signed_in', member: ME }, true)
  membersStore.setState({ members: [ME, ANA, BEN, GUEST] })
  commentsInternal.reset()
  await act(async () => board.open())
  ws = FakeSocket.last()
  ws.open()
  ws.receive({ type: 'subscribed', branch: 'main-id', seq: server.seq })
  await flush()
})

afterEach(() => {
  cleanup()
  noteSigningOut() // nothing written in one test is there in the next
  act(() => sessionStore.setState({ status: 'signed_out' }, true))
  clearSigningOut()
  act(() => toasts.clear())
  board.close()
  act(() => pagePanel.close())
  act(() => sessionStore.setState({ status: 'signed_out' }, true))
  vi.unstubAllGlobals()
})

const section = () => within(screen.getByTestId('page-comments'))
const options = () => screen.getAllByRole('option').map((o) => o.lastElementChild?.textContent)

describe('the thread', () => {
  it('shows author, time, the text with inline Markdown and the mentions, and "edited"', async () => {
    server.addComment('c1', 'Is **this** tight, @Me? See $x^2$.', [ME.id], ANA.id)
    const edited = server.addComment('c1', 'Second thought', [], BEN.id)
    server.comments[1] = { ...server.comments[1]!, id: edited.id, edited_at: server.now }
    render(<Comments card="c1" />)
    await flush()
    expect(section().getByRole('heading', { name: 'Comments · 2' })).toBeInTheDocument()
    const first = section().getAllByRole('listitem')[0]!
    expect(within(first).getByText('Ana Ruiz')).toBeInTheDocument()
    expect(within(first).getByText('this').tagName).toBe('STRONG')
    expect(within(first).getByText('@Me')).toHaveClass('qc-mention')
    expect(first.querySelector('.katex')).not.toBeNull()
    expect(within(section().getAllByRole('listitem')[1]!).getByText('· edited')).toBeInTheDocument()
  })

  it('follows the live frame', async () => {
    render(<Comments card="c1" />)
    await flush()
    expect(section().getByText(/Start the thread/)).toBeInTheDocument()
    server.addComment('c1', 'From Ana', [], ANA.id)
    act(() => ws.receive(server.commentsFrame('c1')))
    await flush()
    expect(section().getByText('From Ana')).toBeInTheDocument()
  })

  it('a Guest sees none of it', async () => {
    act(() => sessionStore.setState({ status: 'signed_in', member: GUEST }, true))
    const { container } = render(<Comments card="c1" />)
    await flush()
    expect(container).toBeEmptyDOMElement()
    expect(server.requests.some((r) => r.path.startsWith('/api/cards/'))).toBe(false)
  })
})

describe('writing', () => {
  it('completes @ from the Members with the keyboard and sends the mention', async () => {
    const user = userEvent.setup()
    render(<Comments card="c1" />)
    await flush()
    const box = section().getByRole('combobox', { name: 'Start the thread' })
    await user.type(box, 'Ask @')
    // Everyone but the Guest, by name.
    expect(screen.getByRole('listbox', { name: 'Members to mention' })).toBeInTheDocument()
    expect(options()).toEqual(['Ana Ruiz', 'Ben Okafor', 'Me'])
    await user.type(box, 'b')
    expect(options()).toEqual(['Ben Okafor'])
    await user.keyboard('{Enter}')
    expect(box).toHaveValue('Ask @Ben Okafor ')
    expect(screen.queryByRole('listbox')).toBeNull()
    await user.type(box, 'and @a')
    await user.keyboard('{ArrowDown}{Escape}') // Esc closes the list only
    expect(screen.queryByRole('listbox')).toBeNull()
    await user.type(box, 'lso{Control>}{Enter}{/Control}')
    await flush()
    expect(sent()).toEqual([{ method: 'POST', path: '/api/cards/c1/comments', body: { id: expect.any(String), text: 'Ask @Ben Okafor and @also', mentions: [BEN.id] } }])
    expect(box).toHaveValue('')
    expect(section().getByText('@Ben Okafor')).toHaveClass('qc-mention')
  })

  it('Tab picks too, and ↑ wraps to the last', async () => {
    const user = userEvent.setup()
    render(<Comments card="c1" />)
    await flush()
    const box = section().getByRole('combobox')
    await user.type(box, '@')
    await user.keyboard('{ArrowUp}{Tab}')
    expect(box).toHaveValue('@Me ')
  })

  it('counts near the limit, and refuses past it without sending', async () => {
    render(<Comments card="c1" />)
    await flush()
    const box = section().getByRole('combobox')
    fireEvent.change(box, { target: { value: 'x'.repeat(9_500) } })
    expect(section().getByText('9 500 / 10 000')).toBeInTheDocument()
    fireEvent.change(box, { target: { value: 'x'.repeat(10_003) } })
    expect(section().getByText('10 003 / 10 000 — 3 too many')).toHaveClass('is-over')
    fireEvent.click(section().getByRole('button', { name: 'Add Comment' }))
    await flush()
    expect(sent()).toEqual([])
  })

  it('says what went wrong in the server’s words and keeps the text', async () => {
    server.commentFail = { status: 400, code: 'bad_request', message: 'Each mention must be a Member.' }
    render(<Comments card="c1" />)
    await flush()
    const box = section().getByRole('combobox')
    fireEvent.change(box, { target: { value: 'Hello' } })
    fireEvent.click(section().getByRole('button', { name: 'Add Comment' }))
    await flush()
    expect(section().getByRole('alert')).toHaveTextContent('The Comment could not be added. Each mention must be a Member.')
    expect(box).toHaveValue('Hello')
  })

  it('in a Local Workspace @ offers only yourself', async () => {
    server.workspace = { kind: 'local', preset: null }
    await act(async () => workspace.load())
    const user = userEvent.setup()
    render(<Comments card="c1" />)
    await flush()
    expect(section().getByText('Comments here are for you alone: this Workspace has one Member. They go with it if it moves to a Team server.')).toBeInTheDocument()
    await user.type(section().getByRole('combobox'), '@')
    expect(options()).toEqual(['Me'])
  })

  it('in a moved copy the hint says the Comments went with it', async () => {
    server.workspace = { kind: 'local', preset: null, read_only: true }
    await act(async () => workspace.load())
    render(<Comments card="c1" />)
    await flush()
    expect(section().getByText('Comments here are for you alone: this Workspace has one Member. They went with it to the Team server.')).toBeInTheDocument()
  })
})

describe('a Comment that was not sent', () => {
  const box = () => section().getByRole<HTMLTextAreaElement>('combobox', { name: /Start the thread|Add a Comment/ })
  const show = async (card = 'c1') => {
    const shown = render(<Comments card={card} />)
    await flush()
    return shown
  }
  const write = async (text: string) => {
    const shown = await show()
    fireEvent.change(box(), { target: { value: text } })
    return shown
  }

  it('is there again when the Page opens again, on its own Card only', async () => {
    const shown = await write('Half a thought')
    shown.rerender(<Comments card="c2" />)
    await flush()
    expect(box()).toHaveValue('')
    shown.unmount()
    await show('c1')
    expect(box()).toHaveValue('Half a thought')
    expect(box()).not.toHaveFocus()
  })

  it('so is the change to one of yours, with its field open, and Cancel gives it up', async () => {
    server.addComment('c1', 'Mine', [], ME.id)
    const shown = await show()
    fireEvent.click(section().getByRole('button', { name: 'Edit your Comment' }))
    fireEvent.change(section().getByRole('combobox', { name: 'Your Comment' }), { target: { value: 'Mine, better' } })
    shown.unmount()
    const again = await show()
    const field = section().getByRole('combobox', { name: 'Your Comment' })
    expect(field).toHaveValue('Mine, better')
    expect(field).not.toHaveFocus()
    fireEvent.click(section().getByRole('button', { name: 'Cancel' }))
    expect(section().getByText('Mine')).toBeInTheDocument()
    again.unmount()
    await show()
    expect(section().queryByRole('combobox', { name: 'Your Comment' })).toBeNull()
  })

  it('that is sent while its Page is closed is not there again', async () => {
    let answer!: () => void
    server.commentGate = new Promise<void>((done) => (answer = done))
    const shown = await write('On its way')
    fireEvent.click(section().getByRole('button', { name: 'Add Comment' }))
    shown.unmount()
    await act(async () => answer())
    await flush()
    await show()
    expect(section().getByText('On its way')).toBeInTheDocument()
    expect(box()).toHaveValue('')
  })

  describe('on its way while the Page is closed and opened again', () => {
    const gate = () => {
      let answer!: () => void
      server.commentGate = new Promise<void>((done) => (answer = done))
      return async () => {
        await act(async () => answer())
        await flush()
      }
    }

    it('a new one is not sent twice', async () => {
      const answer = gate()
      const shown = await write('Once')
      fireEvent.click(section().getByRole('button', { name: 'Add Comment' }))
      await flush()
      shown.unmount()
      await show()
      expect(box()).toHaveValue('Once')
      fireEvent.click(section().getByRole('button', { name: 'Adding…' }))
      fireEvent.keyDown(box(), { key: 'Enter', metaKey: true })
      await flush()
      await answer()
      expect(sent()).toHaveLength(1)
      expect(box()).toHaveValue('')
      expect(section().getAllByText('Once')).toHaveLength(1)
      expect(section().getByRole('button', { name: 'Add Comment' })).toBeInTheDocument()
    })

    it('one that fails says so where it is now, and can be sent again', async () => {
      const answer = gate()
      server.commentFail = { status: 429, code: 'too_many', message: 'Too many Comments at once.' }
      const shown = await write('Once')
      fireEvent.click(section().getByRole('button', { name: 'Add Comment' }))
      await flush()
      shown.unmount()
      await show()
      await answer()
      expect(section().getByRole('alert')).toHaveTextContent('The Comment could not be added. Too many Comments at once.')
      expect(box()).toHaveValue('Once')
      fireEvent.click(section().getByRole('button', { name: 'Add Comment' }))
      await flush()
      expect(section().queryByRole('alert')).toBeNull()
      expect(section().getAllByText('Once')).toHaveLength(1)
    })

    it('a change is not sent twice, and its field closes when it is in', async () => {
      server.addComment('c1', 'Mine', [], ME.id)
      const answer = gate()
      const shown = await show()
      fireEvent.click(section().getByRole('button', { name: 'Edit your Comment' }))
      fireEvent.change(section().getByRole('combobox', { name: 'Your Comment' }), { target: { value: 'Mine, better' } })
      fireEvent.click(section().getByRole('button', { name: 'Done' }))
      await flush()
      shown.unmount()
      await show()
      fireEvent.click(section().getByRole('button', { name: 'Changing…' }))
      await flush()
      await answer()
      expect(sent()).toHaveLength(1)
      expect(section().queryByRole('combobox', { name: 'Your Comment' })).toBeNull()
      expect(section().getByText('Mine, better')).toBeInTheDocument()
    })

    it('one the server took although the session ended is not there to be sent again', async () => {
      const answer = gate()
      await write('Once')
      fireEvent.click(section().getByRole('button', { name: 'Add Comment' }))
      await flush()
      act(() => sessionStore.setState({ status: 'signed_out' }, true))
      act(() => sessionStore.setState({ status: 'signed_in', member: ME }, true))
      await answer()
      expect(box()).toHaveValue('')
      expect(section().queryByRole('alert')).toBeNull()
    })
  })

  describe('whose answer was lost although the server has it', () => {
    const add = async () => {
      fireEvent.click(section().getByRole('button', { name: 'Add Comment' }))
      await flush()
    }
    const lose = async (text: string) => {
      server.commentLost = true
      const shown = screen.queryByTestId('page-comments') ? undefined : await show()
      fireEvent.change(box(), { target: { value: text } })
      await add()
      expect(section().getByRole('alert')).toHaveTextContent('The Comment could not be added.')
      expect(box()).toHaveValue(text)
      return shown
    }
    const hear = async () => {
      act(() => ws.receive(server.commentsFrame('c1')))
      await flush()
    }

    it('is there once when it is sent again', async () => {
      await lose('Once')
      await add()
      expect(server.comments.map((c) => c.text)).toEqual(['Once'])
      expect(section().getAllByText('Once')).toHaveLength(1)
      expect(section().queryByRole('alert')).toBeNull()
      expect(box()).toHaveValue('')
    })

    it('leaves the field as soon as the thread shows it', async () => {
      await lose('Once')
      await hear()
      expect(section().getAllByText('Once')).toHaveLength(1)
      expect(section().queryByRole('alert')).toBeNull()
      expect(box()).toHaveValue('')
    })

    it('is not in the field of a Page opened again either', async () => {
      const shown = await lose('Once')
      shown?.unmount()
      await show()
      expect(section().getAllByText('Once')).toHaveLength(1)
      expect(section().queryByRole('alert')).toBeNull()
      expect(box()).toHaveValue('')
    })

    it('that the thread shows before the failure is known leaves the field too', async () => {
      let drop!: () => void
      server.commentLost = new Promise<void>((done) => (drop = done))
      await write('Once')
      await add()
      await hear()
      expect(box()).toHaveValue('Once') // still on its way, as far as this window knows
      expect(section().getAllByText('Once')).toHaveLength(2) // the thread's, and the field's
      await act(async () => drop())
      await flush()
      expect(box()).toHaveValue('')
      expect(section().getAllByText('Once')).toHaveLength(1)
      expect(section().queryByRole('alert')).toBeNull()
    })

    it('does not take what was typed since, which is a Comment of its own', async () => {
      await lose('Once')
      fireEvent.change(box(), { target: { value: 'Once more' } })
      await hear()
      expect(box()).toHaveValue('Once more')
      expect(section().queryByRole('alert')).toBeNull()
      await add()
      expect(server.comments.map((c) => c.text)).toEqual(['Once', 'Once more'])
    })

    it('is there once although its words were cut and pasted back before that', async () => {
      await lose('Once')
      fireEvent.change(box(), { target: { value: '' } })
      fireEvent.change(box(), { target: { value: 'Once' } })
      await add()
      expect(server.comments.map((c) => c.text)).toEqual(['Once'])
      expect(box()).toHaveValue('')
    })

    it('is there once although another was lost since', async () => {
      await lose('Once')
      await lose('Twice')
      fireEvent.change(box(), { target: { value: 'Once' } })
      await add()
      expect(server.comments.map((c) => c.text)).toEqual(['Once', 'Twice'])
      expect(section().queryByRole('alert')).toBeNull()
    })

    it('leaves the failure of a later one that is not there', async () => {
      await lose('Once')
      server.commentFail = { status: 429, code: 'too_many', message: 'Too many Comments at once.' }
      fireEvent.change(box(), { target: { value: 'Twice' } })
      await add()
      await hear()
      expect(section().getByRole('alert')).toHaveTextContent('Too many Comments at once.')
      expect(box()).toHaveValue('Twice')
    })

    it('is one for each time the same words are added on purpose', async () => {
      await write('+1')
      await add()
      fireEvent.change(box(), { target: { value: '+1' } })
      await add()
      expect(server.comments.map((c) => c.text)).toEqual(['+1', '+1'])
    })
  })

  it('a change opened, typed back and typed on in a Page opened again stays open', async () => {
    server.addComment('c1', 'Mine', [], ME.id)
    const shown = await show()
    fireEvent.click(section().getByRole('button', { name: 'Edit your Comment' }))
    const field = () => section().getByRole('combobox', { name: 'Your Comment' })
    fireEvent.change(field(), { target: { value: 'Mine, better' } })
    shown.unmount()
    await show()
    fireEvent.change(field(), { target: { value: 'Mine' } })
    expect(field()).toHaveValue('Mine')
  })

  it('stays for the same Member when the session merely ended, and is never shown to another', async () => {
    const shown = await write('For my eyes')
    act(() => sessionStore.setState({ status: 'signed_out' }, true))
    act(() => sessionStore.setState({ status: 'signed_in', member: ME }, true))
    expect(box()).toHaveValue('For my eyes')
    act(() => sessionStore.setState({ status: 'signed_in', member: ANA }, true))
    await flush()
    expect(box()).toHaveValue('')
    act(() => sessionStore.setState({ status: 'signed_in', member: ME }, true))
    await flush()
    expect(box()).toHaveValue('')
    shown.unmount()
  })

  it('goes when the Member signs out', async () => {
    await write('For my eyes')
    noteSigningOut()
    act(() => sessionStore.setState({ status: 'signed_out' }, true))
    clearSigningOut()
    act(() => sessionStore.setState({ status: 'signed_in', member: ME }, true))
    await flush()
    expect(box()).toHaveValue('')
  })

  it('is offered for copying when the Comment it was to change is deleted elsewhere', async () => {
    const mine = server.addComment('c1', 'Mine', [], ME.id)
    await show()
    fireEvent.click(section().getByRole('button', { name: 'Edit your Comment' }))
    fireEvent.change(section().getByRole('combobox', { name: 'Your Comment' }), { target: { value: 'Mine, better' } })
    server.comments = server.comments.filter((c) => c.id !== mine.id)
    act(() => ws.receive(server.commentsFrame('c1')))
    await flush()
    await act(() => new Promise<void>((done) => setTimeout(done, 5)))
    expect(section().queryByRole('combobox', { name: 'Your Comment' })).toBeNull()
    expect(useToasts.getState().items.map((t) => [t.message, t.text])).toEqual([['What you were typing was not saved. What you typed is below.', 'Mine, better']])
  })
})

describe('Add Comment', () => {
  it('cannot be used while there is nothing to add, and the keyboard goes on in the field after it was pressed', async () => {
    const user = userEvent.setup()
    render(<Comments card="c1" />)
    await flush()
    const button = section().getByRole('button', { name: 'Add Comment' })
    expect(button).toBeDisabled()
    const field = section().getByRole('combobox')
    fireEvent.change(field, { target: { value: '   ' } })
    expect(button).toBeDisabled()
    await user.type(field, 'Hello')
    expect(button).toBeEnabled()
    await user.click(button)
    await flush()
    expect(section().getByText('Hello')).toBeInTheDocument()
    expect(section().getByRole('button', { name: 'Add Comment' })).toBeDisabled()
    expect(section().getByRole('combobox')).toHaveFocus()
  })
})

describe('editing, deleting, resolving', () => {
  it('edits and deletes your own; another’s has neither', async () => {
    const user = userEvent.setup()
    server.addComment('c1', 'Theirs', [], ANA.id)
    server.addComment('c1', 'Mine', [], ME.id)
    render(<Comments card="c1" />)
    await flush()
    const [theirs, mine] = section().getAllByRole('listitem')
    expect(within(theirs!).queryByRole('button')).toBeNull()
    await user.click(within(mine!).getByRole('button', { name: 'Edit your Comment' }))
    const field = within(mine!).getByRole('combobox', { name: 'Your Comment' })
    expect(field).toHaveFocus()
    await user.clear(field)
    await user.type(field, 'Mine, changed')
    await user.click(within(mine!).getByRole('button', { name: 'Done' }))
    await flush()
    expect(section().getByText('Mine, changed')).toBeInTheDocument()
    expect(within(section().getAllByRole('listitem')[1]!).getByRole('button', { name: 'Edit your Comment' })).toHaveFocus()

    await user.click(within(section().getAllByRole('listitem')[1]!).getByRole('button', { name: 'Delete your Comment' }))
    expect(section().getByText('Delete this Comment? It cannot be brought back.')).toBeInTheDocument()
    await user.click(section().getByRole('button', { name: 'Delete' }))
    await flush()
    expect(section().queryByText('Mine, changed')).toBeNull()
    expect(sent().map((r) => r.method)).toEqual(['PATCH', 'DELETE'])
  })

  it('an Admin may delete anyone’s', async () => {
    const admin = { ...ME, role: 'admin' as const }
    act(() => sessionStore.setState({ status: 'signed_in', member: admin }, true))
    server.actor = admin
    server.addComment('c1', 'Theirs', [], ANA.id)
    render(<Comments card="c1" />)
    await flush()
    expect(section().getByRole('button', { name: 'Delete Ana Ruiz’s Comment' })).toBeInTheDocument()
    expect(section().queryByRole('button', { name: /Edit/ })).toBeNull()
  })

  it('Resolve collapses the thread, still readable; Reopen opens it again', async () => {
    const user = userEvent.setup()
    server.addComment('c1', 'Settled?', [], ANA.id)
    render(<Comments card="c1" />)
    await flush()
    await user.click(section().getByRole('button', { name: 'Resolve' }))
    await flush()
    expect(section().getByRole('heading')).toHaveTextContent('Comments · 1 · resolved')
    expect(section().queryByText('Settled?')).toBeNull()
    expect(section().queryByRole('combobox')).toBeNull()
    await user.click(section().getByRole('button', { name: 'Show the Comment' }))
    expect(section().getByText('Settled?')).toBeInTheDocument()
    await user.click(section().getByRole('button', { name: 'Reopen' }))
    await flush()
    expect(server.resolved.c1).toBe(false)
    expect(section().getByRole('combobox', { name: 'Add a Comment' })).toBeInTheDocument()
  })
})

describe('arriving from For you', () => {
  it('opens a resolved thread, scrolls to the Comment and focuses it', async () => {
    server.addComment('c1', 'Before', [], ANA.id)
    const target = server.addComment('c1', 'This one, @Me', [ME.id], ANA.id)
    server.resolved.c1 = true
    const scrolled = vi.fn()
    Element.prototype.scrollIntoView = scrolled
    act(() => pagePanel.open('c1', { comment: target.id }))
    render(<Comments card="c1" removed />)
    await flush()
    expect(section().getByText('On a Card that was removed. The thread is kept.')).toBeInTheDocument()
    const item = document.querySelector(`[data-comment="${target.id}"]`)!
    expect(item).toHaveFocus()
    expect(item).toHaveClass('is-lit')
    expect(scrolled).toHaveBeenCalled()
  })
})

describe('a moved copy', () => {
  it('reads the thread and writes nothing', async () => {
    server.addComment('c1', 'Kept', [], ME.id)
    act(() => workspaceStore.setState({ ...workspaceStore.getState(), readOnly: true }, true))
    render(<Comments card="c1" />)
    await flush()
    expect(section().getByText('Kept')).toBeInTheDocument()
    expect(section().queryByRole('combobox')).toBeNull()
    expect(section().queryByRole('button')).toBeNull()
    act(() => workspaceStore.setState({ ...workspaceStore.getState(), readOnly: false }, true))
  })
})
