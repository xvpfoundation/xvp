import assert from 'node:assert/strict'
import test from 'node:test'
import { accept, dropped, inOrder, nameOf, sort, subtitlesOf } from '../files.ts'

const file = (name, type = '') => new File(['x'], name, { type })
const names = (files) => files.map((it) => it.name)

test('only what can play counts, and subtitles stay apart', () => {
  const cover = file('cover.jpg', 'image/jpeg')
  const { media, subtitles } = sort([cover, file('a.MKV'), file('a.srt'), file('notes.txt')])
  assert.deepEqual(names(media), ['a.MKV'])
  assert.deepEqual(names(subtitles), ['a.srt'])
  // Without a known name, everything is worth a try.
  assert.deepEqual(names(sort([file('recording')]).media), ['recording'])
  assert.ok(accept.includes('video/*') && accept.includes('.mkv') && accept.includes('.srt'))
})

test('a Blu-ray subtitle drop accompanies its movie and never replaces it', () => {
  const film = file('Film.mkv')
  const track = file('Film.en.SUP', 'video/mp2t')
  assert.ok(accept.includes('.sup'))
  assert.deepEqual(sort([track]), { media: [], subtitles: [track] })
  assert.deepEqual(sort([track, film]), { media: [film], subtitles: [track] })
  assert.deepEqual(subtitlesOf(film, [track], false), [track])
})

test('part 2 comes before part 10', () => {
  assert.deepEqual(names(inOrder([file('Part 10.mkv'), file('Part 2.mkv')])), [
    'Part 2.mkv',
    'Part 10.mkv',
  ])
})

test('subtitles find their video by its name', () => {
  const texts = [file('Film 1.en.srt'), file('Film 10.srt'), file('other.vtt')]
  assert.deepEqual(names(subtitlesOf(file('Film 1.mkv'), texts, false)), ['Film 1.en.srt'])
  assert.deepEqual(names(subtitlesOf(file('Film 10.mkv'), texts, false)), ['Film 10.srt'])
  assert.equal(subtitlesOf(file('Film 1.mkv'), texts, true).length, 3)
  assert.equal(nameOf(file('.hidden')), '.hidden')
  assert.equal(nameOf(file('a.b.mkv')), 'a.b')
})

test('a dropped file comes from the drop itself, and only a folder needs more', async () => {
  const lost = { isDirectory: false, file: (_, fail) => fail(new Error('No entry')) }
  const items = [
    { kind: 'string', getAsFile: () => null },
    { kind: 'file', getAsFile: () => file('2.mkv'), webkitGetAsEntry: () => null },
    { kind: 'file', getAsFile: () => file('1.mkv'), webkitGetAsEntry: () => lost },
  ]
  assert.deepEqual(names(await dropped({ items })), ['1.mkv', '2.mkv'])
})

test('a dropped folder gives its files, in every depth and part', async () => {
  const entry = (name) => ({ name, isDirectory: false, file: (done) => done(file(name)) })
  const folder = (name, parts) => ({
    name,
    isDirectory: true,
    createReader: () => ({ readEntries: (done) => done(parts.shift() ?? []) }),
  })
  const inner = folder('B', [[entry('3.mkv')], [entry('1.mkv')]])
  const items = [folder('A', [[entry('10.mkv'), inner, entry('2.mkv')]])]
  const data = { items: items.map((it) => ({ kind: 'file', webkitGetAsEntry: () => it })) }
  assert.deepEqual(names(await dropped(data)), ['2.mkv', '10.mkv', '1.mkv', '3.mkv'])
})
