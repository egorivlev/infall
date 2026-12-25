import { afterEach, beforeEach, expect, it, vi } from 'vitest'

const page = globalThis as { infallDesktop?: unknown }
beforeEach(() => {
  vi.resetModules()
  delete window.__infallUnsent
})
afterEach(() => {
  delete page.infallDesktop
})

it('window.__infallUnsent is there in the desktop app only', async () => {
  await import('./unsent')
  expect(window.__infallUnsent).toBeUndefined()
  vi.resetModules()
  page.infallDesktop = {}
  await import('./unsent')
  expect(await window.__infallUnsent!.leave()).toEqual({ lost: false })
})

it('leave() answers also when an editor cannot be ended', async () => {
  page.infallDesktop = {}
  const { holdUnsent } = await import('./unsent')
  const { sync } = await import('../lib/board-sync')
  sync.store.setState((s) => ({ ...s, snapshot: { ...s.snapshot, status: 'live' } }))
  holdUnsent({
    words: () => 'typed',
    send: () => {
      throw new Error('broken')
    },
  })
  expect(await window.__infallUnsent!.leave()).toEqual({ lost: true })
})

it('the page does not ask by itself once the app has said that it may go', async () => {
  page.infallDesktop = {}
  const { holdUnsent } = await import('./unsent')
  holdUnsent({ words: () => 'typed' })
  const asks = () => {
    const e = new Event('beforeunload', { cancelable: true })
    window.dispatchEvent(e)
    return e.defaultPrevented
  }
  expect(await window.__infallUnsent!.leave()).toEqual({ lost: true })
  expect(asks()).toBe(true) // the Member may still stay: a reload would lose the words
  window.__infallUnsent!.go()
  expect(asks()).toBe(false)
})
