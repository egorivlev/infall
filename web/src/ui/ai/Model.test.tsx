import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { vi } from 'vitest'

const fake = await vi.hoisted(async () => (await import('./testkit')).createFakeAiLib())
vi.mock('../../lib', () => fake.module())

const { AiSidebar } = await import('./AiSidebar')
const { sidebarState } = await import('./state')
const { CLAUDE, OPENROUTER, answer, asked } = await import('./testkit')

const { ai, aiStore, modelStore } = fake

const settle = () => act(async () => {})
const renderSidebar = () => render(<AiSidebar branch="main" />)
const picker = () => screen.getByRole('combobox', { name: 'Model' }) as HTMLSelectElement

beforeEach(() => fake.reset())
afterEach(() => {
  cleanup()
  act(() => sidebarState.reset())
})

describe('the model picker', () => {
  it('Claude Code in the desktop app: Default, Opus, Sonnet, Haiku and Other…, asking the app what is chosen', async () => {
    renderSidebar()
    await settle()
    expect(ai.model.refresh).toHaveBeenCalled()
    expect([...picker().options].map((o) => o.textContent)).toEqual(['Default', 'Opus', 'Sonnet', 'Haiku', 'Other…'])
    expect(picker().selectedOptions[0].textContent).toBe('Default')
  })

  it('a saved full model id is in the Model id field, and Use keeps it', async () => {
    act(() => modelStore.setState({ model: 'claude-opus-4-5', loaded: true }))
    renderSidebar()
    const field = screen.getByRole('textbox', { name: 'Model id' }) as HTMLInputElement
    expect(field.value).toBe('claude-opus-4-5')
    fireEvent.click(screen.getByRole('button', { name: 'Use' }))
    await settle()
    expect(ai.model.set).toHaveBeenLastCalledWith('claude-opus-4-5')
  })

  it('is not shown when the app has no model commands, or on OpenRouter', () => {
    ai.model.available.mockReturnValue(false)
    renderSidebar()
    expect(screen.queryByRole('combobox', { name: 'Model' })).toBeNull()
    cleanup()
    ai.model.available.mockReturnValue(true)
    aiStore.setState({ setup: OPENROUTER })
    renderSidebar()
    expect(screen.queryByRole('combobox', { name: 'Model' })).toBeNull()
  })

  it('shows the current choice', async () => {
    act(() => modelStore.setState({ model: 'sonnet', loaded: true }))
    renderSidebar()
    expect(picker().selectedOptions[0].textContent).toBe('Sonnet')
  })

  it('choosing a model calls setModel with its alias, and Default with null', async () => {
    renderSidebar()
    fireEvent.change(picker(), { target: { value: 'opus' } })
    await settle()
    expect(ai.model.set).toHaveBeenLastCalledWith('opus')
    expect(picker().selectedOptions[0].textContent).toBe('Opus')
    fireEvent.change(picker(), { target: { value: '__default__' } })
    await settle()
    expect(ai.model.set).toHaveBeenLastCalledWith(null)
    expect(picker().selectedOptions[0].textContent).toBe('Default')
  })

  it('Other… asks for a full model id and sets it', async () => {
    renderSidebar()
    fireEvent.change(picker(), { target: { value: '__other__' } })
    expect(ai.model.set).not.toHaveBeenCalled()
    fireEvent.change(screen.getByRole('textbox', { name: 'Model id' }), { target: { value: ' claude-opus-4-5 ' } })
    fireEvent.click(screen.getByRole('button', { name: 'Use' }))
    await settle()
    expect(ai.model.set).toHaveBeenCalledWith('claude-opus-4-5')
    expect(picker().selectedOptions[0].textContent).toBe('Other: claude-opus-4-5')
  })

  it('says why when the model is refused', async () => {
    ai.model.set.mockRejectedValueOnce(new Error('That is not a model name.'))
    renderSidebar()
    fireEvent.change(picker(), { target: { value: '__other__' } })
    fireEvent.change(screen.getByRole('textbox', { name: 'Model id' }), { target: { value: 'bad value' } })
    fireEvent.click(screen.getByRole('button', { name: 'Use' }))
    await settle()
    expect(screen.getByText('That is not a model name.')).toBeInTheDocument()
  })

  it("the tooltip names the model that wrote the latest answer", () => {
    aiStore.setState({ setup: CLAUDE })
    fake.show([asked('Hi'), answer('Hello', { model: 'claude-opus-4-5' })])
    renderSidebar()
    expect(screen.getByText('Claude Code')).toHaveAttribute('title', 'Claude Code 2.1.0 · Latest answer: claude-opus-4-5')
  })
})
