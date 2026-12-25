import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { BoardSnapshot, Member, SessionSnapshot } from '../../lib'

const h = vi.hoisted(() => ({
  session: { status: 'signed_out' } as unknown as SessionSnapshot,
  board: {} as unknown as BoardSnapshot,
  people: [] as Member[],
  refresh: vi.fn(),
  open: vi.fn(),
  close: vi.fn(),
  reload: vi.fn(),
  lookup: vi.fn(),
  list: vi.fn(),
  ws: {} as { status: string; kind: string; preset: null; empty?: boolean },
}))

// M7: no AI set up. The sidebar and the AI settings card have their own tests.
const noAi = vi.hoisted(() => ({
  snapshot: { setup: { provider: 'none', reason: 'loading', desktop: false, openrouter: { enabled: false } }, conversations: [], current: null, busy: false },
}))

vi.mock('../../lib', () => ({
  useForYou: () => ({ status: 'ready', items: [], unseen: 0 }),
  forYou: { reload: async () => {}, seen: async () => {}, onMention: () => () => {} },
  useWorkspace: () => h.ws,
  workspace: { load: async () => {}, current: () => ({ status: 'ready', kind: 'team', preset: null }), rename: async (n: string) => n, loadTutorial: async () => null, saveTutorial: async () => {} },
  useAi: () => noAi.snapshot,
  ai: { refresh: async () => {}, models: async () => [] },
  useSession: () => h.session,
  useBoard: () => h.board,
  useSuggestions: () => [],
  // M19: the search box asks for words in PDFs; nothing is found here.
  useSources: () => [],
  pdfFiles: { search: async () => [] },
  useRuns: () => ({ runner: { available: false, reason: 'browser' }, live: null, last: null }), // nothing runs: the top bar has no Runner monitor
  useMembers: () => h.people,
  useBranches: () => [],
  mergeOptions: () => ({}),
  useHistory: () => ({ status: 'idle', head: 0, activities: [], checkpoints: [], preview: null }),
  branches: { reload: async () => {}, create: vi.fn() },
  history: { open: async () => {}, close: () => {}, preview: () => {}, createCheckpoint: vi.fn(), restore: vi.fn() },
  session: { refresh: h.refresh, logout: vi.fn(), login: vi.fn(), acceptInvite: vi.fn() },
  board: { open: h.open, close: h.close },
  members: { reload: h.reload, remove: vi.fn() },
  invites: { lookup: h.lookup, list: h.list, create: vi.fn(), remove: vi.fn() },
}))
vi.mock('../board', () => ({ BoardView: () => <div data-testid="board" /> }))

import { boardBridge } from '../bridge'
import { useToasts, toasts } from '../board/toastStore'
import { installDesktop } from '../../lib/testing'
import { resetPendingMove } from './pendingMove'
import { App } from './App'
import { clearSigningOut, noteSigningOut } from './sessionEnd'
import { resetThemeCache } from './theme'

const ADMIN: Member = { id: 'a', name: 'Elena Varga', role: 'admin', color: '#aaa', email: 'e@lab.org' }
const MEMBER: Member = { id: 'm', name: 'Mei Lin', role: 'member', color: '#bbb' }
const GUEST: Member = { id: 'g', name: 'Priya Nair', role: 'guest', color: '#ccc', access_until: new Date(2026, 10, 30).getTime() }

const card = (id: string, title: string, summary = '') => ({ id, title, summary, status: 'idea' as const, x: 0, y: 0, w: 224, h: 132, blocks: 0, sources: 0 })

function snapshot(over: Partial<BoardSnapshot> = {}): BoardSnapshot {
  return {
    status: 'live',
    seq: 1,
    cards: [card('c1', 'Surface code threshold', 'about decoders'), card('c2', 'Noise models'), card('c3', 'Decoders', 'minimum weight')],
    frames: [{ id: 'f1', title: 'Surface codes', x: -10, y: -10, w: 600, h: 400 }],
    connections: [],
    presence: [ADMIN, MEMBER],
    pending: 0,
    readOnly: false,
    ...over,
  }
}

const go = (path: string) => window.history.replaceState(null, '', path)

beforeEach(() => {
  go('/')
  window.localStorage.clear()
  resetThemeCache()
  h.refresh.mockReset()
  h.open.mockReset().mockResolvedValue(undefined)
  h.close.mockReset()
  h.reload.mockReset().mockResolvedValue(undefined)
  h.lookup.mockReset().mockRejectedValue({ status: 404, code: 'not_found' })
  h.list.mockReset().mockResolvedValue([])
  h.board = snapshot()
  h.people = [ADMIN, MEMBER]
  h.ws = { status: 'ready', kind: 'team', preset: null }
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.restoreAllMocks()
})

const signedIn = (member: Member) => (h.session = { status: 'signed_in', member })

describe('App routing', () => {
  it('refreshes the session once; shows nothing for 150 ms, then Loading…', () => {
    vi.useFakeTimers()
    h.session = { status: 'loading' }
    const { container } = render(<App />)
    expect(h.refresh).toHaveBeenCalledTimes(1)
    expect(container).toBeEmptyDOMElement()
    act(() => void vi.advanceTimersByTime(160))
    expect(screen.getByText('Loading…')).toBeInTheDocument()
  })

  it('shows Login when signed out', () => {
    h.session = { status: 'signed_out' }
    render(<App />)
    expect(screen.getByRole('heading', { name: 'Sign in to Infall' })).toBeInTheDocument()
  })

  it('keeps /invite/<token> public, even though signed out', async () => {
    go('/invite/x')
    h.session = { status: 'signed_out' }
    render(<App />)
    expect(await screen.findByText('This invite is no longer valid. Ask your Admin for a new one.')).toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: 'Sign in to Infall' })).toBeNull()
    expect(h.lookup).toHaveBeenCalledWith('x')
  })

  it('shows the Login for /members when signed out', () => {
    go('/members')
    h.session = { status: 'signed_out' }
    render(<App />)
    expect(screen.getByRole('heading', { name: 'Sign in to Infall' })).toBeInTheDocument()
  })

  it('redirects a non-Admin from /members to the Board', () => {
    go('/members')
    signedIn(MEMBER)
    render(<App />)
    expect(window.location.pathname).toBe('/')
    expect(screen.getByTestId('board')).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Members' })).toBeNull()
  })

  it('leaves an Admin on /members with the nav item marked current', async () => {
    go('/members')
    signedIn(ADMIN)
    render(<App />)
    expect(window.location.pathname).toBe('/members')
    expect(await screen.findByRole('heading', { name: 'Members' })).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Members' })).toHaveAttribute('aria-current', 'page')
    expect(screen.getByRole('link', { name: 'Board' })).not.toHaveAttribute('aria-current')
    expect(screen.queryByTestId('board')).toBeNull()
  })

  it('navigates client-side from the rail and with the back button', async () => {
    signedIn(ADMIN)
    const user = userEvent.setup()
    render(<App />)
    expect(screen.getByRole('link', { name: 'Board' })).toHaveAttribute('aria-current', 'page')
    await user.click(screen.getByRole('link', { name: 'Members' }))
    expect(window.location.pathname).toBe('/members')
    expect(await screen.findByRole('heading', { name: 'Members' })).toBeInTheDocument()
    act(() => {
      window.history.back()
    })
    await vi.waitFor(() => expect(screen.getByTestId('board')).toBeInTheDocument())
  })

  it('opens the Board and loads Members on entering the shell, closes on leaving', () => {
    signedIn(MEMBER)
    const { unmount } = render(<App />)
    expect(h.open).toHaveBeenCalledTimes(1)
    expect(h.open).toHaveBeenCalledWith('main')
    expect(h.reload).toHaveBeenCalledTimes(1)
    unmount()
    expect(h.close).toHaveBeenCalled()
  })
})

describe('Guest', () => {
  beforeEach(() => {
    signedIn(GUEST)
    h.board = snapshot({ readOnly: true, presence: [GUEST] })
  })

  it('sees the access badge, "read-only", no Members link, no add-Frame, and no Members request', () => {
    render(<App />)
    expect(screen.getByText('Guest · access until 30 Nov')).toBeInTheDocument()
    expect(screen.getByText('read-only')).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Members' })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Add Frame' })).toBeNull()
    expect(h.open).toHaveBeenCalled()
    expect(h.reload).not.toHaveBeenCalled()
  })
})

describe('top bar and rail', () => {
  it('tints by Branch, shows presence with names and initials, and a short account menu', async () => {
    signedIn(ADMIN)
    go('/b/try-QEC')
    h.board = snapshot({ branch: { id: 'b', name: 'try-QEC', seq: 1, checkpoints: 0 } })
    const user = userEvent.setup()
    const { container } = render(<App />)
    expect(container.querySelector('.q-shell')).toHaveAttribute('data-branch', 'try-QEC')
    expect(screen.getByTitle('On try-QEC')).toHaveTextContent('On try-QEC')
    expect(screen.getByTitle('Mei Lin')).toHaveTextContent('ML')
    await user.click(screen.getByRole('button', { name: /Elena Varga/ }))
    const menu = screen.getByRole('menu')
    expect(within(menu).getByText('Admin')).toBeInTheDocument()
    // Name, Settings, the Tour, Sign out: Members is in the rail and in Settings → Workspace.
    expect(within(menu).getAllByRole('menuitem').map((i) => i.firstChild?.textContent)).toEqual(['Settings', 'Tour of Infall', 'Sign out'])
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('menu')).toBeNull()
    expect(screen.getByRole('button', { name: /Elena Varga/ })).toHaveFocus()
  })

  it('closes the account menu on an outside click', async () => {
    signedIn(MEMBER)
    const user = userEvent.setup()
    render(<App />)
    await user.click(screen.getByRole('button', { name: /Mei Lin/ }))
    expect(within(screen.getByRole('menu')).queryByRole('menuitem', { name: 'Members' })).toBeNull()
    await user.click(document.body)
    expect(screen.queryByRole('menu')).toBeNull()
  })

  it('lists Frames with computed Card counts, jumps on click, adds a Frame', async () => {
    signedIn(MEMBER)
    const focus = vi.spyOn(boardBridge, 'focus')
    const create = vi.spyOn(boardBridge, 'createFrame')
    const user = userEvent.setup()
    render(<App />)
    const frame = screen.getByRole('button', { name: 'Surface codes, 3 Cards' })
    await user.click(frame)
    expect(focus).toHaveBeenCalledWith('frame', 'f1')
    await user.click(screen.getByRole('button', { name: 'Add Frame' }))
    expect(create).toHaveBeenCalled()
  })

  it.each([
    ['live', 'Synced'],
    ['reconnecting', 'Reconnecting…'],
    ['error', 'Offline'],
  ] as const)('shows %s as the word "%s" and the host', (status, word) => {
    signedIn(MEMBER)
    h.board = snapshot({ status })
    render(<App />)
    expect(within(screen.getByRole('complementary')).getByText(word)).toBeInTheDocument()
    expect(within(screen.getByRole('complementary')).getByText(window.location.host)).toBeInTheDocument()
  })

  it('cycles the theme, stores it and applies it to <html>', async () => {
    signedIn(MEMBER)
    const user = userEvent.setup()
    render(<App />)
    expect(document.documentElement).toHaveAttribute('data-theme', 'dark')
    await user.click(screen.getByRole('button', { name: /^Theme: Dark/ }))
    expect(document.documentElement).toHaveAttribute('data-theme', 'light')
    expect(JSON.parse(window.localStorage.getItem('infall-settings')!)).toMatchObject({ v: 1, theme: 'light' })
    await user.click(screen.getByRole('button', { name: /^Theme: Light/ }))
    expect(screen.getByRole('button', { name: /^Theme: Match system/ })).toBeInTheDocument()
  })
})

describe('search', () => {
  it.each([
    ['Latin', { key: 'k', code: 'KeyK', metaKey: true }],
    ['Russian', { key: 'л', code: 'KeyK', metaKey: true }],
    ['Greek', { key: 'κ', code: 'KeyK', ctrlKey: true }],
  ])('⌘K goes to Search on a %s keyboard', (_, keys) => {
    signedIn(MEMBER)
    render(<App />)
    expect(fireEvent.keyDown(document.body, keys)).toBe(false) // taken
    expect(screen.getByRole('combobox', { name: 'Search Cards' })).toHaveFocus()
  })

  it('leaves AltGr and K alone: it types a letter on some keyboards', () => {
    signedIn(MEMBER)
    render(<App />)
    expect(fireEvent.keyDown(document.body, { key: 'ł', code: 'KeyK', ctrlKey: true, altKey: true })).toBe(true)
    expect(fireEvent.keyDown(document.body, { key: 'k', code: 'KeyK', ctrlKey: true, altKey: true })).toBe(true)
    expect(screen.getByRole('combobox', { name: 'Search Cards' })).not.toHaveFocus()
  })

  it('⌘, opens Settings on a Russian keyboard too, and not from another sign in the place of the comma', () => {
    signedIn(MEMBER)
    render(<App />)
    expect(fireEvent.keyDown(document.body, { key: 'w', code: 'Comma', metaKey: true })).toBe(true) // Dvorak: ⌘W
    expect(window.location.pathname).toBe('/')
    expect(fireEvent.keyDown(document.body, { key: 'б', code: 'Comma', metaKey: true })).toBe(false)
    expect(window.location.pathname).toMatch(/^\/settings/)
  })

  it('focuses on Ctrl-K and on Cmd-K', async () => {
    signedIn(MEMBER)
    const user = userEvent.setup()
    render(<App />)
    const input = screen.getByRole('combobox', { name: 'Search Cards' })
    await user.keyboard('{Control>}k{/Control}')
    expect(input).toHaveFocus()
    input.blur()
    await user.keyboard('{Meta>}k{/Meta}')
    expect(input).toHaveFocus()
  })

  it('filters by title and summary, navigates with arrows, Enter jumps to the Card', async () => {
    signedIn(MEMBER)
    const focus = vi.spyOn(boardBridge, 'focus')
    const user = userEvent.setup()
    render(<App />)
    await user.keyboard('{Control>}k{/Control}')
    await user.keyboard('DECODERS')
    const list = screen.getByRole('listbox')
    const options = within(list).getAllByRole('option')
    expect(options.map((o) => o.textContent)).toEqual(['Decodersminimum weight', 'Surface code thresholdabout decoders'])
    expect(options[0]).toHaveAttribute('aria-selected', 'true')
    await user.keyboard('{ArrowDown}')
    expect(options[1]).toHaveAttribute('aria-selected', 'true')
    await user.keyboard('{Enter}')
    expect(focus).toHaveBeenCalledWith('card', 'c1')
    expect(screen.queryByRole('listbox')).toBeNull()
  })

  it('closes on Esc and returns focus to the field, and on an outside click', async () => {
    signedIn(MEMBER)
    const user = userEvent.setup()
    render(<App />)
    const input = screen.getByRole('combobox', { name: 'Search Cards' })
    await user.click(input)
    await user.keyboard('noise')
    expect(screen.getByRole('listbox')).toBeInTheDocument()
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('listbox')).toBeNull()
    expect(input).toHaveFocus()
    await user.keyboard('{Backspace}')
    expect(screen.getByRole('listbox')).toBeInTheDocument()
    await user.click(document.body)
    expect(screen.queryByRole('listbox')).toBeNull()
  })

  it('says when nothing matches', async () => {
    signedIn(MEMBER)
    const user = userEvent.setup()
    render(<App />)
    await user.type(screen.getByRole('combobox', { name: 'Search Cards' }), 'zzz')
    expect(screen.getByText('No Cards match.')).toBeInTheDocument()
  })
})

describe('toasts that hold typed words', () => {
  const as = (member: Member): SessionSnapshot => ({ status: 'signed_in', member })
  const held = () => useToasts.getState().items.map((t) => t.text)
  /** Signed in as Mei with words held in a toast; `next` then plays the session on. */
  const start = () => {
    h.session = as(MEMBER)
    const view = render(<App />)
    act(() => void toasts.show({ message: 'x', text: 'Mei’s words' }))
    return (session: SessionSnapshot) => {
      h.session = session
      view.rerender(<App />)
    }
  }
  afterEach(() => {
    clearSigningOut()
    act(() => toasts.clear())
  })

  it('stay when the session ends and the same Member signs in again, and go for another one', () => {
    const next = start()
    next({ status: 'signed_out' })
    next(as(MEMBER))
    expect(held()).toEqual(['Mei’s words'])
    next({ status: 'signed_out' })
    next(as(ADMIN))
    expect(held()).toEqual([])
  })

  it('go when the Member signs out, whoever signs in next', () => {
    const next = start()
    noteSigningOut()
    next({ status: 'signed_out' })
    expect(held()).toEqual([])
    // Words that only surfaced after the sign-out are not kept either.
    act(() => void toasts.show({ message: 'x', text: 'late words' }))
    next(as(MEMBER))
    expect(held()).toEqual([])
  })
})

describe('a move from the desktop app on a server this window knows to be empty', () => {
  let uninstall: (() => void) | null = null
  afterEach(() => {
    uninstall?.()
    resetPendingMove()
  })
  const open = async (member: Member) => {
    uninstall = installDesktop({
      moveHandover: async () => ({ name: 'Tutorial', size: 10, sent: true }),
      moveFile: async () => new Uint8Array(1),
      moveDone: async () => {},
    })
    h.ws = { status: 'ready', kind: 'team', preset: null, empty: true }
    h.session = { status: 'signed_in', member }
    go('/settings')
    render(<App />)
    await act(async () => {})
  }

  it('an Admin is not asked to confirm that it is here', async () => {
    await open(ADMIN)
    expect(screen.queryByRole('button', { name: 'Confirm it is here' })).toBeNull()
    expect(screen.queryByTestId('pending-move-bar')).toBeNull()
  })

  it('a Member reads that it was not brought in, which is true', async () => {
    await open(MEMBER)
    expect(screen.getByTestId('pending-move-bar')).toHaveTextContent('only an Admin of an empty Team server can bring it in')
  })
})

describe('words that were not saved, on a screen without a Board or a Page', () => {
  afterEach(() => act(() => toasts.clear()))

  it('are shown, without the other notices', async () => {
    h.session = { status: 'signed_in', member: MEMBER }
    go('/settings')
    render(<App />)
    act(() => {
      toasts.show({ message: 'Exported “x”.' })
      toasts.show({ message: 'Not saved.', text: 'my words' })
    })
    expect(screen.getByRole('textbox', { name: 'What you typed' })).toHaveValue('my words')
    expect(screen.getAllByTestId('toast')).toHaveLength(1)
  })
})
