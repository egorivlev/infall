// The line of counts at the bottom left of the Board says what Cards show at this zoom, and only what they show.
import { ReactFlowProvider } from '@xyflow/react'
import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'

const zoom = vi.hoisted(() => ({ level: 'full' as 'full' | 'compact' | 'tile' }))
vi.mock('./useZoomLevel', () => ({ useZoomLevel: () => zoom.level }))
const { ZoomHud } = await import('./ZoomHud')

afterEach(cleanup)

it.each([
  ['full', 'full Cards'],
  ['compact', 'title and status'],
  ['tile', 'zoomed out — title and status'],
] as const)('%s: %s', (level, words) => {
  zoom.level = level
  render(
    <ReactFlowProvider>
      <ZoomHud cards={5} frames={1} onFit={() => {}} />
    </ReactFlowProvider>,
  )
  expect(screen.getByText(words)).toBeInTheDocument()
  expect(screen.getByText('5 Cards · 1 Frame')).toBeInTheDocument()
})
