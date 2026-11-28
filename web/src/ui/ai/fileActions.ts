import { ai } from '../../lib'
import { sidebarState } from './state'

/** Runs one of the file actions; what it refuses with is shown where a question's refusal is shown. */
export function attempt(action: Promise<unknown>): void {
  sidebarState.setError('')
  action.catch((e: unknown) => sidebarState.setError(e instanceof Error && e.message.trim() !== '' ? e.message : 'That could not be done.'))
}

/** Adds what was picked or dropped; a folder dragged in comes as a file the app cannot copy, and says so itself. */
export function addPicked(list: FileList | File[] | null | undefined): void {
  const picked = list ? Array.from(list) : []
  if (picked.length === 0) return
  attempt(Promise.resolve().then(() => ai.files.add(picked)))
}
