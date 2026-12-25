// M18: words for a moved Local Workspace (team-move.md, decision 3), and the first screen of an empty Team server.
import { create } from 'zustand'
import type { ImportResult } from '../../lib'

/** "lab.example.org" from "https://lab.example.org"; the text as it is when it is not an address. */
export function hostOf(origin: string): string {
  try {
    return new URL(origin).host || origin
  } catch {
    return origin
  }
}

/** The bar's line. Contract B gives no address: without `moved_to` the server stays unnamed. */
export function movedLine(movedTo: string | null): string {
  return movedTo ? `Moved to ${hostOf(movedTo)}. This copy is read-only.` : 'Moved to a Team server. This copy is read-only.'
}

/** The Kind line in Settings → Workspace. */
export function movedWords(movedTo: string | null): string {
  return movedTo ? `Local Workspace, moved to ${hostOf(movedTo)}. This copy is read-only.` : 'Local Workspace, moved to a Team server. This copy is read-only.'
}

/** The page cannot open the server itself: the desktop app's start screen can. */
export const OPEN_ON_SERVER_HINT = 'Goes back to the start screen, where this Workspace’s row has Open on the server.'

/**
 * `earlier`: sent by a page before this one; `connection`: the connection was lost; `answer`: none that could be read;
 * `error`: the server's own 5xx, which does not say whether it had brought the Workspace in by then.
 */
export type WhyAsking = 'earlier' | 'connection' | 'answer' | 'error'

/** Where bringing in a Workspace file stands on the first screen. */
export type ImportStage =
  | { kind: 'choose' }
  | { kind: 'sending'; what: string; sent: number; total: number }
  /**
   * The file was sent and no answer says what became of it: the server is being asked.
   */
  | { kind: 'checking'; what: string; why: WhyAsking }
  /**
   * It could not be asked. `failure` is the sentence to show if it turns out not to be in; null for a file sent by an
   * earlier page, which is then simply offered again.
   */
  | { kind: 'unknown'; what: string; fromDesktop: boolean; why: WhyAsking; failure: string | null }
  /** `advice`: what to do about it, when it is not the usual. */
  | { kind: 'failed'; text: string; fromDesktop: boolean; advice?: string }
  | { kind: 'done'; result: ImportResult }

/** The first screen stays up after an import, so its answer can be read, until the Admin goes on to the Board. */
export const useFirstScreen = create<{ holding: boolean; imported?: boolean; bringing?: { by: string; stage: ImportStage } }>(() => ({ holding: false }))
// `bringing`: kept here, not in the screen, so that leaving the screen and coming back does not lose a file on its way.
// `imported`: a Workspace file was brought in in this window — its Admin knows Infall, so the Tour is not offered.

/** Why the file of a move was not sent: how large it is, what the server takes, and what can be changed there. */
export function tooLargeLine(name: string, size: number, limit: number): string {
  const same = formatSize(size) === formatSize(limit) // rounded: only the bytes tell them apart
  const say = (bytes: number) => (same ? `${bytes.toLocaleString('en-US')} bytes` : formatSize(bytes))
  return `${name} is ${say(size)}, and this server takes a Workspace file of at most ${say(limit)}. An Admin of the server can raise that with the setting INFALL_MAX_IMPORT_MB and restart the server.`
}

/** "830 KB", "2.4 MB", "1.1 GB"; "512 bytes". Powers of 1024, one decimal under 10. */
export function formatSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return ''
  if (bytes < 1024) return `${Math.round(bytes)} ${Math.round(bytes) === 1 ? 'byte' : 'bytes'}`
  const units = ['KB', 'MB', 'GB', 'TB']
  let v = bytes / 1024
  let u = 0
  while (v >= 1024 && u < units.length - 1) {
    v /= 1024
    u++
  }
  return `${v < 10 ? v.toFixed(1).replace(/\.0$/, '') : Math.round(v)} ${units[u]}`
}
