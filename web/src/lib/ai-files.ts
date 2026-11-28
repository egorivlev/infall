// Files and a folder the Member gives the sidebar's Claude Code for one Conversation (desktop.md, M21). The page
// hands bytes to the desktop app, which keeps them; this holds only what the page shows: names, sizes, the folder's
// display name. Nothing is stored. A browser or an older app has no such commands: `available()` is false.
import { createStore } from 'zustand/vanilla'
import { ApiError } from './http'
import type { InfallDesktop } from './types'

export const MAX_FILES = 20
export const MAX_FILE_BYTES = 30 * 1024 * 1024
export const MAX_TOTAL_BYTES = 200 * 1024 * 1024

export type AiFile = { id: string; name: string; size: number }
export type ConversationFiles = { items: AiFile[]; folder: string | null; /** it had a file or a folder at some moment and has not been forgotten since */ earlier: boolean }
/** What the page has of a file: a `File` fits. */
export type PickedFile = { name: string; size: number; arrayBuffer?: () => Promise<ArrayBuffer>; bytes?: () => Promise<Uint8Array> }

const NONE: ConversationFiles = { items: [], folder: null, earlier: false }

async function bytesOf(file: PickedFile): Promise<Uint8Array> {
  if (file.bytes) return file.bytes()
  if (file.arrayBuffer) return new Uint8Array(await file.arrayBuffer())
  return new Uint8Array(await new Response(file as unknown as Blob).arrayBuffer())
}

// The bridge's own sentence when it gave one; else ours.
function refusal(e: unknown, fallback: string): ApiError {
  const text = e instanceof Error ? e.message : typeof e === 'string' ? e : ''
  return new ApiError(400, 'files', text.trim() === '' ? fallback : text.trim().slice(0, 300))
}

export function createAiFiles(desktop: () => InfallDesktop | undefined) {
  const store = createStore<{ byConversation: Record<string, ConversationFiles> }>(() => ({ byConversation: {} }))

  function claude(): InfallDesktop['claude'] | null {
    const c = desktop()?.claude
    return c && c.addFile && c.removeFile && c.openFolder && c.closeFolder && c.forget ? c : null
  }
  function bridge(): Required<Pick<InfallDesktop['claude'], 'addFile' | 'removeFile' | 'openFolder' | 'closeFolder' | 'forget'>> {
    const c = claude()
    if (!c) throw new ApiError(409, 'no_bridge', 'Files can only be added in the desktop app.')
    return c as never
  }

  // Bumped by `forget`: an answer from the bridge that was asked before it is too late to count.
  const epoch = new Map<string, number>()
  const epochOf = (conversation: string) => epoch.get(conversation) ?? 0

  const get = (conversation: string): ConversationFiles => store.getState().byConversation[conversation] ?? NONE
  const has = (conversation: string): boolean => {
    const s = get(conversation)
    return s.items.length > 0 || s.folder !== null
  }
  function set(conversation: string, to: (s: ConversationFiles) => ConversationFiles) {
    const was = to(get(conversation))
    const next = { ...was, earlier: was.earlier || was.items.length > 0 || was.folder !== null }
    const rest = { ...store.getState().byConversation }
    if (!next.earlier) delete rest[conversation]
    else rest[conversation] = next
    store.setState({ byConversation: rest })
  }

  async function add(conversation: string, picked: readonly PickedFile[]): Promise<void> {
    const c = bridge()
    const have = get(conversation).items
    if (have.length + picked.length > MAX_FILES) throw new ApiError(400, 'files', `A Conversation can have at most ${MAX_FILES} files.`)
    for (const f of picked) {
      if (f.size > MAX_FILE_BYTES) throw new ApiError(400, 'files', `“${f.name}” is over 30 MB, the most one file can be.`)
    }
    const total = have.reduce((n, f) => n + f.size, 0) + picked.reduce((n, f) => n + f.size, 0)
    if (total > MAX_TOTAL_BYTES) throw new ApiError(400, 'files', 'The files together can be at most 200 MB.')
    const asked = epochOf(conversation)
    for (const f of picked) {
      if (epochOf(conversation) !== asked) return
      let made: AiFile
      try {
        made = await c.addFile(conversation, { name: f.name, bytes: await bytesOf(f) })
      } catch (e) {
        throw refusal(e, `“${f.name}” could not be added.`)
      }
      if (epochOf(conversation) !== asked) {
        // The Conversation was forgotten meanwhile: forget it again, so what landed and the app's mark go too.
        await Promise.resolve(c.forget(conversation)).catch(() => {})
        return
      }
      set(conversation, (s) => ({ ...s, items: [...s.items, { id: made.id, name: made.name, size: made.size }] }))
    }
  }

  async function remove(conversation: string, id: string): Promise<void> {
    try {
      await bridge().removeFile(conversation, id)
    } catch (e) {
      throw refusal(e, 'That file could not be taken away.')
    }
    set(conversation, (s) => ({ ...s, items: s.items.filter((f) => f.id !== id) }))
  }

  async function openFolder(conversation: string): Promise<void> {
    const c = bridge()
    const asked = epochOf(conversation)
    let chosen: { name: string } | null
    try {
      chosen = await c.openFolder(conversation)
    } catch (e) {
      throw refusal(e, 'That folder could not be opened.')
    }
    if (epochOf(conversation) !== asked) {
      if (chosen) await Promise.resolve(c.forget(conversation)).catch(() => {})
      return
    }
    if (chosen) set(conversation, (s) => ({ ...s, folder: chosen.name }))
  }

  async function closeFolder(conversation: string): Promise<void> {
    try {
      await bridge().closeFolder(conversation)
    } catch (e) {
      throw refusal(e, 'The folder could not be closed.')
    }
    set(conversation, (s) => ({ ...s, folder: null }))
  }

  /** New Conversation: the app deletes its files and forgets its folder. Never fails: there is nothing to tell the Member. */
  async function forget(conversation: string): Promise<void> {
    epoch.set(conversation, epochOf(conversation) + 1)
    set(conversation, () => NONE)
    const c = claude()
    if (c) await Promise.resolve(c.forget!(conversation)).catch(() => {})
  }

  /** The names Claude can read in this Conversation, or null when there are none. */
  function describe(conversation: string): { names: string[]; folder: string | null; earlier: boolean } | null {
    const s = get(conversation)
    return s.earlier ? { names: s.items.map((f) => f.name), folder: s.folder, earlier: s.items.length === 0 && s.folder === null } : null
  }
  /** It had a file or a folder at some moment and has not been forgotten: it still counts as one with files. */
  const ever = (conversation: string): boolean => get(conversation).earlier

  return { store, available: () => claude() !== null, get, has, ever, add, remove, openFolder, closeFolder, forget, describe }
}

export type AiFiles = ReturnType<typeof createAiFiles>
