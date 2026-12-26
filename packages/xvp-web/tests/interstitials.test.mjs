import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { createServer } from 'vite'

// The breaks of a stream, with two players that exist only here.
const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
const load = (path) => server.ssrLoadModule('/packages/xvp-web/' + path)
const { default: init } = await load('generated/xvp.js')
const { Interstitials } = await load('src/interstitials.ts')
await server.close()
await init({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })
globalThis.document ??= { createElement: () => ({ style: {}, remove() {} }) }

const ad = (id, start, more = '') => ({
  start,
  text: `ID="${id}",X-ASSET-URI="https://a.test/${id}"${more}`,
})

class FakePlayer {
  listeners = new Set()
  playbackRate = 1
  volume = 1
  constructor(duration, log = []) {
    this.log = log
    this.playback = { state: 'paused', currentTime: 0, duration, live: false }
  }
  set(change) {
    Object.assign(this.playback, change)
    for (const listener of this.listeners) listener({ ...this.playback })
  }
  subscribe(listener) {
    this.listeners.add(listener)
    listener({ ...this.playback })
    return () => this.listeners.delete(listener)
  }
  async play() {
    // Like any film that is over, it begins again.
    if (this.playback.state === 'ended') this.playback.currentTime = 0
    this.playback.state = 'playing'
  }
  pause() {
    this.playback.state = 'paused'
  }
  seek(to) {
    if (this.playback.state === 'ended') this.playback.state = 'paused'
    this.playback.currentTime = to
    this.log.push('seek ' + to)
  }
  destroy() {
    this.log.push('closed')
  }
}

/** A film of a minute with these breaks. Each ad takes five seconds. */
function simulate(t, breaks, { lists = {}, broken = [] } = {}) {
  const log = []
  const main = new FakePlayer(60, log)
  main.metadataBetween = () =>
    breaks.map(({ start, text }) => ({
      scheme: 'EXT-X-DATERANGE',
      value: 'com.apple.hls.interstitial',
      start,
      data: new TextEncoder().encode(text),
    }))
  const run = { log, main, second: undefined, current: null }
  let now = 1000
  t.mock.method(performance, 'now', () => now)
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const settle = () => new Promise(setImmediate)
  const elapse = async (seconds) => {
    now += seconds * 1000
    t.mock.timers.tick(seconds * 1000)
    await settle()
  }
  run.breaks = new Interstitials(
    main,
    { append() {} },
    () => 1,
    {
      create: () => (run.second = new FakePlayer(5, log)),
      async request(url) {
        if (!lists[url]) throw new Error('Nothing there.')
        return { ok: true, url, text: async () => JSON.stringify(lists[url]) }
      },
      async open(player, { pathname }) {
        log.push('open ' + pathname.slice(1))
        if (broken.includes(pathname)) throw new Error('Broken.')
        player.playback = { state: 'paused', currentTime: 0, duration: 5, live: false }
      },
      settled: () => log.push('settled'),
    },
    (current) => {
      if (current && current.id + current.index !== run.current?.id + run.current?.index)
        log.push('see ' + current.id)
      run.current = current
    },
  )
  t.after(() => run.breaks.stop())
  /** Let time pass in the player that the viewer sees, in steps as the page has them. */
  run.pass = async (seconds) => {
    for (let left = seconds; left > 1e-6; left -= 0.25) {
      const player = [run.second, main].find((one) => one?.playback.state === 'playing')
      if (player) {
        const { currentTime, duration } = player.playback
        const next = Math.min(currentTime + 0.25, duration)
        player.playback.currentTime = next
        await elapse(0.25)
        // A timer can have stopped it meanwhile.
        if (player.playback.state === 'playing')
          player.set({ state: next >= duration ? 'ended' : 'playing' })
      } else await elapse(0.25)
      main.set({})
      await settle()
    }
  }
  run.start = async () => {
    main.set({ state: 'paused' })
    main.play()
    main.set({})
    await settle()
  }
  return run
}
const seen = ({ log }) => log.filter((entry) => entry.startsWith('see ')).map((e) => e.slice(4))

for (const [name, breaks, expected] of [
  ['two breaks at one moment', [ad('one', 5), ad('two', 5)], ['one', 'two']],
  ['two before the film', [ad('one', 0, ',CUE="PRE"'), ad('two', 0, ',CUE="PRE"')], ['one', 'two']],
  [
    'one before the film and one at its start',
    [ad('pre', 0, ',CUE="PRE"'), ad('zero', 0)],
    ['pre', 'zero'],
  ],
  ['one that wants to go back', [ad('back', 5, ',X-RESUME-OFFSET=-3')], ['back']],
])
  test(`${name}: each plays once`, async (t) => {
    const run = simulate(t, breaks)
    await run.start()
    await run.pass(30)
    assert.deepEqual(seen(run), expected)
    assert.equal(run.main.playback.state, 'playing')
    assert.equal(run.current, null)
  })

test('a break takes the place of the film, whose last picture comes before it', async (t) => {
  const run = simulate(t, [ad('one', 5.1)])
  await run.start()
  await run.pass(5)
  assert.equal(run.main.playback.state, 'playing')
  assert.deepEqual(run.log, ['open one'])
  // It stops between two looks of the page.
  await run.pass(0.25)
  assert.equal(run.main.playback.state, 'paused')
  assert.equal(run.second.playback.state, 'playing')
  await run.pass(6)
  assert.equal(
    run.log.find((entry) => entry.startsWith('seek')),
    'seek 10.1',
  )
  assert.equal(run.log.at(-1), 'closed')
})

test('a break before the film counts, however late the playlist says so', async (t) => {
  const breaks = []
  const run = simulate(t, breaks)
  run.main.set({ state: 'loading' })
  breaks.push(ad('pre', 0, ',CUE="PRE"'))
  await run.start()
  await run.pass(6)
  assert.deepEqual(seen(run), ['pre'])
  assert.equal(run.main.playback.state, 'playing')
})

test('the controls of the page act on the break', async (t) => {
  const run = simulate(t, [ad('one', 5), ad('stays', 20, ',X-RESTRICT="SKIP,JUMP"')])
  await run.start()
  await run.pass(6)
  assert.equal(run.second.playback.state, 'playing')
  run.main.play()
  run.main.set({})
  assert.deepEqual([run.main.playback.state, run.second.playback.state], ['paused', 'paused'])
  run.main.play()
  run.main.set({})
  assert.equal(run.second.playback.state, 'playing')
  // Whoever goes somewhere else leaves it.
  run.main.seek(12)
  run.main.set({})
  assert.equal(run.current, null)
  assert.deepEqual([run.main.playback.state, run.main.playback.currentTime], ['playing', 12])
  // This one insists on being seen, also by somebody who jumps over it.
  run.main.seek(40)
  await run.pass(1)
  assert.equal(run.current.id, 'stays')
  assert.equal(run.breaks.skip(), false)
  await run.pass(6)
  assert.ok(run.main.playback.currentTime >= 40)
  assert.equal(run.main.playback.state, 'playing')
})

test('a list says when a button is wanted, and an ad that fails gives way', async (t) => {
  const address = 'https://a.test/list'
  const run = simulate(
    t,
    [{ start: 5, text: `ID="list",X-RESUME-OFFSET=0,X-ASSET-LIST="${address}"` }],
    {
      lists: {
        [address]: {
          ASSETS: [{ URI: 'first' }, { URI: 'broken' }, { URI: 'https://b.test/last' }],
          'SKIP-CONTROL': { OFFSET: 6 },
        },
      },
      broken: ['/broken'],
    },
  )
  await run.start()
  await run.pass(6)
  assert.deepEqual([run.current.index, run.current.count], [0, 3])
  assert.deepEqual([run.current.skippable, run.current.offered], [false, false])
  await run.pass(6)
  assert.equal(run.current.index, 2)
  assert.deepEqual([run.current.skippable, run.current.offered], [true, true])
  assert.equal(run.breaks.skip(), true)
  assert.equal(run.current, null)
  assert.equal(run.main.playback.state, 'playing')
  await run.pass(1)
  assert.deepEqual(run.log, [
    'open first',
    'see list',
    'open broken',
    'open last',
    'see list',
    'closed',
  ])
})

test('an ad that stands still does not hold the film', async (t) => {
  const run = simulate(t, [ad('one', 5)])
  await run.start()
  await run.pass(5.5)
  run.second.playback.state = 'buffering'
  await run.pass(7)
  assert.equal(run.main.playback.state, 'paused')
  await run.pass(2)
  assert.equal(run.main.playback.state, 'playing')
})

test('what comes after the film plays before the next title', async (t) => {
  const run = simulate(t, [ad('post', 0, ',CUE="POST"')])
  await run.start()
  run.main.playback.currentTime = 59
  await run.pass(1)
  assert.equal(run.main.playback.state, 'ended')
  assert.equal(run.breaks.end(), true)
  await run.pass(6)
  assert.deepEqual(seen(run), ['post'])
  assert.ok(run.log.includes('settled'))
  assert.equal(run.breaks.end(), false)
})

test('nothing comes after the film once the breaks are stopped', async (t) => {
  const run = simulate(t, [ad('post', 0, ',CUE="POST"')])
  await run.start()
  run.breaks.stop()
  run.main.playback.currentTime = 59
  await run.pass(2)
  assert.equal(run.main.playback.state, 'ended')
  assert.equal(run.breaks.end(), false)
  await run.pass(6)
  assert.deepEqual(run.log, [])
})

/** The film is over, and what comes after it plays. */
async function after(t, more = '') {
  const run = simulate(t, [ad('post', 0, ',CUE="POST"' + more)])
  await run.start()
  run.main.playback.currentTime = 59
  await run.pass(2)
  assert.equal(run.current.id, 'post')
  assert.equal(run.main.playback.state, 'ended')
  return run
}

test('whoever goes back from the break after a film sees the film', async (t) => {
  const run = await after(t)
  run.main.seek(3)
  run.main.set({})
  assert.equal(run.current, null)
  assert.deepEqual([run.main.playback.state, run.main.playback.currentTime], ['playing', 3])
  await run.pass(2)
  assert.equal(run.main.playback.currentTime, 5)
})

test('a break after the film that insists plays first, and then the film goes on', async (t) => {
  const run = await after(t, ',X-RESTRICT="SKIP"')
  run.main.seek(3)
  await run.pass(2)
  assert.equal(run.current.id, 'post')
  await run.pass(4)
  assert.equal(run.current, null)
  assert.equal(run.main.playback.state, 'playing')
  assert.ok(run.main.playback.currentTime >= 3)
  assert.ok(!run.log.includes('settled'))
})

test('a break after the film that insists still ends it for a viewer who returns', async (t) => {
  const run = await after(t, ',X-RESTRICT="SKIP"')
  run.main.seek(3)
  run.main.set({})
  run.main.seek(60)
  run.main.set({ state: 'ended' })
  await run.pass(6)
  assert.equal(run.current, null)
  assert.equal(run.main.playback.state, 'ended')
  assert.ok(run.log.includes('settled'))
})

test('play and pause act on the break after a film, and the film stays over', async (t) => {
  const run = await after(t)
  for (const state of ['paused', 'playing']) {
    run.main.play()
    run.main.set({})
    assert.equal(run.second.playback.state, state)
    assert.equal(run.main.playback.state, 'paused')
    assert.ok(run.main.playback.currentTime > 59.9)
  }
  await run.pass(6)
  assert.equal(run.current, null)
  assert.deepEqual([run.main.playback.state, run.main.playback.currentTime], ['ended', 60])
  assert.equal(run.breaks.end(), false)
})
