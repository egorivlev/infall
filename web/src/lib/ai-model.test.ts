import { describe, expect, it } from 'vitest'
import { createAiModel } from './ai-model'
import { fakeDesktop } from './testing'
import type { InfallDesktop } from './types'

function make(desk: InfallDesktop | undefined = fakeDesktop()) {
  return { model: createAiModel(() => desk), desk: desk as ReturnType<typeof fakeDesktop> }
}

describe('the model for Claude Code', () => {
  it('is available only when the bridge has model and setModel', () => {
    expect(make().model.available()).toBe(true)
    expect(createAiModel(() => undefined).available()).toBe(false)
    const old = fakeDesktop()
    delete (old.claude as { setModel?: unknown }).setModel
    expect(createAiModel(() => old).available()).toBe(false)
  })

  it('reads the choice from the app', async () => {
    const { model, desk } = make()
    desk.model = 'haiku'
    await model.refresh()
    expect(model.store.getState()).toEqual({ model: 'haiku', loaded: true })
  })

  it('sets and clears it through the bridge', async () => {
    const { model, desk } = make()
    await model.set('claude-opus-4-5')
    await model.set(null)
    expect(desk.modelCalls).toEqual(['claude-opus-4-5', null])
    expect(model.store.getState().model).toBeNull()
  })

  it('refuses a value the app would refuse, without asking the app', async () => {
    const { model, desk } = make()
    for (const bad of ['', 'a b', 'a=b', 'a/b', 'x'.repeat(81)]) {
      await expect(model.set(bad)).rejects.toMatchObject({ code: 'bad_request' })
    }
    expect(desk.modelCalls).toEqual([])
  })

  it('keeps what is shown when the app refuses', async () => {
    const { model, desk } = make()
    await model.set('opus')
    desk.claude.setModel = async () => {
      throw new Error('No.')
    }
    await expect(model.set('sonnet')).rejects.toThrow('No.')
    expect(model.store.getState().model).toBe('opus')
  })
})
