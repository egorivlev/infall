// The ids under which Comments were sent: the same for the same words of the same Member until they are taken.
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { sessionStore } from '../../../lib/session-store'
import { ME, OTHER } from '../../../lib/testing'
import type { Member } from '../../../lib'
import { clearSigningOut, noteSigningOut } from '../../shell/sessionEnd'
import { drafts, newOn } from './drafts'

const field = newOn('c1')
const signIn = (member: Member) => sessionStore.setState({ status: 'signed_in', member }, true)
const signOut = () => {
  noteSigningOut()
  sessionStore.setState({ status: 'signed_out' }, true)
  clearSigningOut()
}

/** Sends `text`; the id it went out with, and how it is answered. */
function send(member: Member, text: string) {
  let id = ''
  let answer!: (taken: boolean) => void
  drafts.keep(member.id, field, 'c1', text)
  const done = drafts.send(
    member.id,
    field,
    (used) => {
      id = used
      return new Promise<void>((taken, lost) => (answer = (ok) => (ok ? taken() : lost(new Error('no answer')))))
    },
    () => 'No answer.',
  )
  return { id, answer: async (taken: boolean) => (answer(taken), done) }
}

describe('the id a Comment is sent under', () => {
  beforeEach(() => signIn(ME))
  afterEach(signOut)

  it('is the same when the same words are sent again, and new once they were taken', async () => {
    const first = send(ME, 'Once')
    expect(await first.answer(false)).toBe(false)
    const second = send(ME, 'Once')
    expect(second.id).toBe(first.id)
    expect(await second.answer(true)).toBe(true)
    const third = send(ME, 'Once')
    expect(third.id).not.toBe(first.id)
    await third.answer(true)
  })

  it('is not another Member’s, nor the same Member’s after signing out', async () => {
    const mine = send(ME, 'Once')
    await mine.answer(false)
    signIn(OTHER)
    const theirs = send(OTHER, 'Once')
    expect(theirs.id).not.toBe(mine.id)
    await theirs.answer(false)
    signOut()
    signIn(ME)
    const again = send(ME, 'Once')
    expect([mine.id, theirs.id]).not.toContain(again.id)
    await again.answer(true)
  })

  it('is not forgotten when a Member who signed out meanwhile is answered', async () => {
    const mine = send(ME, 'From me')
    signOut()
    signIn(OTHER)
    const theirs = send(OTHER, 'From them')
    await theirs.answer(false)
    expect(await mine.answer(true)).toBe(false)
    const again = send(OTHER, 'From them')
    expect(again.id).toBe(theirs.id)
    await again.answer(true)
  })
})
