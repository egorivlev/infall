import { forYou, useWorkspace } from '../../lib'
import type { ForYouItem } from '../../lib'
import { pagePanel } from '../bridge'
import { useOnBoard } from '../shell/useOnBoard'

/** Opens the Page of the mention's Card at the Comment, and marks it (and every older one) as seen. */
export function useOpenMention(): (item: ForYouItem) => void {
  const onBoard = useOnBoard()
  const readOnly = useWorkspace().readOnly === true
  return (item: ForYouItem) => {
    onBoard(() => pagePanel.open(item.card, { comment: item.comment }))
    if (!item.seen && !readOnly) void Promise.resolve(forYou.seen(item.comment)).catch(() => {})
  }
}
