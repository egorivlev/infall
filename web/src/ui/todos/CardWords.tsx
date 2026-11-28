import { TitleText } from '../page/TitleText'

/** Where a mention is: the Card's title on the open Branch, else that it was removed (its thread is kept). */
export function CardWords({ card, cards }: { card: string; cards: readonly { id: string; title: string }[] }) {
  const found = cards.find((c) => c.id === card)
  if (!found) return <>a Card that was removed</>
  return (
    <>
      the Card “<TitleText title={found.title} />”
    </>
  )
}
