import { describe, expect, it } from 'vitest'
import { createAiFiles, MAX_FILE_BYTES, MAX_FILES, MAX_TOTAL_BYTES } from './ai-files'
import { fakeDesktop } from './testing'
import type { InfallDesktop } from './types'

const file = (name: string, size = 3) => ({ name, size, bytes: async () => new Uint8Array(size) })
function make(desk: InfallDesktop | undefined = fakeDesktop()) {
  return { files: createAiFiles(() => desk), desk: desk as ReturnType<typeof fakeDesktop> }
}
const state = (f: ReturnType<typeof createAiFiles>, c = 'c1') => f.get(c)

describe('files for a Conversation', () => {
  it('is available only when the bridge has every file command', () => {
    expect(make().files.available()).toBe(true)
    expect(createAiFiles(() => undefined).available()).toBe(false)
    const old = fakeDesktop()
    delete (old.claude as { addFile?: unknown }).addFile
    expect(createAiFiles(() => old).available()).toBe(false)
  })

  it('adds files one by one through the bridge, listing name and size', async () => {
    const { files, desk } = make()
    await files.add('c1', [file('a.pdf', 5), file('b.txt', 7)])
    expect(desk.fileCalls).toEqual(['add c1 a.pdf 5', 'add c1 b.txt 7'])
    expect(state(files).items).toEqual([
      { id: expect.any(String), name: 'a.pdf', size: 5 },
      { id: expect.any(String), name: 'b.txt', size: 7 },
    ])
    expect(state(files, 'other').items).toEqual([])
  })

  it('removes one file', async () => {
    const { files, desk } = make()
    await files.add('c1', [file('a.pdf'), file('b.txt')])
    const id = state(files).items[0]!.id
    await files.remove('c1', id)
    expect(desk.fileCalls.at(-1)).toBe(`remove c1 ${id}`)
    expect(state(files).items.map((i) => i.name)).toEqual(['b.txt'])
  })

  it('refuses a 21st file, a file over 30 MB and a total over 200 MB with a sentence, before calling the bridge', async () => {
    const { files, desk } = make()
    await expect(files.add('c1', Array.from({ length: MAX_FILES + 1 }, (_, i) => file(`f${i}`)))).rejects.toMatchObject({
      message: 'A Conversation can have at most 20 files.',
    })
    await expect(files.add('c1', [file('big.bin', MAX_FILE_BYTES + 1)])).rejects.toMatchObject({
      message: '“big.bin” is over 30 MB, the most one file can be.',
    })
    const six = Array.from({ length: 7 }, (_, i) => file(`m${i}`, MAX_FILE_BYTES))
    await expect(files.add('c1', six)).rejects.toMatchObject({ message: 'The files together can be at most 200 MB.' })
    expect(desk.fileCalls).toEqual([])
    expect(MAX_TOTAL_BYTES).toBe(200 * 1024 * 1024)
  })

  it('counts the files already added against the limits', async () => {
    const { files } = make()
    await files.add('c1', Array.from({ length: MAX_FILES }, (_, i) => file(`f${i}`)))
    await expect(files.add('c1', [file('one-more')])).rejects.toMatchObject({ message: 'A Conversation can have at most 20 files.' })
  })

  it('shows what the bridge refuses with, in its own words, and keeps what was added before', async () => {
    const { files, desk } = make()
    await files.add('c1', [file('ok.txt')])
    desk.fileFail = 'That file is not allowed.'
    await expect(files.add('c1', [file('bad.txt')])).rejects.toMatchObject({ message: 'That file is not allowed.' })
    expect(state(files).items.map((i) => i.name)).toEqual(['ok.txt'])
  })

  it('opens one folder, replacing the earlier; cancelling changes nothing; closing forgets it', async () => {
    const { files, desk } = make()
    await files.openFolder('c1')
    expect(state(files).folder).toBe('Notes')
    desk.folderPick = 'Papers'
    await files.openFolder('c1')
    expect(state(files).folder).toBe('Papers')
    desk.folderPick = null
    await files.openFolder('c1')
    expect(state(files).folder).toBe('Papers')
    await files.closeFolder('c1')
    expect(desk.fileCalls.at(-1)).toBe('close c1')
    expect(state(files).folder).toBeNull()
  })

  it('forget tells the bridge and empties the Conversation', async () => {
    const { files, desk } = make()
    await files.add('c1', [file('a')])
    await files.openFolder('c1')
    await files.forget('c1')
    expect(desk.fileCalls.at(-1)).toBe('forget c1')
    expect(state(files)).toMatchObject({ items: [], folder: null })
    expect(files.has('c1')).toBe(false)
  })

  it('remembers that a Conversation had files after every chip is gone, until it is forgotten', async () => {
    const { files, desk } = make()
    expect(files.ever('c1')).toBe(false)
    await files.add('c1', [file('a.pdf')])
    await files.remove('c1', state(files).items[0]!.id)
    expect(state(files).items).toEqual([])
    expect(files.ever('c1')).toBe(true)
    expect(files.describe('c1')).toEqual({ names: [], folder: null, earlier: true })
    await files.openFolder('c1')
    await files.closeFolder('c1')
    expect(files.ever('c1')).toBe(true)
    await files.forget('c1')
    expect(files.ever('c1')).toBe(false)
    expect(files.describe('c1')).toBeNull()
    expect(desk.fileCalls.at(-1)).toBe('forget c1')
  })

  it('does not put a chip back when the Conversation is forgotten while the file is on its way', async () => {
    const desk = fakeDesktop()
    let land!: () => void
    const gate = new Promise<void>((r) => (land = r))
    const original = desk.claude.addFile
    desk.claude.addFile = async (c, f) => {
      await gate
      return original(c, f)
    }
    const files = createAiFiles(() => desk)
    const adding = files.add('c1', [file('slow.pdf')])
    await Promise.resolve()
    await files.forget('c1')
    land()
    await adding
    expect(state(files).items).toEqual([])
    expect(files.ever('c1')).toBe(false)
    expect(desk.fileCalls.filter((c) => c === 'forget c1')).toHaveLength(2) // again, so the app's mark goes too
    expect(desk.fileCalls.some((c) => c.startsWith('remove'))).toBe(false)
  })

  it('does not keep a folder chosen while the Conversation was forgotten', async () => {
    const desk = fakeDesktop()
    let land!: () => void
    const gate = new Promise<void>((r) => (land = r))
    const original = desk.claude.openFolder
    desk.claude.openFolder = async (c) => {
      await gate
      return original(c)
    }
    const files = createAiFiles(() => desk)
    const opening = files.openFolder('c1')
    await Promise.resolve()
    await files.forget('c1')
    land()
    await opening
    expect(state(files).folder).toBeNull()
    expect(desk.fileCalls.at(-1)).toBe('forget c1')
  })

  it('describes what is open for the system text', async () => {
    const { files } = make()
    await files.add('c1', [file('a.pdf')])
    await files.openFolder('c1')
    expect(files.describe('c1')).toEqual({ names: ['a.pdf'], folder: 'Notes', earlier: false })
    expect(files.describe('none')).toBeNull()
  })
})
