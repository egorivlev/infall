// M18 (team-move.md, decision 4): the first screen of an empty Team server, for its Admin — against the real data
// layer, the fake server and a fake desktop bridge.
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Member } from '../../lib'
import { membersStore } from '../../lib/people'
import { sessionStore } from '../../lib/session-store'
import { FakeServer, FakeSocket, installDesktop, ME, settle } from '../../lib/testing'
import { workspace, workspaceStore } from '../../lib/workspace'
import { FirstScreen } from './FirstScreen'
import { formatSize, useFirstScreen } from './moved'
import { PendingMoveBar } from './PendingMoveBar'
import { resetPendingMove, usePendingMove } from './pendingMove'

const ADMIN: Member = { ...ME, name: 'Elena Varga', role: 'admin' }
let server: FakeServer
let uninstall: (() => void) | null = null

async function flush() {
  await act(async () => settle())
}

beforeEach(async () => {
  server = new FakeServer()
  server.actor = ADMIN
  server.members = [ADMIN]
  server.workspace = { kind: 'team', preset: null, empty: true }
  FakeSocket.all = []
  vi.stubGlobal('fetch', server.fetch)
  vi.stubGlobal('WebSocket', FakeSocket)
  vi.stubGlobal('XMLHttpRequest', server.xhr())
  sessionStore.setState({ status: 'signed_out' }, true)
  sessionStore.setState({ status: 'signed_in', member: ADMIN }, true)
  membersStore.setState({ members: [ADMIN] })
  await act(async () => workspace.load())
})

afterEach(() => {
  cleanup()
  uninstall?.()
  uninstall = null
  useFirstScreen.setState({ holding: false, imported: false, bringing: undefined })
  act(() => sessionStore.setState({ status: 'signed_out' }, true))
  vi.unstubAllGlobals()
})

const file = (bytes = 2048, name = 'Physics group.infall') => new File([new Uint8Array(bytes)], name, { type: 'application/octet-stream' })

describe('the choice', () => {
  it('Start empty steps aside, asking nothing of the server', async () => {
    render(<FirstScreen />)
    expect(screen.getByRole('heading', { name: 'Set up this Team Workspace' })).toBeInTheDocument()
    const before = server.requests.length
    fireEvent.click(screen.getByRole('button', { name: 'Start empty' }))
    expect(workspaceStore.getState().empty).toBe(false)
    expect(useFirstScreen.getState().holding).toBe(false)
    expect(server.requests.length).toBe(before)
  })

  it('Bring in a Workspace file… opens the picker; the file goes up with progress, then the answer', async () => {
    server.importAnswer = {
      members: [
        { id: ADMIN.id, name: 'Elena Varga', claimed: true },
        { id: 'ana', name: 'Ana Ruiz', claimed: false },
        { id: 'ben', name: 'Ben Okafor', claimed: false },
      ],
      you_were: 'Elena on her laptop',
    }
    let release!: () => void
    server.uploadGate = new Promise<void>((r) => (release = r))
    const user = userEvent.setup()
    render(<FirstScreen />)
    const input = screen.getByLabelText('Workspace file') as HTMLInputElement
    const click = vi.spyOn(input, 'click')
    await user.click(screen.getByRole('button', { name: 'Bring in a Workspace file…' }))
    expect(click).toHaveBeenCalled()
    fireEvent.change(input, { target: { files: [file(4096)] } })
    await flush()
    expect(screen.getByText('Bringing in Physics group.infall…')).toBeInTheDocument()
    expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '25')
    expect(screen.getByText('1 KB of 4 KB')).toBeInTheDocument()
    release()
    await flush()
    expect(screen.getByRole('heading', { name: 'The Workspace is in' })).toHaveFocus()
    expect(screen.getByText('Your earlier work as Elena on her laptop is now yours.')).toBeInTheDocument()
    const names = within(screen.getByRole('region', { name: 'Names that came with the file' }))
    expect(names.getAllByRole('listitem').map((li) => li.textContent)).toEqual(['ARAna Ruiz · not signed in yetInvite', 'BOBen Okafor · not signed in yetInvite'])
    expect(names.getByRole('link', { name: 'Invite Ana Ruiz' })).toHaveAttribute('href', '/members?claim=ana')
    expect((server.imported[0] as Blob).size).toBe(4096)
    // The answer stays up after the server is no longer empty, until the Admin goes on.
    expect(workspaceStore.getState().empty).toBe(false)
    expect(useFirstScreen.getState().holding).toBe(true)
    expect(useFirstScreen.getState().imported).toBe(true) // no Tour offered in this window
    fireEvent.click(screen.getByRole('button', { name: 'Open the Board' }))
    expect(useFirstScreen.getState().holding).toBe(false)
  })

  it('a refusal shows the server’s sentence and what to do next; the choice comes back', async () => {
    server.importFail = { status: 400, code: 'not_a_workspace_file', message: 'This is not a Workspace file.' }
    render(<FirstScreen />)
    fireEvent.change(screen.getByLabelText('Workspace file'), { target: { files: [file()] } })
    await flush()
    expect(screen.getByRole('alert')).toHaveTextContent('This is not a Workspace file. Choose another file, or try again.')
    expect(screen.getByRole('button', { name: 'Bring in a Workspace file…' })).toBeInTheDocument()
  })

  it('Stop takes the upload back to the choice', async () => {
    server.uploadGate = new Promise<void>(() => {})
    render(<FirstScreen />)
    fireEvent.change(screen.getByLabelText('Workspace file'), { target: { files: [file()] } })
    await flush()
    fireEvent.click(screen.getByRole('button', { name: 'Stop' }))
    await flush()
    expect(screen.getByRole('button', { name: 'Start empty' })).toBeInTheDocument()
    expect(server.imported).toEqual([])
  })
})

describe('a move handed over by the desktop app', () => {
  function bridge(handover: { name: string; size: number } | null) {
    const desk = {
      moveHandover: vi.fn(async () => handover),
      moveFile: vi.fn(async () => new Uint8Array(3_400_000)),
      moveDone: vi.fn(async () => {}),
    }
    uninstall = installDesktop(desk)
    return desk
  }

  it('offers it in one press: the file from the app, the upload, then moveDone({ ok: true })', async () => {
    const desk = bridge({ name: 'Tutorial', size: 3_400_000 })
    render(<FirstScreen />)
    await flush()
    const press = screen.getByRole('button', { name: 'Bring in Tutorial from this computer (3.2 MB)' })
    expect(press).toHaveClass('q-btn--primary')
    expect(screen.getByRole('button', { name: 'Bring in a Workspace file…' })).not.toHaveClass('q-btn--primary')
    fireEvent.click(press)
    await flush()
    expect(desk.moveFile).toHaveBeenCalledOnce()
    expect((server.imported[0] as Blob).size).toBe(3_400_000)
    expect(desk.moveDone).toHaveBeenCalledWith({ ok: true })
    expect(screen.getByText('Your earlier work as Me on my laptop is now yours.')).toBeInTheDocument()
  })

  it('a failed import tells the app moveDone({ ok: false }), so the Admin can try again', async () => {
    const desk = bridge({ name: 'Tutorial', size: 10 })
    server.importFail = { status: 422, code: 'newer_version', message: 'This file was made by a newer Infall. Update the server first.' }
    render(<FirstScreen />)
    await flush()
    fireEvent.click(screen.getByRole('button', { name: /Bring in Tutorial from this computer/ }))
    await flush()
    expect(desk.moveDone).toHaveBeenCalledWith({ ok: false })
    expect(screen.getByRole('alert')).toHaveTextContent('This file was made by a newer Infall. Update the server first. Try again, or bring in a Workspace file exported from the desktop app.')
    expect(screen.getByRole('alert')).not.toHaveTextContent('Choose another file')
    expect(screen.getByRole('button', { name: /Bring in Tutorial from this computer/ })).toBeInTheDocument()
  })

  it('no pending move: only the ordinary choice', async () => {
    bridge(null)
    render(<FirstScreen />)
    await flush()
    expect(screen.queryByRole('button', { name: /from this computer/ })).toBeNull()
    expect(screen.getByRole('button', { name: 'Bring in a Workspace file…' })).toHaveClass('q-btn--primary')
  })
})

describe('what else the desktop app can tell', () => {
  const desk = (moveHandover: () => Promise<{ name: string; size: number; sent?: boolean } | null>) => {
    const d = { moveHandover: vi.fn(moveHandover), moveFile: vi.fn(async () => new Uint8Array(10)), moveDone: vi.fn(async () => {}) }
    uninstall = installDesktop(d)
    return d
  }
  afterEach(() => vi.useRealTimers())

  it('the file could not be made again: its sentence, Try again, and the ordinary choices', async () => {
    let fails = true
    desk(async () => {
      if (fails) throw 'The Workspace file could not be written: the disk is full.'
      return { name: 'Tutorial', size: 10 }
    })
    render(<FirstScreen />)
    await flush()
    expect(screen.getByRole('alert')).toHaveTextContent('The Workspace file could not be written: the disk is full.')
    expect(screen.getByRole('button', { name: 'Start empty' })).toBeEnabled()
    expect(screen.getByRole('button', { name: 'Bring in a Workspace file…' })).toHaveClass('q-btn--primary')
    fails = false
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }))
    await flush()
    expect(screen.queryByRole('alert')).toBeNull()
    expect(screen.getByRole('button', { name: /Bring in Tutorial from this computer/ })).toHaveFocus()
  })

  it('moveFile() rejecting shows the app’s sentence; Try again asks what it holds first', async () => {
    const d = desk(async () => ({ name: 'Tutorial', size: 10 }))
    d.moveFile.mockRejectedValueOnce('The Workspace changed since the file was written.')
    render(<FirstScreen />)
    await flush()
    fireEvent.click(screen.getByRole('button', { name: /Bring in Tutorial/ }))
    await flush()
    expect(screen.getByRole('alert')).toHaveTextContent('The Workspace changed since the file was written.')
    expect(screen.queryByRole('button', { name: /Bring in Tutorial/ })).toBeNull()
    const before = d.moveHandover.mock.calls.length
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }))
    await flush()
    expect(d.moveHandover.mock.calls.length).toBe(before + 1)
    expect(screen.getByRole('button', { name: /Bring in Tutorial/ })).toHaveFocus()
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('sent before and the server is still empty: asks first, then offers it as usual, telling the app nothing', async () => {
    const d = desk(async () => ({ name: 'Tutorial', size: 10, sent: true }))
    vi.useFakeTimers()
    render(<FirstScreen />)
    await flush()
    expect(screen.getByText('Looking for Tutorial…')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Bring in/ })).toBeNull()
    await act(async () => {
      await vi.advanceTimersByTimeAsync(40_000)
    })
    expect(screen.getByRole('button', { name: /Bring in Tutorial from this computer/ })).toBeInTheDocument()
    expect(screen.queryByRole('alert')).toBeNull()
    expect(d.moveDone).not.toHaveBeenCalled()
  })

  it('sent before and it arrives while being asked about: success, and the app is told', async () => {
    const d = desk(async () => ({ name: 'Tutorial', size: 10, sent: true }))
    vi.useFakeTimers()
    render(<FirstScreen />)
    await flush()
    server.workspace = { kind: 'team', preset: null, empty: false }
    await act(async () => {
      await vi.advanceTimersByTimeAsync(3000)
    })
    expect(screen.getByRole('heading', { name: 'The Workspace is in' })).toBeInTheDocument()
    expect(d.moveDone.mock.calls).toEqual([[{ ok: true }]])
  })
})

describe('once the file is sent', () => {
  /** The server takes the file (or not), and its answer never reaches the page. */
  function loseAnswer(arrives: boolean) {
    const serve = server.fetch
    server.fetch = async (path, init) => {
      if (path !== '/api/workspace/import') return serve(path, init)
      if (arrives) await serve(path, init)
      throw new TypeError('connection lost')
    }
  }
  const unreachable = (down: boolean) =>
    vi.stubGlobal('fetch', down ? async () => Promise.reject(new TypeError('offline')) : server.fetch)
  const pass = async (ms: number) => {
    await act(async () => {
      await vi.advanceTimersByTimeAsync(ms)
    })
  }
  const send = async () => {
    fireEvent.change(screen.getByLabelText('Workspace file'), { target: { files: [file()] } })
    await flush()
  }
  function bridge() {
    const desk = {
      moveHandover: vi.fn(async () => ({ name: 'Tutorial', size: 10 })),
      moveFile: vi.fn(async () => new Uint8Array(10)),
      moveDone: vi.fn(async () => {}),
    }
    uninstall = installDesktop(desk)
    return desk
  }
  const move = async () => {
    await flush()
    fireEvent.click(screen.getByRole('button', { name: /from this computer/ }))
    await flush()
  }
  afterEach(() => vi.useRealTimers())

  it('a 500 is the server’s own answer: shown at once', async () => {
    server.importFail = { status: 500, code: 'internal', message: 'boom' }
    render(<FirstScreen />)
    await send()
    expect(screen.getByRole('alert')).toHaveTextContent('Something went wrong on our side.')
    expect(screen.queryByText(/Asking the server/)).toBeNull()
  })

  it.each([502, 503, 504])('a %s from a proxy is no answer: asks, and does not say the connection was lost', async (status) => {
    server.importFail = { status, code: `http_${status}`, message: 'Bad gateway' }
    vi.useFakeTimers()
    render(<FirstScreen />)
    await send()
    expect(screen.getByText('No answer to the sent file could be read. Asking the server whether it is in…')).toBeInTheDocument()
    await pass(40_000)
    expect(screen.getByRole('alert')).toHaveTextContent('No answer came back, and the Workspace was not brought in.')
  })

  it('there is no Stop, the words take the keyboard, and leaving the screen does not abort', async () => {
    let answer!: () => void
    const serve = server.fetch
    const gate = new Promise<void>((r) => (answer = r))
    server.fetch = async (path, init) => {
      if (path === '/api/workspace/import') await gate
      return serve(path, init)
    }
    const abort = vi.spyOn(AbortController.prototype, 'abort')
    const view = render(<FirstScreen />)
    await send()
    expect(screen.queryByRole('button', { name: 'Stop' })).toBeNull()
    expect(screen.getByText('Sent. The server is reading the file…')).toBeInTheDocument()
    expect(screen.getByText('Bringing in Physics group.infall…')).toHaveFocus()
    view.unmount()
    expect(abort).not.toHaveBeenCalled()
    abort.mockRestore()
    // Back again: still on its way, then in.
    render(<FirstScreen />)
    expect(screen.getByText('Sent. The server is reading the file…')).toBeInTheDocument()
    answer()
    await flush()
    expect(screen.getByRole('heading', { name: 'The Workspace is in' })).toBeInTheDocument()
  })

  it('answer lost, the file arrived: success, with the names read from the server, and the move is done only then', async () => {
    const desk = bridge()
    server.importAnswer = { members: [{ id: 'ana', name: 'Ana Ruiz', claimed: false }], you_were: 'Elena' }
    loseAnswer(true)
    vi.useFakeTimers()
    render(<FirstScreen />)
    await move()
    await pass(0)
    expect(screen.getByRole('heading', { name: 'The Workspace is in' })).toBeInTheDocument()
    expect(screen.getByText('Your earlier work is now yours.')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Invite Ana Ruiz' })).toBeInTheDocument()
    expect(desk.moveDone.mock.calls).toEqual([[{ ok: true }]])
  })

  it('answer lost, the server stays empty: only after asking for a while is it a failure', async () => {
    const desk = bridge()
    loseAnswer(false)
    vi.useFakeTimers()
    render(<FirstScreen />)
    await move()
    await pass(3000)
    expect(screen.getByText(/Asking the server whether it is in/)).toBeInTheDocument()
    expect(screen.queryByRole('alert')).toBeNull()
    expect(desk.moveDone).not.toHaveBeenCalled()
    await pass(30_000)
    expect(screen.getByRole('alert')).toHaveTextContent('The connection was lost, and the Workspace was not brought in.')
    expect(desk.moveDone.mock.calls).toEqual([[{ ok: false }]])
  })

  it('the server cannot be asked: says so, tells the desktop app nothing, and looks again on request', async () => {
    const desk = bridge()
    loseAnswer(true)
    vi.useFakeTimers()
    render(<FirstScreen />)
    await flush()
    const serve = server.fetch
    server.fetch = async (path, init) => {
      const answer = serve(path, init)
      if (path === '/api/workspace/import') unreachable(true)
      return answer
    }
    await move()
    await pass(40_000)
    expect(screen.getByRole('heading', { name: 'Is the Workspace in?' })).toHaveFocus()
    expect(screen.getByRole('alert')).toHaveTextContent('Tutorial was sent, but the connection was lost')
    expect(screen.queryByRole('button', { name: /Bring in/ })).toBeNull()
    expect(desk.moveDone).not.toHaveBeenCalled()
    unreachable(false)
    fireEvent.click(screen.getByRole('button', { name: 'Look again' }))
    await pass(0)
    expect(screen.getByRole('heading', { name: 'The Workspace is in' })).toBeInTheDocument()
    expect(desk.moveDone.mock.calls).toEqual([[{ ok: true }]])
  })
})

describe('a pending move this server cannot take (not empty, or not its Admin)', () => {
  function Harness({ active, admin }: { active: boolean; admin: boolean }) {
    const move = usePendingMove(active)
    return move ? <PendingMoveBar move={move} admin={admin} /> : <p>no bar</p>
  }
  function bridge(handover: { name: string; size: number; sent?: boolean } | null) {
    const desk = { moveHandover: vi.fn(async () => handover), moveFile: vi.fn(async () => new Uint8Array(1)), moveDone: vi.fn(async () => {}) }
    uninstall = installDesktop(desk)
    return desk
  }
  afterEach(() => resetPendingMove())

  it('says why it was not brought in, to an Admin; Cancel the move tells the app and hides the bar for this window', async () => {
    const desk = bridge({ name: 'Tutorial', size: 10 })
    const { rerender } = render(<Harness active admin />)
    await flush()
    expect(screen.getByTestId('pending-move-bar')).toHaveTextContent('Tutorial from this computer was not brought in: a Workspace can only be moved onto an empty Team server.')
    fireEvent.click(screen.getByRole('button', { name: 'Cancel the move' }))
    await flush()
    expect(desk.moveDone).toHaveBeenCalledWith({ ok: false, cancel: true })
    expect(screen.queryByTestId('pending-move-bar')).toBeNull()
    rerender(<Harness active admin={false} />)
    await flush()
    expect(screen.queryByTestId('pending-move-bar')).toBeNull()
  })

  it('to a Member: only an Admin of an empty server can bring it in', async () => {
    bridge({ name: 'Lab notes', size: 10 })
    render(<Harness active admin={false} />)
    await flush()
    expect(screen.getByTestId('pending-move-bar')).toHaveTextContent('Lab notes from this computer was not brought in: only an Admin of an empty Team server can bring it in.')
  })

  it('sent and not answered for: says it is not known, and an Admin can confirm that it is here', async () => {
    server.workspace = { kind: 'team', preset: null, empty: false }
    const desk = bridge({ name: 'Tutorial', size: 10, sent: true })
    render(<Harness active admin />)
    await flush()
    const bar = screen.getByTestId('pending-move-bar')
    expect(bar).toHaveTextContent(
      'It is not known whether Tutorial from this computer arrived on this server. If you confirm that it is here, the copy on this computer becomes read-only.',
    )
    expect(within(bar).getByRole('button', { name: 'Cancel the move' })).toBeInTheDocument()
    fireEvent.click(within(bar).getByRole('button', { name: 'Confirm it is here' }))
    await flush()
    expect(desk.moveDone.mock.calls).toEqual([[{ ok: true }]])
    expect(screen.queryByTestId('pending-move-bar')).toBeNull()
  })

  it('a confirmation the app refuses leaves the bar, with its sentence', async () => {
    server.workspace = { kind: 'team', preset: null, empty: false }
    const desk = bridge({ name: 'Tutorial', size: 10, sent: true })
    desk.moveDone.mockRejectedValueOnce('The list of Workspaces cannot be written.')
    render(<Harness active admin />)
    await flush()
    fireEvent.click(screen.getByRole('button', { name: 'Confirm it is here' }))
    await flush()
    expect(screen.getByRole('alert')).toHaveTextContent('The list of Workspaces cannot be written.')
    expect(screen.getByRole('button', { name: 'Confirm it is here' })).toBeInTheDocument()
  })

  it('confirming while the server is still empty is refused: nothing arrived', async () => {
    const desk = bridge({ name: 'Tutorial', size: 10, sent: true })
    render(<Harness active admin />)
    await flush()
    fireEvent.click(screen.getByRole('button', { name: 'Confirm it is here' }))
    await flush()
    expect(screen.getByRole('alert')).toHaveTextContent('This server is still empty, so it did not arrive.')
    expect(desk.moveDone).not.toHaveBeenCalled()
  })

  it('sent and not answered for, to a Member: no confirmation, only cancelling', async () => {
    bridge({ name: 'Tutorial', size: 10, sent: true })
    render(<Harness active admin={false} />)
    await flush()
    expect(screen.getByTestId('pending-move-bar')).toHaveTextContent(
      'It is not known whether Tutorial from this computer arrived on this server. An Admin can check and confirm it.',
    )
    expect(screen.queryByRole('button', { name: 'Confirm it is here' })).toBeNull()
    expect(screen.getByRole('button', { name: 'Cancel the move' })).toBeInTheDocument()
  })

  it('a move that has been brought in is forgotten: no bar when the app holds none any more', async () => {
    let held: { name: string; size: number } | null = { name: 'Tutorial', size: 10 }
    bridge(null).moveHandover.mockImplementation(async () => held)
    const { rerender } = render(<Harness active admin />)
    await flush()
    expect(screen.getByTestId('pending-move-bar')).toBeInTheDocument()
    rerender(<Harness active={false} admin />)
    held = null
    rerender(<Harness active admin />)
    expect(screen.queryByTestId('pending-move-bar')).toBeNull()
    await flush()
    expect(screen.queryByTestId('pending-move-bar')).toBeNull()
  })

  it('nothing while the first screen is up (it offers the move itself), and nothing without a pending move', async () => {
    const desk = bridge({ name: 'Tutorial', size: 10 })
    const { rerender } = render(<Harness active={false} admin />)
    await flush()
    expect(screen.getByText('no bar')).toBeInTheDocument()
    expect(desk.moveHandover).not.toHaveBeenCalled()
    uninstall?.()
    bridge(null)
    rerender(<Harness active admin />)
    await flush()
    expect(screen.getByText('no bar')).toBeInTheDocument()
  })
})

it('sizes read in powers of 1024', () => {
  expect([formatSize(512), formatSize(1), formatSize(2048), formatSize(3_400_000), formatSize(52 * 1024 ** 2), formatSize(1.1 * 1024 ** 3)]).toEqual([
    '512 bytes',
    '1 byte',
    '2 KB',
    '3.2 MB',
    '52 MB',
    '1.1 GB',
  ])
})
