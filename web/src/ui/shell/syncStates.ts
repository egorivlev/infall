import type { BoardStatus } from '../../lib'

/** The word for each state of the Board's connection, wherever it is said (the rail, the Page's header). */
export const SYNC_STATES: Record<BoardStatus, { word: string; tone: 'ok' | 'warn' | 'off' }> = {
  live: { word: 'Synced', tone: 'ok' },
  reconnecting: { word: 'Reconnecting…', tone: 'warn' },
  error: { word: 'Offline', tone: 'off' },
  loading: { word: 'Connecting…', tone: 'warn' },
  idle: { word: 'Connecting…', tone: 'warn' },
}
