import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
const { default: init } = await server.ssrLoadModule('/packages/xvp-web/generated/xvp.js')
const { RemoteBytes } = await server.ssrLoadModule('/packages/xvp-web/src/remote.ts')
await server.close()
await init({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })

const BLOCK = 256 * 1024
const film = Uint8Array.from({ length: 40 * BLOCK }, (_, i) => (i * 31 + (i >> 8) * 17) % 251)

/** A server that sends a block at a time, a long answer slower than a short one. It
 * refuses a range that starts in one of the `refused` blocks. */
function serve(t, refused = []) {
  const ranges = []
  t.mock.method(globalThis, 'fetch', async (_, { headers, signal }) => {
    const [, from, to] = /bytes=(\d+)-(\d+)/.exec(new Headers(headers).get('range')).map(Number)
    ranges.push([from / BLOCK, (to + 1) / BLOCK])
    if (refused.includes(from / BLOCK))
      return new Response(null, { status: 503, headers: { 'retry-after': '1' } })
    let at = from
    const body = new ReadableStream(
      {
        async pull(controller) {
          await new Promise((done) => setTimeout(done, to - from > BLOCK ? 40 : 5))
          if (signal.aborted) return controller.error(signal.reason)
          controller.enqueue(film.slice(at, (at = Math.min(at + BLOCK, to + 1))))
          if (at > to) controller.close()
        },
      },
      { highWaterMark: 0 },
    )
    const length = String(to + 1 - from)
    const range = `bytes ${from}-${to}/${film.length}`
    const answer = { 'content-range': range, 'content-length': length }
    return new Response(body, { status: 206, headers: answer })
  })
  return ranges
}

test('a stale partial response can be replaced only by the original version', async (t) => {
  const size = BLOCK
  for (const [second, backoff] of [
    ['"original"', false],
    ['"other"', false],
    [null, false],
    ['"original"', true],
  ]) {
    const requests = []
    const fetch = t.mock.method(globalThis, 'fetch', async (_, { headers, cache }) => {
      requests.push([new Headers(headers).get('range'), cache])
      const tag = cache === 'reload' ? second : '"stale"'
      const body = tag === '"original"' ? film.slice(0, size) : new Uint8Array(size)
      return new Response(body, {
        status: 206,
        headers: {
          'Content-Range': `bytes 0-${size - 1}/${size}`,
          ...(tag && { ETag: tag }),
          ...(backoff && { 'Retry-After': '60' }),
        },
      })
    })
    const file = new RemoteBytes('https://example.com/file.mp4', size, '"original"')
    try {
      const reading = file.reader().read(0, 100, AbortSignal.timeout(2000))
      if (second === '"original"' && !backoff) assert.deepEqual(await reading, film.slice(0, 100))
      else await assert.rejects(reading, /Media changed/)
      const range = `bytes=0-${size - 1}`
      assert.deepEqual(
        requests,
        backoff
          ? [[range, undefined]]
          : [
              [range, undefined],
              [range, 'reload'],
            ],
      )
    } finally {
      file.close()
      fetch.mock.restore()
    }
  }
})

test('a trailing MP4 index can arrive while the file reader loads', async (t) => {
  const ranges = serve(t)
  const file = new RemoteBytes('https://example.com/movie.mp4', film.length)
  t.after(() => file.close())
  const prefix = film.slice(0, BLOCK / 4)
  const header = new DataView(prefix.buffer)
  prefix.set([0, 0, 0, 16, ...Buffer.from('ftypisom')])
  prefix.set(Buffer.from('mdat'), 20)
  header.setUint32(16, 39 * BLOCK - 16)
  await file.follow(new Blob([prefix]).stream(), prefix.length)
  assert.deepEqual(ranges, [[39, 40]])
  const input = file.reader()
  const bytes = await input.read(39 * BLOCK, 64, AbortSignal.timeout(2000))
  assert.deepEqual(bytes, film.slice(39 * BLOCK, 39 * BLOCK + 64))
  assert.equal(ranges.length, 1)
})

/** Pictures come from block 10 on in one long answer. Subtitles took block 14 out of its way
 * meanwhile. Then a key frame needs the blocks 13 to 15. */
async function keyFrame() {
  const file = new RemoteBytes('https://example.com/film.mkv', film.length)
  const signal = AbortSignal.timeout(5000)
  const probe = file.reader()
  await probe.read(0, 1000, signal)
  probe.close()
  const video = file.reader()
  const text = file.reader(false)
  await video.read(10 * BLOCK, 1000, signal)
  await text.read(14 * BLOCK, 1000, signal)
  await video.read(11 * BLOCK, 1000, signal)
  await video.read(12 * BLOCK, 1000, signal)
  try {
    return await video.read(13 * BLOCK + 7, 2.5 * BLOCK, signal)
  } finally {
    file.close()
  }
}

test('a reader gets what an answer left out because another one was faster', async (t) => {
  const ranges = serve(t)
  const bytes = await keyFrame()
  // The long answer had promised block 15, and ended at block 14.
  assert.ok(ranges.some(([from, to]) => from < 14 && to > 15))
  const place = 13 * BLOCK + 7
  assert.equal(Buffer.compare(bytes, film.subarray(place, place + 2.5 * BLOCK)), 0)
})

test('a reader hears why the server refuses what an answer left out', async (t) => {
  serve(t, [15])
  await assert.rejects(keyFrame(), { status: 503 })
})

/** The first block of the film at which nothing is missing any more, for a player that is
 * slower than the server. Subtitles stay at the start. */
async function loadedAt(t, blocks, end) {
  serve(t)
  const file = new RemoteBytes('https://example.com/film.mkv', film.length)
  t.after(() => file.close())
  // Twelve seconds are 16 blocks, so the film takes half a minute.
  file.budget((16 * BLOCK) / 12)
  if (end) file.ends(end)
  const signal = AbortSignal.timeout(20_000)
  const video = file.reader()
  const text = file.reader(false)
  await text.read(0, 1000, signal)
  const states = []
  for (let block = 0; block < blocks; block++) {
    await video.read(block * BLOCK, BLOCK, signal)
    await new Promise((done) => setTimeout(done, 100))
    states.push(file.loaded)
  }
  const first = states.indexOf(true)
  assert.ok(first < 0 || states.slice(first).every(Boolean))
  return first
}

test('a film is loaded once its last block is here, and not while its window rests', async (t) => {
  const first = await loadedAt(t, 40)
  assert.ok(first >= 24 && first < 39, `Loaded at block ${first}`)
})

test('a film does not wait for the index behind it', async (t) => {
  const first = await loadedAt(t, 20, 19.5 * BLOCK)
  assert.ok(first >= 4 && first < 19, `Loaded at block ${first}`)
})

/** Two readers follow the first answer, which the page asked for before anybody knew what is
 * in the film. Then both jump to block 12, one after the other. */
async function jump(t) {
  const file = new RemoteBytes('https://example.com/film.mp4', film.length)
  t.after(() => file.close())
  const signal = AbortSignal.timeout(5000)
  const start = { at: 0, ended: false }
  const body = new ReadableStream(
    {
      async pull(controller) {
        await new Promise((done) => setTimeout(done, 20))
        if (!start.ended) controller.enqueue(film.slice(start.at, (start.at += BLOCK / 4)))
      },
      cancel() {
        start.ended = true
      },
    },
    { highWaterMark: 0 },
  )
  void file.follow(body, 32 * BLOCK)
  const probe = file.reader()
  await probe.read(0, 1000, signal)
  const video = file.reader()
  const sound = file.reader()
  await Promise.all([video.read(0, 1000, signal), sound.read(BLOCK, 1000, signal)])
  probe.close()
  // One reader waits at the new place already when the other one leaves the old place.
  const place = 12 * BLOCK
  const reads = [video.read(place, 1000, signal), sound.read(place + 5000, 1000, signal)]
  const early = start.ended
  const [pictures] = await Promise.all(reads)
  assert.equal(Buffer.compare(pictures, film.subarray(place, place + 1000)), 0)
  return { start, early }
}

test('a jump ends the answer that another one has overtaken', async (t) => {
  const ranges = serve(t)
  const { start, early } = await jump(t)
  assert.equal(early, false, 'The new request has brought nothing yet')
  assert.ok(start.ended, 'The start goes on, and takes its share of the connection')
  assert.ok(start.at < 5 * BLOCK)
  assert.equal(ranges[0][0], 12)
})

test('the older answer helps out if the server refuses the new request', async (t) => {
  serve(t, [12])
  const { start } = await jump(t)
  assert.ok(start.at > 12 * BLOCK)
})

test('sound a few blocks past the key frame shares the video request after a seek', async (t) => {
  const ranges = serve(t)
  const file = new RemoteBytes('https://example.com/film.mp4', film.length)
  t.after(() => file.close())
  const signal = AbortSignal.timeout(5000)
  const probe = file.reader()
  await probe.read(0, 1000, signal)
  probe.close()
  const video = file.reader()
  const sound = file.reader()
  const at = 10 * BLOCK
  const audio = at + 5 * BLOCK
  const picture = video.read(at, 1000, signal)
  const sample = sound.read(audio, 1000, signal)
  await picture
  assert.deepEqual(await sample, film.slice(audio, audio + 1000))
  assert.equal(ranges.filter(([from, to]) => from <= 15 && to > 15).length, 1)
})

test('a remote seek leaves out the pictures well before the key frame', async (t) => {
  const ranges = serve(t)
  const file = new RemoteBytes('https://example.com/film.mp4', film.length)
  t.after(() => file.close())
  const signal = AbortSignal.timeout(5000)
  const probe = file.reader()
  await probe.read(0, 1000, signal)
  probe.close()
  const at = 11 * BLOCK - 1000
  const video = file.reader()
  assert.deepEqual(await video.read(at, 2000, signal), film.slice(at, at + 2000))
  const [from] = ranges.find(([, to]) => to > 11)
  assert.ok(at - from * BLOCK < 64 * 1024)
  assert.deepEqual(
    await video.read(at - BLOCK, 2000, signal),
    film.slice(at - BLOCK, at - BLOCK + 2000),
  )
})

test('one large key frame does not start overlapping requests for its own bytes', async (t) => {
  const ranges = serve(t)
  const file = new RemoteBytes('https://example.com/film.mp4', film.length)
  t.after(() => file.close())
  const signal = AbortSignal.timeout(5000)
  const probe = file.reader()
  await probe.read(0, 1000, signal)
  probe.close()
  const video = file.reader()
  const bytes = await video.read(12 * BLOCK, 8 * BLOCK, signal)
  assert.equal(Buffer.compare(bytes, film.subarray(12 * BLOCK, 20 * BLOCK)), 0)
  assert.equal(ranges.filter(([from]) => from >= 12 && from < 20).length, 1)
})

test('a change of readers keeps an answer just behind the old reader', async (t) => {
  const ranges = serve(t)
  const file = new RemoteBytes('https://example.com/film.mp4', film.length)
  t.after(() => file.close())
  const signal = AbortSignal.timeout(5000)
  const probe = file.reader()
  await probe.read(0, 1000, signal)
  probe.close()
  const video = file.reader()
  await video.read(10 * BLOCK, 1000, signal)
  const old = new AbortController()
  const reading = video.read(11.25 * BLOCK, 1000, old.signal)
  old.abort()
  const next = file.reader().read(12 * BLOCK, 1000, signal)
  video.close()
  await assert.rejects(reading, { name: 'AbortError' })
  assert.deepEqual(await next, film.slice(12 * BLOCK, 12 * BLOCK + 1000))
  assert.equal(ranges.filter(([, end]) => end > 10).length, 1)
})

test('a growing window does not race the opening response for bandwidth', async (t) => {
  const ranges = serve(t)
  const file = new RemoteBytes('https://example.com/film.mp4', film.length)
  t.after(() => file.close())
  file.budget(6 * BLOCK)
  const signal = AbortSignal.timeout(5000)
  let at = 0
  const body = new ReadableStream(
    {
      async pull(controller) {
        await new Promise((done) => setTimeout(done, 5))
        if (at < 32 * BLOCK) controller.enqueue(film.slice(at, (at += BLOCK)))
        else controller.close()
      },
    },
    { highWaterMark: 0 },
  )
  void file.follow(body, 32 * BLOCK)
  const video = file.reader()
  for (let i = 0; i <= 5; i++) await video.read(i * BLOCK, BLOCK, signal)
  assert.deepEqual(ranges, [])
  assert.deepEqual(await video.read(34 * BLOCK, BLOCK, signal), film.slice(34 * BLOCK, 35 * BLOCK))
})

test('reading toward a seek does not split the connection with later pictures', async (t) => {
  const ranges = serve(t)
  const file = new RemoteBytes('https://example.com/film.mp4', film.length)
  t.after(() => file.close())
  const signal = AbortSignal.timeout(5000)
  const probe = file.reader()
  await probe.read(0, 1000, signal)
  probe.close()
  const video = file.reader()
  for (let i = 10; i <= 14; i++) await video.read(i * BLOCK, 1000, signal)
  assert.equal(ranges.filter(([from]) => from >= 10).length, 1)
  assert.deepEqual(
    await video.read(20 * BLOCK, 1000, signal),
    film.slice(20 * BLOCK, 20 * BLOCK + 1000),
  )
})

test('a range finishing slowly gets the connection until the next response is due', async (t) => {
  const block = BLOCK / 4
  let now = 0
  t.mock.method(performance, 'now', () => now)
  const ranges = []
  t.mock.method(globalThis, 'fetch', async (_, { headers }) => {
    const [, from, to] = /bytes=(\d+)-(\d+)/.exec(new Headers(headers).get('range')).map(Number)
    now += 60
    ranges.push([from / block, (to + 1) / block])
    let at = from
    return new Response(
      new ReadableStream(
        {
          async pull(controller) {
            await new Promise(setImmediate)
            now += 30
            controller.enqueue(film.slice(at, (at += block)))
            if (at > to) controller.close()
          },
        },
        { highWaterMark: 0 },
      ),
      {
        status: 206,
        headers: {
          'content-range': `bytes ${from}-${to}/${film.length}`,
          'content-length': String(to + 1 - from),
        },
      },
    )
  })
  const file = new RemoteBytes('https://example.com/film.mp4', film.length)
  t.after(() => file.close())
  const signal = AbortSignal.timeout(5000)
  const probe = file.reader()
  await probe.read(0, 1000, signal)
  probe.close()
  const video = file.reader()
  for (let i = 40; i < 69; i++) await video.read(i * block, 1000, signal)
  assert.deepEqual(ranges.slice(1), [[40, 73]])
  await video.read(71 * block, 1000, signal)
  assert.equal(ranges[2][0], 73)
})
