import assert from 'node:assert/strict'
import { test } from 'node:test'
import { PLAYERS } from './plan.mjs'
import {
  MEASURES,
  atMost,
  compare,
  interval,
  limit,
  luck,
  median,
  parse,
  report,
  tally,
} from './report.mjs'
import { CONDITIONS } from './trouble.mjs'

const range = (n, value) => Array.from({ length: n }, (_, i) => value(i))
const rounds = (values) => values.map((value, round) => [round, value])
const HEAD =
  'format,condition,round,player,first,open,waiting,seen,finished,height,wrong,code,gzip,busy'
const table = (...lines) => parse([HEAD, ...lines].join('\n'))

test('the interval of a median is the exact one of the sign test', () => {
  const values = range(10, (i) => i + 1)
  assert.deepEqual(interval(values), [2, 9]) // Holds with a chance of 97.9%.
  assert.deepEqual(interval([...values, 11, 12]), [3, 10]) // 96.1%
  assert.deepEqual(interval(values.slice(0, 6)), [1, 6]) // 96.9%
  assert.equal(interval(values.slice(0, 5)), undefined) // At most 93.8%.
  assert.deepEqual(interval(values.toReversed()), [2, 9])
  assert.equal(median([3, 1, 2]), 2)
  assert.equal(median([4, 1, 2, 3]), 2.5)
})

test('the interval holds the true median as often as it promises', () => {
  // A lopsided distribution with the median log(2), from a fixed sequence of numbers.
  let state = 1
  const random = () => (state = (state * 48271) % 2147483647) / 2147483647
  const held = range(4000, () => {
    const [low, high] = interval(range(12, () => -Math.log(random())))
    return low <= Math.log(2) && Math.log(2) <= high
  }).filter(Boolean).length
  assert.ok(held / 4000 > 0.95 && held / 4000 < 0.975, String(held / 4000))
})

test('the chance of luck is the one of the sign test', () => {
  assert.equal(atMost(0, 4), 1 / 16)
  assert.equal(atMost(4, 4), 1)
  assert.equal(luck(range(10, () => -5)), 2 / 1024)
  assert.equal(luck([...range(9, () => 1), -1]), 22 / 1024)
  // No difference speaks for no difference.
  assert.equal(luck([...range(9, () => 1), 0]), 22 / 1024)
  assert.equal(luck([1, -1, 0, 0]), 1)
  // The interval excludes zero exactly when the chance is small enough.
  for (const against of range(7, (i) => i)) {
    const differences = range(12, (i) => (i < against ? -1 : 1) * (i + 1))
    const [low, high] = interval(differences)
    assert.equal(low > 0 || high < 0, luck(differences) <= 0.05, String(against))
  }
})

test('many comparisons at once need more certainty', () => {
  assert.equal(limit([0.04]), 0.04)
  // Alone each would pass, but one in twenty does so by luck.
  assert.equal(limit([0.04, ...range(19, () => 0.5)]), 0)
  assert.equal(limit([0.001, 0.04, 0.03, 0.5]), 0.001)
  assert.equal(limit([0.04, 0.03, 0.02, 0.01]), 0.04)
  assert.equal(limit([]), 0)
})

test('a difference counts only if it is noticeable', () => {
  const theirs = rounds(range(10, (i) => 5000 + 100 * i))
  const than = (change, measure = 'waiting') =>
    compare(
      MEASURES[measure],
      theirs.map(([round, value]) => [round, value + change]),
      theirs,
    )
  assert.deepEqual(than(-1000), {
    difference: -1000,
    interval: [-1000, -1000],
    chance: 2 / 1024,
    noticeable: true,
    alike: false,
  })
  assert.equal(than(-249).noticeable, false)
  assert.equal(than(250).noticeable, true)
  // For the height a share of the other one counts.
  assert.equal(than(500, 'height').noticeable, false)
  assert.equal(than(600, 'height').noticeable, true)
  assert.equal(than(0).noticeable, false)
  assert.deepEqual([than(0).alike, than(-249).alike, than(250).alike], [true, true, false])
})

test('players are compared within a round and not across rounds', () => {
  // Trouble that differs a lot between rounds hides nothing.
  const theirs = rounds(range(10, (i) => 1000 * i))
  const ours = theirs.map(([round, value]) => [round, value + 300])
  const rule = MEASURES.waiting
  assert.deepEqual(compare(rule, ours.toReversed(), theirs).interval, [300, 300])
  // A round that one of them lacks is left out.
  assert.deepEqual(compare(rule, ours, theirs.slice(0, 6)).interval, [300, 300])
})

const lines = (condition, players) =>
  players.flatMap(([player, cells]) =>
    range(12, (round) => `hls,${condition},${round},${player},${cells(round)},0,10,5,0.1`),
  )

test('verdicts go both ways and are counted', () => {
  const [group] = report(
    table(
      ...lines('slow', [
        ['XVP', (i) => `${500 + i},400,3000,900,1,480`],
        ['hls.js', (i) => `${900 + i},410,1000,1000,1,480`],
      ]),
    ),
  )
  const verdicts = Object.entries(group.players[1].measures).map(([name, { ours }]) => [
    name,
    ours.verdict,
  ])
  assert.deepEqual(Object.fromEntries(verdicts), {
    first: 'better',
    open: 'tie',
    waiting: 'worse',
    seen: 'worse',
    finished: 'tie',
    height: 'tie',
  })
  assert.deepEqual(tally([group]), { better: 1, tie: 3, worse: 2 })
  assert.equal(group.players[0].measures.first.ours, undefined)
})

test('a lucky streak among many comparisons is a tie', () => {
  // In 10 of 12 rounds better: enough for one comparison alone, but not for these six.
  const players = (first) =>
    lines('steady', [
      ['XVP', (i) => `${first(i)},400,0,1000,1,480`],
      ['hls.js', () => '900,400,0,1000,1,480'],
    ])
  const verdict = (first) =>
    report(table(...players(first)))[0].players[1].measures.first.ours.verdict
  assert.equal(
    verdict((i) => (i < 10 ? 500 : 1300)),
    'tie',
  )
  assert.equal(
    verdict(() => 500),
    'better',
  )
})

test('a session without a picture counts as infinitely late', () => {
  const never = () => ',,100000,0,0,0'
  const fine = () => '500,400,0,1000,1,720'
  const of = (ours, theirs) =>
    report(
      table(
        ...lines('broken', [
          ['XVP', ours],
          ['hls.js', theirs],
        ]),
      ),
    )[0].players[1]
  const other = of(fine, never)
  assert.equal(other.sessions, 12)
  assert.equal(other.finished, 0)
  assert.equal(other.measures.first.median, Infinity)
  assert.equal(other.measures.first.ours.verdict, 'better')
  assert.equal(other.measures.finished.ours.verdict, 'better')
  assert.equal(other.measures.waiting.median, 100_000)
  assert.equal(of(never, fine).measures.first.ours.verdict, 'worse')
  assert.equal(of(never, never).measures.first.ours.verdict, 'tie')
  // Half the rounds one never comes, and half the rounds the other.
  const half = of(
    (i) => (i % 2 ? never() : fine()),
    (i) => (i % 2 ? fine() : never()),
  )
  assert.equal(half.measures.first.ours.difference, 0)
  assert.equal(half.measures.first.ours.verdict, 'tie')
})

test('a table with missing or doubled rounds is refused', () => {
  const all = lines('steady', [
    ['XVP', () => '500,400,0,1000,1,720'],
    ['hls.js', () => '500,400,0,1000,1,720'],
  ])
  assert.equal(table(...all).length, 24)
  assert.throws(() => table(...all.slice(1)), /hls steady XVP does not have each of the 12 rounds/)
  assert.throws(() => table(...all, all[0]), /does not have each of the 12 rounds once/)
})

test('twelve rounds are enough for the number of comparisons that we make', () => {
  // The least that luck can explain is that every round points the same way.
  const needed = (count) => {
    const clear = luck(Array(count).fill(1))
    for (let clears = 1; ; clears++)
      if (limit([...Array(clears).fill(clear), ...Array(396 - clears).fill(1)])) return clears
  }
  assert.deepEqual([needed(12), needed(10)], [4, 16])
  // As many comparisons as the method says.
  const each = Object.keys(CONDITIONS).length * Object.keys(MEASURES).length
  const others = Object.values(PLAYERS).map((players) => players.length - 1)
  assert.equal(each * others.reduce((a, b) => a + b), 396)
})
