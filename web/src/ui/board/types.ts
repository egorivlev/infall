import type { Edge, Node } from '@xyflow/react'
import type { CardVM, ConnectionVM, FrameVM } from '../../lib'

/** `kept`: selected with Space, whatever has the focus (uiStore.ts). */
export type CardNodeType = Node<{ card: CardVM; kept: boolean }, 'card'>
export type FrameNodeType = Node<{ frame: FrameVM; count: number; kept: boolean }, 'frame'>
export type BoardNode = CardNodeType | FrameNodeType
export type ConnectionEdgeType = Edge<{ conn: ConnectionVM }, 'connection'>
