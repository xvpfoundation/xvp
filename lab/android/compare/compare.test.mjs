import assert from 'node:assert/strict'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { parseMemory, parseNames, parsePresents, parseWork, workBetween } from './device.mjs'
import { answers, problem, rhythm } from './judge.mjs'
import { openLink } from './link.mjs'
import { briefly, contestants, planRound, SCENES } from './plan.mjs'
import { evaluate } from './report.mjs'

const second = 1_000_000_000

test('in six rounds each contestant is equally often first, and every order comes once', () => {
  for (const scene of Object.keys(SCENES)) {
    const rounds = [0, 1, 2, 3, 4, 5].map((round) =>
      planRound(round, [scene]).map((it) => it.setup),
    )
    const all = contestants(scene)
    for (const setup of all)
      assert.equal(rounds.filter(([first]) => first === setup).length, 6 / all.length)
    if (all.length === 3) assert.equal(new Set(rounds.map(String)).size, 6)
  }
})

test('a brief scene has the same steps with shorter waits', () => {
  const { steps, seconds } = briefly(SCENES.play)
  assert.equal(steps.replace('wait 20000', 'wait 60000'), SCENES.play.steps)
  assert.equal(seconds, SCENES.play.seconds - 40)
})

test('an even film has no picture too few, and a hole is seen', () => {
  const even = Array.from({ length: 60 }, (_, i) => second + (i * second) / 30)
  assert.deepEqual(rhythm(even, second, 3 * second), { shown: 60, missing: 0, uneven: 0, late: 0 })
  const { shown, missing, late } = rhythm(even.toSpliced(10, 2), second, 3 * second)
  assert.deepEqual({ shown, missing, late }, { shown: 58, missing: 2, late: 1 })
})

test('pictures outside of the measured time do not count', () => {
  assert.equal(rhythm([0, second, 2 * second], second, 2 * second).shown, 1)
})

const see = (number, at, more) => ({
  step: 'see',
  film: 0,
  quality: 0,
  number,
  at: at * second,
  ...more,
})
const look = (number, at, more) => ({ ...see(number, at, more), step: 'look' })

test('a film that moves at two thirds of its speed has played, and one that stands still has not', () => {
  assert.equal(problem('play', [see(0, 1), look(200, 11)], true), undefined)
  assert.match(problem('play', [see(0, 1), look(20, 11)], true), /played 20 pictures/)
  assert.match(problem('play', [see(0, 1), look(600, 11)], true), /played 600 pictures/)
})

test('a run without sound or in the wrong film has failed', () => {
  assert.equal(problem('play', [see(0, 1), look(300, 11)], false), 'No sound')
  assert.match(problem('queue', [see(0, 1), look(300, 11, { film: 2 })], true), /film 2/)
})

test('a paused film shows the same picture at the beginning and at the end', () => {
  assert.equal(problem('pause', [see(0, 1), look(120, 25), look(120, 85)], true), undefined)
  assert.match(problem('pause', [see(0, 1), look(120, 25), look(121, 85)], true), /from 120 to 121/)
  assert.match(problem('pause', [see(0, 1), look(3, 25), look(3, 85)], true), /only played 3/)
})

test('the answers of the queue are the gap by itself and the wait after a command', () => {
  const seen = [see(0, 1, { ms: 700 }), see(0, 9, { since: 41.5 }), see(0, 15, { ms: 230 })]
  assert.deepEqual(answers('queue', seen), { gap: 41.5, next: 230 })
})

test('SurfaceFlinger says how long a refresh takes and when pictures were shown', () => {
  const text = '16666666\n0\t0\t0\n100\t200\t150\n300\t9223372036854775807\t350\n400\t500\t450\n'
  assert.deepEqual(parsePresents(text), { refresh: 16666666, times: [200, 500] })
})

/** What the device prints. `worked` and `woke` are of the thread, in ticks and in times. */
const work = ({ uptime, worked, woke, codec, more = '' }) =>
  `${uptime} 1.00\n@\n` +
  `7 (main) S 1 1 0 0 0 0 0 0 0 0 5 5 0\n8 (xvp sound) S 1 1 0 0 0 0 0 0 0 0 ${worked} 0 0\n@\n` +
  '/proc/7/task/7/status:voluntary_ctxt_switches:\t10\n' +
  `/proc/7/task/8/status:voluntary_ctxt_switches:\t${woke}\n` +
  '/proc/7/task/8/status:nonvoluntary_ctxt_switches:\t999\n@\n' +
  `7 (oundation.compare) S 1 1 0 0 0 0 0 0 0 0 ${10 + worked} 0 0\n` +
  `9 (android.hardwar) S 1 1 0 0 0 0 0 0 0 0 ${codec} 0 0\n${more}@\n` +
  `cpu  ${codec} 0 0 500 0 0 0\n@\n` +
  '  PID NAME\n    7 com.xvpfoundation.compare.xvp\n    9 android.hardware.media.c2@1.2-service\n'

test('work is counted for a minute, by thread, and by the full name of a helper', () => {
  const before = parseWork(work({ uptime: 100, worked: 10, woke: 50, codec: 0 }))
  const after = parseWork(work({ uptime: 130, worked: 40, woke: 350, codec: 20 }))
  assert.deepEqual(workBetween(before, after, 7), {
    cpu: 600,
    helped: 400,
    device: 400,
    wakings: 600,
    threads: [{ name: 'xvp sound', ms: 600, wakings: 600 }],
    helpers: [{ name: 'android.hardware.media.c2@1.2-service', ms: 400 }],
  })
})

test('the helpers are the programs that decode and sound, but no app', () => {
  const names = {
    helper: [
      'mediaserver',
      'audioserver',
      'media.codec',
      'media.swcodec',
      'android.hardware.audio@2.0-service',
    ],
    makers: [
      'vendor.qti.media.c2@1.0-service',
      'android.hardware.media.omx@1.0-service',
      'android.hardware.audio.service',
    ],
    other: [
      'com.android.providers.media.module',
      'android.process.media',
      'surfaceflinger',
      'com.audio.player',
    ],
  }
  for (const [kind, list] of Object.entries(names))
    for (const name of list) {
      const processes = (ms) => [{ id: 1, name, ms }]
      const at = (seconds, ms) => ({ seconds, threads: [], processes: processes(ms), device: 0 })
      assert.equal(workBetween(at(0, 0), at(60, 50), 7).helped, kind === 'other' ? 0 : 50, name)
    }
})

test('a list of processes gives their names', () => {
  assert.deepEqual(
    [...parseNames('  PID NAME\n   12 a.b\n  345 c d\n')],
    [
      [12, 'a.b'],
      [345, 'c'],
    ],
  )
})

test('memory is read from the summary of old and of new versions of Android', () => {
  const summary = (total) => `
 ** MEMINFO in pid 1 **
   Native Heap    99999    99999
 App Summary
                       Pss(KB)
           Java Heap:     1416
         Native Heap:    44188
                Code:     4576
               Stack:     1284
            Graphics:        0
       Private Other:     1916
              System:     8756
${total}`
  const parts = {
    java: 1416,
    native: 44188,
    code: 4576,
    stack: 1284,
    graphics: 0,
    other: 1916,
    system: 8756,
  }
  assert.deepEqual(
    parseMemory(summary('               TOTAL:    62136       TOTAL SWAP PSS:      0')),
    { pss: 62136, ...parts },
  )
  assert.deepEqual(
    parseMemory(summary('           TOTAL PSS:    62136            TOTAL RSS:   150000')),
    { pss: 62136, ...parts },
  )
})

const measures = [['s', 'v', 'A start', { unit: 'ms', better: -1, least: 100 }]]
/** Six rounds of XVP against the same time of Media3. */
const rows = (own, theirs) =>
  own.flatMap((v, round) => [
    { scene: 's', setup: 'xvp', round, ok: v !== undefined, v },
    { scene: 's', setup: 'media3', round, ok: true, v: theirs },
  ])
const verdict = (own, theirs) => evaluate(rows(own, theirs), measures)[0].verdicts.media3.verdict

test('a difference counts if all six rounds agree and somebody could notice it', () => {
  assert.equal(verdict([300, 310, 305, 320, 290, 300], 500), 'better')
  assert.equal(verdict([700, 710, 705, 720, 690, 700], 500), 'worse')
  assert.equal(verdict([300, 310, 305, 320, 290, 501], 500), 'even')
  assert.equal(verdict([410, 415, 420, 430, 410, 420], 500), 'even')
  assert.equal(verdict([300, 310, 305, 320, 290], 500), 'too few rounds')
})

test('a player that fails has not come at all, so it is never better', () => {
  const { values, verdicts } = evaluate(
    rows([300, undefined, 305, 320, 290, 300], 500),
    measures,
  )[0]
  assert.equal(values.xvp[1][1], Infinity)
  assert.equal(verdicts.media3.verdict, 'even')
})

test('the link waits, shares its rate among all answers, and gives parts of a file', async () => {
  const folder = mkdtempSync(join(tmpdir(), 'xvp-link-'))
  writeFileSync(
    join(folder, 'film.mp4'),
    Buffer.from(Array.from({ length: 50_000 }, (_, i) => i % 251)),
  )
  const link = await openLink(folder, { delay: 50, rate: 4_000_000 })
  const address = `http://127.0.0.1:${link.port}/film.mp4`
  try {
    const begin = performance.now()
    const both = await Promise.all([fetch(address), fetch(address)])
    const [one] = await Promise.all(both.map((it) => it.bytes()))
    const took = performance.now() - begin
    assert.equal(one.length, 50_000)
    // Twice 100 ms for the bytes, and 50 ms before them.
    assert.ok(took >= 240, `It took only ${took} ms`)

    const part = await fetch(address, { headers: { Range: 'bytes=251-260' } })
    assert.equal(part.status, 206)
    assert.equal(part.headers.get('content-range'), 'bytes 251-260/50000')
    assert.deepEqual([...(await part.bytes())], [0, 1, 2, 3, 4, 5, 6, 7, 8, 9])
    assert.equal((await fetch(address, { headers: { Range: 'bytes=50000-' } })).status, 416)
    assert.equal((await fetch(address.replace('film', 'other'))).status, 404)
  } finally {
    link.close()
    rmSync(folder, { recursive: true })
  }
})
