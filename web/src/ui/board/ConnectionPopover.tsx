import { useViewportStore } from '@xyflow/react'
import type { CardVM, ConnectionVM } from '../../lib'
import { interfacePxPerScreenPx } from '../settings/apply'
import { ConnectionFields } from './ConnectionFields'
import { route } from './geometry'
import { returnFocus } from './focus'
import { ui } from './uiStore'

type Props = {
  conn: ConnectionVM
  from: CardVM
  to: CardVM
  /** Opens this popover again after a Label could not be saved; false when it cannot. */
  onReopen: () => boolean
}

/** Shown under the selected Connection: what there is to change on it. Screen-space, so it stays readable at any zoom. */
export function ConnectionPopover({ conn, from, to, onReopen }: Props) {
  const t = useViewportStore((s) => s.transform)

  const r = route(from, to)
  // The canvas works in screen pixels; the popover sits in the Board element, which the interface scale zooms.
  const k = interfacePxPerScreenPx(document.querySelector('.qb-board') ?? undefined)
  const left = (r.mx * t[2] + t[0]) * k
  const top = (r.my * t[2] + t[1]) * k + 18

  return (
    <div className="qb-popover" style={{ left, top }} role="dialog" aria-label="Connection">
      <ConnectionFields
        conn={conn}
        onLeave={(how, at) => {
          returnFocus(at)
          if (how === 'escape') ui.clearSelection()
        }}
        onDelete={(at) => {
          returnFocus(at)
          ui.clearSelection()
        }}
        onReopen={onReopen}
      />
    </div>
  )
}
