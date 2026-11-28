// The model the sidebar's Claude Code uses on this computer (desktop.md, "The sidebar's model"). The desktop app keeps
// the choice for the device; this only reads it and asks to change it. A browser or an older app has no such commands:
// `available()` is false. null is Claude Code's own default.
import { createStore } from 'zustand/vanilla'
import { ApiError } from './http'
import type { InfallDesktop } from './types'

/** What the app accepts: 1 to 80 characters of letters, digits and . _ : [ ] - (the app checks again). */
export const MODEL_PATTERN = /^[A-Za-z0-9._:[\]-]{1,80}$/

export function createAiModel(desktop: () => InfallDesktop | undefined) {
  const store = createStore<{ model: string | null; loaded: boolean }>(() => ({ model: null, loaded: false }))

  function claude(): { model: () => Promise<string | null>; setModel: (model: string | null) => Promise<void> } | null {
    const c = desktop()?.claude
    return c && typeof c.model === 'function' && typeof c.setModel === 'function' ? { model: () => c.model!(), setModel: (m) => c.setModel!(m) } : null
  }

  const available = (): boolean => claude() !== null

  /** Reads the choice from the app; keeps what is shown when the app does not answer. */
  async function refresh(): Promise<void> {
    const c = claude()
    if (!c) return
    try {
      const model = await c.model()
      store.setState({ model: typeof model === 'string' && MODEL_PATTERN.test(model) ? model : null, loaded: true })
    } catch {
      // The picker shows the last known choice.
    }
  }

  /** Chooses `model` (null: Claude Code's own) for every Workspace on this computer. */
  async function set(model: string | null): Promise<void> {
    const c = claude()
    if (!c) throw new ApiError(409, 'no_bridge', 'The model can only be chosen in the desktop app.')
    const value = model === null ? null : model.trim()
    if (value !== null && !MODEL_PATTERN.test(value)) throw new ApiError(400, 'bad_request', 'That is not a model name.')
    try {
      await c.setModel(value)
    } catch (e) {
      const text = e instanceof Error ? e.message : typeof e === 'string' ? e : ''
      throw new ApiError(400, 'bad_request', text.trim() === '' ? 'The model could not be changed.' : text.trim().slice(0, 300))
    }
    store.setState({ model: value, loaded: true })
  }

  return { store, available, refresh, set }
}
