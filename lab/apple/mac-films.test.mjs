import assert from 'node:assert/strict'
import { test } from 'node:test'
import { films, middle, modes, numbered, summary } from './mac-films.mjs'

test('every mode measures films that exist', () => {
  for (const { films: names, measure } of Object.values(modes)) {
    assert.ok(names.length > 0 && measure.length > 0)
    for (const name of names) assert.ok(films[name], name)
  }
})

test('there is a number for each picture of the longest film', () => {
  const boxes = numbered().match(/color=white/g).length
  const most = Math.max(...Object.values(films).map(({ seconds }) => seconds * 60))
  assert.ok(2 ** boxes > most)
})

test('the middle does not follow one slow round', () => {
  assert.equal(middle([3, 900, 1]), 3)
  assert.equal(middle([4, 1, 3, 2]), 2)
})

test('jumps of all rounds count together, and wrong pictures by the jump', () => {
  const jump = (picture, wrong = []) => ({ picture, landed: picture / 2, wrong })
  const rounds = [
    [jump(10), jump(20, [7, 8])],
    [jump(30), jump(40)],
  ]
  const expected = { picture: 20, picture95: 40, landed: 10, wrong: 1, of: 4, furthest: 8 }
  assert.deepEqual(summary(rounds), expected)
})

test('other numbers each have their middle, unless nobody tells them', () => {
  const rounds = [
    { cpu: 5, dropped: 0 },
    { cpu: 9, dropped: 2 },
    { cpu: 7, dropped: 0 },
  ]
  assert.deepEqual(summary(rounds), { cpu: 7, dropped: 0 })
  assert.deepEqual(summary([{ cpu: 5 }]), { cpu: 5 })
})
