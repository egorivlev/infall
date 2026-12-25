// What a Member has written of a Comment and not sent. A Page that closes, or another screen, takes the field away and
// not the words: they are in it again when the Page opens again, for as long as this window lives, and so is whether
// they are on their way, so that they are not sent twice. They are for the Member who wrote them alone, like the typed
// words in toasts (board/toastStore.ts): gone when that Member signs out or another one signs in; a session that merely
// ended leaves them to the same Member.
import { create } from 'zustand'
import { newId } from '../../../lib/ops'
import { sessionStore } from '../../../lib/session-store'
import { signingOut } from '../../shell/sessionEnd'
import { holdUnsent } from '../../unsent'

export type Draft = {
  card: string
  /** Null when the field holds nothing of the Member's own. */
  text: string | null
  /** Sent, and not answered yet: which sending it is. */
  sending?: number
  /** Why it was not sent, or not taken; '' when there is nothing to say. */
  failure?: string
}
/** What was sent and not taken, as far as is known: without an answer it may be in all the same, under this id. */
type Sent = { id: string; text: string }
type DraftState = {
  member: string | null
  by: Readonly<Record<string, Draft>>
  /** By field, the last one sent last; kept also when the field is emptied. */
  sent: Readonly<Record<string, readonly Sent[]>>
}

let sendings = 0
const useDrafts = create<DraftState>(() => ({ member: null, by: {}, sent: {} }))

/** The field for a new Comment on a Card, and the one that changes a Comment. */
export const newOn = (card: string) => `new:${card}`
export const changeOf = (comment: string) => `change:${comment}`

/** What `member` left in this field, or undefined. */
export const useDraft = (member: string, field: string) => useDrafts((s) => (s.member === member ? s.by[field] : undefined))

const of = (member: string) => {
  const s = useDrafts.getState()
  return s.member === member ? s.by : {}
}

const sentFrom = (member: string, field: string): readonly Sent[] => {
  const s = useDrafts.getState()
  return (s.member === member && s.sent[field]) || []
}

/** Nothing for a Member who signed out meanwhile: what is there now is another one's. */
function putSent(member: string, field: string, all: readonly Sent[]) {
  const s = useDrafts.getState()
  if (s.member !== member) return
  const { [field]: _, ...rest } = s.sent
  useDrafts.setState({ sent: all.length === 0 ? rest : { ...rest, [field]: all } })
}

function put(member: string, field: string, d: Draft) {
  const { [field]: _, ...rest } = of(member)
  const nothing = d.text === null && !d.sending && !d.failure
  const s = useDrafts.getState()
  useDrafts.setState({ member, by: nothing ? rest : { ...rest, [field]: d }, sent: s.member === member ? s.sent : {} })
}

export const drafts = {
  /** The field on this Card holds `text` now; null when that is nothing of the Member's own. */
  keep(member: string, field: string, card: string, text: string | null) {
    put(member, field, { card, text, sending: of(member)[field]?.sending })
  },
  /** Says why what the field holds was not sent. */
  fail(member: string, field: string, card: string, failure: string) {
    const now = of(member)[field]
    put(member, field, { card, text: now?.text ?? null, failure })
  },
  /**
   * Sends what the field holds, unless it is on its way already. Resolves true when it was taken and nothing else was
   * typed meanwhile, which stays. `why` puts a failure into words. The same words get the same `id` until they are taken.
   */
  async send(member: string, field: string, post: (id: string) => Promise<unknown>, why: (e: unknown) => string): Promise<boolean> {
    const sent = of(member)[field]
    if (!sent || sent.text === null || sent.sending) return false
    const sending = ++sendings
    const text = sent.text.trim()
    const before = sentFrom(member, field)
    const id = before.find((s) => s.text === text)?.id ?? newId()
    put(member, field, { ...sent, sending, failure: '' })
    putSent(member, field, [...before.filter((s) => s.id !== id), { id, text }])
    let failure = ''
    try {
      await post(id)
    } catch (e) {
      failure = why(e)
    }
    if (failure === '') putSent(member, field, sentFrom(member, field).filter((s) => s.id !== id))
    const now = of(member)[field]
    if (now?.sending !== sending) return false // signed out meanwhile, or the field is gone
    const taken = failure === '' && now.text === sent.text
    put(member, field, { card: now.card, text: taken ? null : now.text, failure })
    return taken
  },
  /** What was sent from this field without an answer is in, when `there` knows its id: only what was typed since stays. */
  arrived(member: string, field: string, there: (id: string) => boolean) {
    const now = of(member)[field]
    const sent = sentFrom(member, field)
    const arrived = sent.filter((s) => there(s.id))
    if (now?.sending || arrived.length === 0) return
    putSent(member, field, sent.filter((s) => !there(s.id)))
    if (!now) return
    const text = arrived.some((s) => s.text === now.text?.trim()) ? null : now.text
    put(member, field, { card: now.card, text, failure: there(sent.at(-1)!.id) ? '' : now.failure })
  },
  /** Takes out what was written on this Card in fields that `gone` says are not there any more. */
  take(member: string, card: string, gone: (field: string) => boolean): string[] {
    const lost = Object.entries(of(member)).filter(([field, d]) => d.card === card && gone(field))
    for (const [field] of lost) put(member, field, { card, text: null })
    return lost.flatMap(([, d]) => d.text ?? [])
  },
}

sessionStore.subscribe((s) => {
  const { member } = useDrafts.getState()
  const theirs = s.status === 'signed_in' ? s.member.id === member : !(s.status === 'signed_out' && signingOut())
  if (member !== null && !theirs) useDrafts.setState({ member: null, by: {}, sent: {} })
})

holdUnsent({
  words: () =>
    Object.values(useDrafts.getState().by)
      .flatMap((d) => d.text ?? [])
      .join('\n\n') || null,
})
