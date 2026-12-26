import assert from 'node:assert/strict'
import { test } from 'node:test'
import { LIMIT, PICTURE, PICTURES, measure } from './measure.mjs'

// Pictures from `from` up to `to`, shown one after the other from `at` on.
const play = (from, to, at, height = 720) =>
  Array.from({ length: to - from }, (_, i) => [
    at + i * PICTURE,
    ((from + i) * PICTURE) / 1000,
    from + i,
    height,
  ])
const all = play(0, PICTURES, 1000)
const end = 1000 + PICTURES * PICTURE

test('a film that plays through has nothing to wait for', () => {
  assert.deepEqual(measure({ pictures: all, ready: 400, ended: end }), {
    first: 1000,
    open: 600,
    waiting: 0,
    seen: 1000,
    finished: 1,
    height: 720,
    wrong: 0,
    error: '',
  })
})

test('waiting is the time without a new picture', () => {
  const later = (delay) => [...play(0, 500, 1000), ...play(500, 1000, 21_000 + delay)]
  // The next picture was due after 40 ms.
  assert.equal(measure({ pictures: later(200), ready: 0, ended: end + 200 }).waiting, 0)
  assert.equal(measure({ pictures: later(3000), ready: 0, ended: end + 3000 }).waiting, 3040)
  // An error before the end is no failure if the film goes on.
  const result = measure({ pictures: later(3000), ready: 0, ended: end + 3000, error: 'Oh' })
  assert.deepEqual([result.finished, result.error], [1, ''])
})

test('a picture that comes again is nothing new', () => {
  // It plays 100 pictures, and then the last 20 of them again and again.
  const loop = Array.from({ length: 40 }, (_, i) => play(80, 100, 5000 + i * 1000)).flat()
  const result = measure({ pictures: [...play(0, 100, 1000), ...loop], ready: 0 })
  assert.equal(result.waiting, LIMIT - 1000 - 99 * PICTURE)
  assert.equal(result.seen, 100)
  assert.equal(result.error, 'Not finished in time')
})

test('a film that stops waits until the end of the session', () => {
  const result = measure({ pictures: play(0, 250, 1000), ready: 0, error: 'Lost' })
  assert.equal(result.waiting, LIMIT - 1000 - 249 * PICTURE)
  assert.deepEqual([result.finished, result.seen, result.error], [0, 250, 'Lost'])
  // It says that it ended, but it did not show the end.
  const early = measure({ pictures: play(0, 250, 1000), ready: 0, ended: 11_000 })
  assert.equal(early.waiting, result.waiting)
  assert.deepEqual([early.finished, early.error], [0, 'Ended before the end of the film'])
})

test('a few pictures that the browser dropped count as seen, and a hole does not', () => {
  const some = all.filter(([, , number]) => number % 5 === 0 || number > 990)
  assert.equal(measure({ pictures: some, ready: 0, ended: end }).seen, 1000)
  const hole = all.filter(([, , number]) => number < 300 || number >= 350)
  assert.equal(measure({ pictures: hole, ready: 0, ended: end }).seen, 950)
})

test('a session without a picture has nothing to be proud of', () => {
  const nothing = [[900, 0, null, 0]]
  assert.deepEqual(measure({ pictures: nothing, ready: 400, error: undefined }), {
    waiting: LIMIT,
    seen: 0,
    finished: 0,
    height: 0,
    wrong: 0,
    error: 'No picture',
  })
})

test('the height is the mean of all pictures, and a wrong time is noticed', () => {
  const pictures = [...play(0, 500, 1000, 240), ...play(500, 1000, 21_000, 720)]
  assert.equal(measure({ pictures, ready: 0, ended: end }).height, 480)
  const shifted = pictures.map(([at, time, ...rest], i) => [at, time + (i < 10 ? 0.2 : 0), ...rest])
  assert.equal(measure({ pictures: shifted, ready: 0, ended: end }).wrong, 10)
})
