import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const fake = await vi.hoisted(async () => (await import('./testkit')).createFakeAiLib())
vi.mock('../../lib', () => fake.module())

const { AiSidebar } = await import('./AiSidebar')
const { sidebarState } = await import('./state')
const { ApiError } = await import('../../lib/http')
const { CLAUDE, OPENROUTER, none } = await import('./testkit')

const { ai, aiStore } = fake
const EARLIER = 'Claude read your files earlier in this Conversation. Suggestions it makes are shown only to you until you share them.'
const LINE = 'Claude can read these files, and everything in the folder. Suggestions it makes now are shown only to you until you share them.'

const settle = () => act(async () => {})
const renderSidebar = () => render(<AiSidebar branch="main" />)
const input = () => screen.getByTestId('ai-file-input') as HTMLInputElement
const aside = () => screen.getByRole('complementary', { name: 'AI' })
const file = (name: string, size = 2048) => new File([new Uint8Array(size)], name)
const pick = (...files: File[]) => fireEvent.change(input(), { target: { files } })
const dropData = (files: File[], types = ['Files']) => ({ dataTransfer: { types, files } })

beforeEach(() => fake.reset())
afterEach(() => {
  cleanup()
  act(() => sidebarState.reset())
})

describe('where it is offered', () => {
  it('Claude Code in the desktop app: Add files… and Open folder…, and no line yet', () => {
    renderSidebar()
    expect(screen.getByRole('button', { name: 'Add files…' })).toBeEnabled()
    expect(screen.getByRole('button', { name: 'Open folder…' })).toBeEnabled()
    expect(input()).toHaveAttribute('multiple')
    expect(screen.queryByText(LINE)).toBeNull()
  })

  it('not on OpenRouter, not without an AI, not in a browser or an older app', () => {
    aiStore.setState({ setup: OPENROUTER })
    renderSidebar()
    expect(screen.queryByRole('button', { name: 'Add files…' })).toBeNull()
    expect(screen.queryByTestId('ai-file-input')).toBeNull()
    act(() => aiStore.setState({ setup: none('browser_no_key') }))
    expect(screen.queryByRole('button', { name: 'Open folder…' })).toBeNull()
    act(() => aiStore.setState({ setup: CLAUDE }))
    expect(screen.getByRole('button', { name: 'Open folder…' })).toBeInTheDocument()
    cleanup()
    ai.files.available.mockReturnValue(false)
    renderSidebar()
    expect(screen.queryByRole('button', { name: 'Open folder…' })).toBeNull()
  })

  it('does not take a drop on OpenRouter', () => {
    aiStore.setState({ setup: OPENROUTER })
    renderSidebar()
    fireEvent.dragEnter(aside(), dropData([file('a.pdf')]))
    expect(screen.queryByTestId('ai-drop-target')).toBeNull()
    fireEvent.drop(aside(), dropData([file('a.pdf')]))
    expect(ai.files.add).not.toHaveBeenCalled()
  })
})

describe('files', () => {
  it('adding shows a chip with name and size, and the line about what Claude can read', async () => {
    renderSidebar()
    pick(file('paper.pdf', 2048), file('data.csv', 500))
    await settle()
    expect(ai.files.add).toHaveBeenCalledOnce()
    expect((ai.files.add.mock.calls[0]![0] as unknown as File[]).map((f) => f.name)).toEqual(['paper.pdf', 'data.csv'])
    const group = within(screen.getByRole('group', { name: 'Files Claude can read' }))
    expect(group.getByText('paper.pdf')).toBeInTheDocument()
    expect(group.getByText('2 KB')).toBeInTheDocument()
    expect(group.getByText('500 bytes')).toBeInTheDocument()
    expect(screen.getByText(LINE)).toBeInTheDocument()
    expect(screen.queryByText(/what links in it point to/)).toBeNull()
  })

  it('the ✕ on a chip takes that file away; with nothing left the line goes', async () => {
    renderSidebar()
    pick(file('a.txt'), file('b.txt'))
    await settle()
    fireEvent.click(screen.getByRole('button', { name: 'Take away the file a.txt' }))
    await settle()
    expect(ai.files.remove).toHaveBeenCalledExactlyOnceWith('f0')
    expect(screen.queryByText('a.txt')).toBeNull()
    expect(screen.getByText(LINE)).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Take away the file b.txt' }))
    await settle()
    // Once given, always held: the line changes, it does not go.
    expect(screen.queryByText(LINE)).toBeNull()
    expect(screen.getByText(EARLIER)).toBeInTheDocument()
  })

  it('the earlier line is not shown before any file was given', () => {
    renderSidebar()
    expect(screen.queryByText(EARLIER)).toBeNull()
  })

  it('the ✕ buttons wait while an answer is being written, and so do the add buttons and a drop', async () => {
    renderSidebar()
    pick(file('a.txt'))
    await settle()
    act(() => aiStore.setState({ busy: true }))
    expect(screen.getByRole('button', { name: 'Take away the file a.txt' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Add files…' })).toBeDisabled()
    ai.files.add.mockClear()
    fireEvent.dragEnter(aside(), dropData([]))
    expect(screen.queryByTestId('ai-drop-target')).toBeNull()
    fireEvent.drop(aside(), dropData([file('late.txt')]))
    expect(ai.files.add).not.toHaveBeenCalled()
    act(() => aiStore.setState({ busy: false }))
    expect(screen.getByRole('button', { name: 'Take away the file a.txt' })).toBeEnabled()
  })

  it('a refusal over a limit is shown as the sentence, and nothing is added', async () => {
    ai.files.add.mockRejectedValueOnce(new ApiError(400, 'files', 'A Conversation can have at most 20 files.'))
    renderSidebar()
    pick(file('x.txt'))
    await settle()
    expect(screen.getByRole('alert')).toHaveTextContent('A Conversation can have at most 20 files.')
    expect(screen.queryByText('x.txt')).toBeNull()
  })

  it('what the bridge refuses with is shown in its own words', async () => {
    ai.files.add.mockRejectedValueOnce(new Error('That file could not be read.'))
    renderSidebar()
    pick(file('x.txt'))
    await settle()
    expect(screen.getByRole('alert')).toHaveTextContent('That file could not be read.')
  })
})

describe('dropping', () => {
  it('shows a drop target while files are over the sidebar, adds them on drop, and hides it', async () => {
    renderSidebar()
    fireEvent.dragEnter(aside(), dropData([]))
    expect(screen.getByTestId('ai-drop-target')).toHaveTextContent('Drop files for Claude to read')
    expect(aside()).toHaveClass('is-dropping')
    fireEvent.drop(aside(), dropData([file('dropped.pdf')]))
    await settle()
    expect(screen.queryByTestId('ai-drop-target')).toBeNull()
    expect((ai.files.add.mock.calls[0]![0] as unknown as File[]).map((f) => f.name)).toEqual(['dropped.pdf'])
    expect(screen.getByText('dropped.pdf')).toBeInTheDocument()
  })

  it('leaving the sidebar hides the target; dragging text over it does nothing', () => {
    renderSidebar()
    fireEvent.dragEnter(aside(), dropData([], ['text/plain']))
    expect(screen.queryByTestId('ai-drop-target')).toBeNull()
    fireEvent.dragEnter(aside(), dropData([]))
    fireEvent.dragLeave(aside(), { relatedTarget: document.body })
    expect(screen.queryByTestId('ai-drop-target')).toBeNull()
  })
})

describe('a folder', () => {
  it('Open folder… shows one chip with its name, the line, and the help about links; ✕ closes it', async () => {
    renderSidebar()
    fireEvent.click(screen.getByRole('button', { name: 'Open folder…' }))
    await settle()
    expect(ai.files.openFolder).toHaveBeenCalledOnce()
    const group = within(screen.getByRole('group', { name: 'Files Claude can read' }))
    expect(group.getByText('Notes')).toBeInTheDocument()
    expect(screen.getByText(LINE)).toBeInTheDocument()
    expect(screen.getByText('Claude can read everything in the folder, and what links in it point to.')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Close folder' }))
    await settle()
    expect(ai.files.closeFolder).toHaveBeenCalledOnce()
    expect(screen.queryByText(LINE)).toBeNull()
    expect(screen.getByText(EARLIER)).toBeInTheDocument()
  })

  it('a folder the app refuses is shown as its sentence', async () => {
    ai.files.openFolder.mockRejectedValueOnce(new Error('Choose a folder inside your home folder, not the home folder itself.'))
    renderSidebar()
    fireEvent.click(screen.getByRole('button', { name: 'Open folder…' }))
    await settle()
    expect(screen.getByRole('alert')).toHaveTextContent('Choose a folder inside your home folder')
  })
})
