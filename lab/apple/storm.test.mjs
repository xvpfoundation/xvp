import assert from 'node:assert/strict'
import test from 'node:test'
import { KINDS } from '../shared/storm.mjs'
import { actions, verdict } from './storm.mjs'

test('the same viewer can be played again', () => {
  assert.deepEqual(actions(7), actions(7))
  assert.notDeepEqual(actions(7), actions(8))
})

test('a session must show the right pictures, keep moving and finish', () => {
  const film = { pictures: [[0, 1, 25]], moments: [], errors: [], ended: true, last: 999 }
  const check = (changes) => verdict(KINDS[0], {}, { ...film, ...changes }).problems
  assert.deepEqual(check({}), [])
  assert.match(check({ pictures: [[0, 1, 75]] }).join(), /wrong pictures/)
  assert.match(check({ pictures: [] }).join(), /no pictures/)
  assert.match(check({ ended: false }).join(), /does not end/)
  assert.match(check({ last: 100 }).join(), /ended with picture/)
  const moments = [0, 1000, 2000, 3000].map((at) => [at, 1, 'playing', 10, 1])
  assert.match(check({ moments }).join(), /stood still/)
})
